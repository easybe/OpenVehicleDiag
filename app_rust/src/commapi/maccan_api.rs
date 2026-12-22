//! Support for CAN adapters on macOS through the MacCAN libraries
//! (https://github.com/mac-can). There is one library per vendor. All of them
//! implement the same C interface, called CAN API V3.

use std::cell::Cell;
use std::ffi::{c_void, CStr, CString};
use std::os::raw::{c_char, c_int, c_long};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use libloading::Library;

use super::comm_api::{
    CanFrame, Capability, ComServer, ComServerError, DeviceCapabilities, FilterType, ISO15765Data,
};
use super::isotp::{CanLink, IsoTpChannel};

const SJA1000_CLOCK: u32 = 8_000_000;
const MAX_CHANNELS: i32 = 8;

/// Libraries for USB adapters, which can be probed.
const USB_LIBRARIES: [LibraryInfo; 3] = [
    LibraryInfo {
        vendor: "Kvaser",
        path: "/usr/local/lib/libUVCANKVL.dylib",
        first_channel: 0,
        clock: SJA1000_CLOCK,
        // The bus status of a Leaf Light v2 stays good at most wrong speeds.
        mode: CANMODE_ERR,
        has_bus_status: true,
    },
    LibraryInfo {
        vendor: "PEAK",
        path: "/usr/local/lib/libUVCANPCB.dylib",
        first_channel: 0x51,
        clock: SJA1000_CLOCK,
        mode: CANMODE_DEFAULT,
        has_bus_status: true,
    },
    LibraryInfo {
        vendor: "Rusoku",
        path: "/usr/local/lib/libUVCANTOU.dylib",
        first_channel: 0,
        clock: 50_000_000,
        // The library derives the bus status from the error frames.
        mode: CANMODE_ERR,
        has_bus_status: true,
    },
];

/// Library for adapters that use the SLCAN protocol on a serial port.
const SERIAL_LIBRARY: LibraryInfo = LibraryInfo {
    vendor: "SLCAN",
    path: "/usr/local/lib/libUVCANSLC.dylib",
    first_channel: -1,
    clock: SJA1000_CLOCK,
    mode: CANMODE_DEFAULT,
    // The library reports a lost arbitration as bus off.
    has_bus_status: false,
};
/// The variants of the SLCAN protocol. They cannot be detected.
const SERIAL_PROTOCOLS: [(&str, u8); 2] = [("Lawicel", 0), ("CANable", 1)];

const CANMODE_DEFAULT: u8 = 0;
const CANMODE_ERR: u8 = 0x02;
const CANBRD_PRESENT: c_int = 0;

const CANERR_NOERROR: c_int = 0;
const CANERR_OFFLINE: c_int = -9;
const CANERR_RX_EMPTY: c_int = -30;
const CANERR_TIMEOUT: c_int = -50;

const FLAG_XTD: u8 = 0x01;
const FLAG_RTR: u8 = 0x02;
const FLAG_STS: u8 = 0x80;

const CANSTAT_BOFF: u8 = 0x40;
const CANSTAT_EWRN: u8 = 0x20;

/// Longest wait of a single library call. The library takes 65535 as infinite.
const MAX_WAIT_MS: u128 = 1000;
/// The Kvaser library takes 100 ms to get the bus status.
const BUS_STATUS_INTERVAL: Duration = Duration::from_secs(1);
/// Single error frames are normal, e.g. when joining the bus.
const MAX_ERROR_FRAMES: u32 = 5;
/// Time for an ISO-TP frame to get acknowledged on the bus (N_As).
const ISOTP_SEND_TIMEOUT_MS: u16 = 1000;

type Result<T> = std::result::Result<T, ComServerError>;

#[derive(Debug, Clone, Copy)]
struct LibraryInfo {
    vendor: &'static str,
    path: &'static str,
    first_channel: i32,
    /// The only CAN clock the library accepts for custom bit timings.
    clock: u32,
    mode: u8,
    has_bus_status: bool,
}

/// can_bitrate_t. Values up to 0 in the first field select a predefined bit
/// rate. The other fields are ignored then.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RawBitrate {
    index_or_frequency: i32,
    nominal: RawNominalTiming,
    data: [u16; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RawNominalTiming {
    brp: u16,
    tseg1: u16,
    tseg2: u16,
    sjw: u16,
    sam: u8,
}

/// can_sio_param_t
#[repr(C)]
struct RawSerialParam {
    name: *const c_char,
    baudrate: u32,
    bytesize: u8,
    parity: u8,
    stopbits: u8,
    protocol: u8,
}

/// can_message_t
#[repr(C)]
struct RawMessage {
    id: u32,
    flags: u8,
    dlc: u8,
    data: [u8; 64],
    timestamp_sec: c_long,
    timestamp_nsec: c_long,
}

impl RawMessage {
    fn new() -> Self {
        Self {
            id: 0,
            flags: 0,
            dlc: 0,
            data: [0; 64],
            timestamp_sec: 0,
            timestamp_nsec: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MacCANLib {
    can_test: unsafe extern "C" fn(i32, u8, *const c_void, *mut c_int) -> c_int,
    can_init: unsafe extern "C" fn(i32, u8, *const c_void) -> c_int,
    can_exit: unsafe extern "C" fn(c_int) -> c_int,
    can_start: unsafe extern "C" fn(c_int, *const RawBitrate) -> c_int,
    can_reset: unsafe extern "C" fn(c_int) -> c_int,
    can_write: unsafe extern "C" fn(c_int, *const RawMessage, u16) -> c_int,
    can_read: unsafe extern "C" fn(c_int, *mut RawMessage, u16) -> c_int,
    can_status: unsafe extern "C" fn(c_int, *mut u8) -> c_int,
    can_hardware: unsafe extern "C" fn(c_int) -> *const c_char,
    can_firmware: unsafe extern "C" fn(c_int) -> *const c_char,
    can_version: unsafe extern "C" fn() -> *const c_char,
}

impl MacCANLib {
    fn load(path: &str) -> std::result::Result<Self, libloading::Error> {
        unsafe {
            let lib = Library::new(path)?;
            let functions = Self {
                can_test: *lib.get(b"can_test\0")?,
                can_init: *lib.get(b"can_init\0")?,
                can_exit: *lib.get(b"can_exit\0")?,
                can_start: *lib.get(b"can_start\0")?,
                can_reset: *lib.get(b"can_reset\0")?,
                can_write: *lib.get(b"can_write\0")?,
                can_read: *lib.get(b"can_read\0")?,
                can_status: *lib.get(b"can_status\0")?,
                can_hardware: *lib.get(b"can_hardware\0")?,
                can_firmware: *lib.get(b"can_firmware\0")?,
                can_version: *lib.get(b"can_version\0")?,
            };
            // The drivers run threads of their own, so the libraries must never
            // be unloaded.
            std::mem::forget(lib);
            Ok(functions)
        }
    }
}

/// A CAN channel of an adapter.
#[derive(Debug, Clone)]
pub struct MacCANDevice {
    pub name: String,
    channel: i32,
    serial_port: Option<SerialPort>,
    info: LibraryInfo,
    lib: MacCANLib,
}

#[derive(Debug, Clone)]
struct SerialPort {
    path: CString,
    protocol: u8,
}

impl MacCANDevice {
    /// Returns the channels of all connected adapters. Serial ports are always
    /// included, because the library cannot tell if an adapter is behind them.
    pub fn find_all() -> Result<Vec<Self>> {
        let mut devices = Vec::new();
        let mut errors = Vec::new();
        let mut is_installed = false;
        for info in USB_LIBRARIES.iter().chain(&[SERIAL_LIBRARY]) {
            if !Path::new(info.path).exists() {
                continue;
            }
            is_installed = true;
            match MacCANLib::load(info.path) {
                Ok(lib) if info.path == SERIAL_LIBRARY.path => {
                    devices.extend(Self::find_serial(lib))
                }
                Ok(lib) => devices.extend(Self::find_usb(*info, lib)),
                Err(e) => errors.push(format!("Cannot load {} ({})", info.path, e)),
            }
        }
        if !is_installed {
            return Err(create_error("No MacCAN library is installed"));
        }
        // A broken library must not block the adapters of other vendors.
        if devices.is_empty() && !errors.is_empty() {
            return Err(create_error(errors.join("\n")));
        }
        Ok(devices)
    }

    fn find_usb(info: LibraryInfo, lib: MacCANLib) -> Vec<Self> {
        let mut devices = Vec::new();
        for idx in 0..MAX_CHANNELS {
            let channel = info.first_channel + idx;
            let mut state: c_int = -1;
            let rc =
                unsafe { (lib.can_test)(channel, CANMODE_DEFAULT, std::ptr::null(), &mut state) };
            if rc == CANERR_NOERROR && state == CANBRD_PRESENT {
                devices.push(Self {
                    name: format!("{} CAN channel {}", info.vendor, idx),
                    channel,
                    serial_port: None,
                    info,
                    lib,
                });
            }
        }
        devices
    }

    fn find_serial(lib: MacCANLib) -> Vec<Self> {
        let mut ports: Vec<String> = std::fs::read_dir("/dev")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.starts_with("cu.usb"))
            .collect();
        ports.sort();

        let mut devices = Vec::new();
        for port in ports {
            for (protocol_name, protocol) in SERIAL_PROTOCOLS.iter() {
                devices.push(Self {
                    name: format!("SLCAN {} ({})", port, protocol_name),
                    channel: SERIAL_LIBRARY.first_channel,
                    serial_port: Some(SerialPort {
                        path: CString::new(format!("/dev/{}", port)).unwrap(),
                        protocol: *protocol,
                    }),
                    info: SERIAL_LIBRARY,
                    lib,
                });
            }
        }
        devices
    }

    /// Opens the channel and returns the handle for the other library calls.
    fn open(&self) -> Result<c_int> {
        let serial_param = self.serial_port.as_ref().map(|port| RawSerialParam {
            name: port.path.as_ptr(),
            baudrate: 57_600,
            bytesize: 8,
            parity: 0,
            stopbits: 1,
            protocol: port.protocol,
        });
        let param = match &serial_param {
            Some(param) => param as *const RawSerialParam as *const c_void,
            None => std::ptr::null(),
        };
        let handle = unsafe { (self.lib.can_init)(self.channel, self.info.mode, param) };
        if handle < 0 {
            check(handle)?;
        }
        Ok(handle)
    }
}

#[derive(Debug)]
enum Protocol {
    Can {
        filters: Vec<(u32, FilterType)>,
        next_filter_idx: u32,
    },
    IsoTp(IsoTpChannel),
}

/// The CAN channel while it is on the bus.
#[derive(Debug)]
struct Interface {
    link: MacCANLink,
    protocol: Protocol,
}

#[derive(Debug)]
struct MacCANLink {
    lib: MacCANLib,
    handle: c_int,
    is_ext_can: bool,
    has_bus_status: bool,
    last_bus_check: Cell<Instant>,
    /// Error frames since the last valid frame.
    error_frames: Cell<u32>,
}

impl MacCANLink {
    fn send(&self, frame: &CanFrame, timeout_ms: u16) -> Result<()> {
        let mut raw = RawMessage::new();
        raw.id = frame.id;
        if self.is_ext_can {
            raw.flags = FLAG_XTD;
        }
        let data = frame.get_data();
        raw.dlc = data.len() as u8;
        raw.data[..data.len()].copy_from_slice(data);
        check(unsafe { (self.lib.can_write)(self.handle, &raw, timeout_ms) })
    }

    fn clear_rx_queue(&self) -> Result<()> {
        while self.receive_frame(Duration::from_millis(0))?.is_some() {}
        Ok(())
    }

    /// Fails if the adapter has seen too many bus errors. Returns false if the
    /// check was skipped.
    fn check_bus(&self) -> Result<bool> {
        if !self.has_bus_status || self.last_bus_check.get().elapsed() < BUS_STATUS_INTERVAL {
            return Ok(false);
        }
        let mut status = 0;
        let rc = unsafe { (self.lib.can_status)(self.handle, &mut status) };
        self.last_bus_check.set(Instant::now());
        check(rc)?;
        check_bus_status(status, self.error_frames.get())?;
        Ok(true)
    }

    /// Calls the function to read messages. If there are none, checks the bus
    /// and reads again, because messages can arrive during the check.
    fn read_or_check_bus<T>(
        &self,
        timeout_ms: u32,
        mut read: impl FnMut(Duration) -> Result<Vec<T>>,
    ) -> Result<Vec<T>> {
        let messages = read(Duration::from_millis(timeout_ms as u64))?;
        if messages.is_empty() && self.check_bus()? {
            return read(Duration::from_millis(0));
        }
        Ok(messages)
    }
}

impl CanLink for MacCANLink {
    fn send_frame(&self, frame: &CanFrame) -> Result<()> {
        self.send(frame, ISOTP_SEND_TIMEOUT_MS)
    }

    fn receive_frame(&self, timeout: Duration) -> Result<Option<CanFrame>> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let wait_ms = remaining.as_millis().min(MAX_WAIT_MS) as u16;
            let mut raw = RawMessage::new();
            match unsafe { (self.lib.can_read)(self.handle, &mut raw, wait_ms) } {
                CANERR_RX_EMPTY | CANERR_TIMEOUT => {
                    if Instant::now() >= deadline {
                        return Ok(None);
                    }
                }
                rc => {
                    check(rc)?;
                    if raw.flags & FLAG_STS != 0 {
                        self.error_frames.set(self.error_frames.get() + 1);
                        continue;
                    }
                    self.error_frames.set(0);
                    let is_ext_can = raw.flags & FLAG_XTD != 0;
                    if raw.flags & FLAG_RTR == 0 && is_ext_can == self.is_ext_can {
                        let size = raw.dlc.min(8) as usize;
                        return Ok(Some(CanFrame::new(raw.id, &raw.data[..size])));
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct MacCANAPI {
    device: MacCANDevice,
    handle: Option<c_int>,
    hardware: String,
    firmware: String,
    interface: Arc<Mutex<Option<Interface>>>,
    // Separate from the interface, which stays locked while reading.
    is_connected: Arc<AtomicBool>,
}

impl MacCANAPI {
    pub fn new(device: MacCANDevice) -> Self {
        Self {
            hardware: device.name.clone(),
            firmware: "Unknown".into(),
            device,
            handle: None,
            interface: Arc::new(Mutex::new(None)),
            is_connected: Arc::new(AtomicBool::new(false)),
        }
    }

    fn open_interface(
        &mut self,
        bus_speed: u32,
        is_ext_can: bool,
        protocol: Protocol,
    ) -> Result<()> {
        let handle = self
            .handle
            .ok_or_else(|| create_error("Adapter is not open"))?;
        let bitrate = get_bitrate(bus_speed, self.device.info.clock)
            .ok_or_else(|| create_error(format!("Unsupported bus speed {} bit/s", bus_speed)))?;
        let mut interface = self.interface.lock().unwrap();
        self.stop(&mut interface)?;
        check(unsafe { (self.device.lib.can_start)(handle, &bitrate) })?;
        *interface = Some(Interface {
            link: MacCANLink {
                lib: self.device.lib,
                handle,
                is_ext_can,
                has_bus_status: self.device.info.has_bus_status,
                last_bus_check: Cell::new(Instant::now()),
                error_frames: Cell::new(0),
            },
            protocol,
        });
        self.is_connected.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn stop(&self, interface: &mut Option<Interface>) -> Result<()> {
        let link = match interface.take() {
            Some(interface) => interface.link,
            None => return Ok(()),
        };
        self.is_connected.store(false, Ordering::Relaxed);
        match unsafe { (link.lib.can_reset)(link.handle) } {
            CANERR_OFFLINE => Ok(()),
            rc => check(rc),
        }
    }

    fn run_can<T>(
        &self,
        function: impl FnOnce(&MacCANLink, &mut Vec<(u32, FilterType)>, &mut u32) -> Result<T>,
    ) -> Result<T> {
        match self.interface.lock().unwrap().as_mut() {
            Some(Interface {
                link,
                protocol:
                    Protocol::Can {
                        filters,
                        next_filter_idx,
                    },
            }) => function(link, filters, next_filter_idx),
            _ => Err(create_error("CAN interface is not open")),
        }
    }

    fn run_isotp<T>(
        &self,
        function: impl FnOnce(&MacCANLink, &mut IsoTpChannel) -> Result<T>,
    ) -> Result<T> {
        match self.interface.lock().unwrap().as_mut() {
            Some(Interface {
                link,
                protocol: Protocol::IsoTp(channel),
            }) => function(link, channel),
            _ => Err(create_error("ISO-TP interface is not open")),
        }
    }
}

impl ComServer for MacCANAPI {
    fn open_device(&mut self) -> Result<()> {
        let handle = self.device.open()?;
        self.handle = Some(handle);
        let lib = &self.device.lib;
        if let Some(hardware) = read_string(unsafe { (lib.can_hardware)(handle) }) {
            self.hardware = hardware;
        }
        if let Some(firmware) = read_string(unsafe { (lib.can_firmware)(handle) }) {
            self.firmware = firmware;
        }
        Ok(())
    }

    fn close_device(&mut self) -> Result<()> {
        self.stop(&mut self.interface.lock().unwrap())?;
        match self.handle.take() {
            Some(handle) => check(unsafe { (self.device.lib.can_exit)(handle) }),
            None => Ok(()),
        }
    }

    fn send_can_packets(&mut self, data: &[CanFrame], timeout_ms: u32) -> Result<usize> {
        let timeout_ms = (timeout_ms as u128).min(MAX_WAIT_MS) as u16;
        self.run_can(|link, _, _| {
            for frame in data {
                link.send(frame, timeout_ms)?;
            }
            Ok(data.len())
        })
    }

    fn is_connected(&self) -> bool {
        self.is_connected.load(Ordering::Relaxed)
    }

    fn read_can_packets(&self, timeout_ms: u32, max_msgs: usize) -> Result<Vec<CanFrame>> {
        self.run_can(|link, filters, _| {
            link.read_or_check_bus(timeout_ms, |timeout| {
                let deadline = Instant::now() + timeout;
                let mut frames = Vec::new();
                while frames.len() < max_msgs {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    match link.receive_frame(remaining)? {
                        Some(frame) if is_passed(filters, frame.id) => frames.push(frame),
                        Some(_) => {}
                        None => break,
                    }
                }
                Ok(frames)
            })
        })
    }

    /// Always waits until the frames are sent, because segmented messages
    /// depend on the flow control of the ECU.
    fn send_iso15765_data(&self, data: &[ISO15765Data], _timeout_ms: u32) -> Result<usize> {
        self.run_isotp(|link, channel| {
            for message in data {
                if message.ext_addressing {
                    return Err(create_error("ISO-TP extended addressing is not supported"));
                }
                channel.send(link, message)?;
            }
            Ok(data.len())
        })
    }

    fn read_iso15765_packets(&self, timeout_ms: u32, max_msgs: usize) -> Result<Vec<ISO15765Data>> {
        self.run_isotp(|link, channel| {
            link.read_or_check_bus(timeout_ms, |timeout| channel.read(link, timeout, max_msgs))
        })
    }

    fn open_can_interface(&mut self, bus_speed: u32, is_ext_can: bool) -> Result<()> {
        let protocol = Protocol::Can {
            filters: Vec::new(),
            next_filter_idx: 0,
        };
        self.open_interface(bus_speed, is_ext_can, protocol)
    }

    fn close_can_interface(&mut self) -> Result<()> {
        let mut interface = self.interface.lock().unwrap();
        match interface.as_ref().map(|i| &i.protocol) {
            Some(Protocol::Can { .. }) => self.stop(&mut interface),
            _ => Ok(()),
        }
    }

    fn open_iso15765_interface(
        &mut self,
        bus_speed: u32,
        is_ext_can: bool,
        ext_addressing: bool,
    ) -> Result<()> {
        if ext_addressing {
            return Err(create_error("ISO-TP extended addressing is not supported"));
        }
        let protocol = Protocol::IsoTp(IsoTpChannel::default());
        self.open_interface(bus_speed, is_ext_can, protocol)
    }

    fn close_iso15765_interface(&mut self) -> Result<()> {
        let mut interface = self.interface.lock().unwrap();
        match interface.as_ref().map(|i| &i.protocol) {
            Some(Protocol::IsoTp(_)) => self.stop(&mut interface),
            _ => Ok(()),
        }
    }

    fn add_can_filter(&mut self, f: FilterType) -> Result<u32> {
        if let FilterType::IsoTP { .. } = f {
            return Err(create_error("Cannot apply an ISO-TP filter to CAN"));
        }
        self.run_can(|_, filters, next_filter_idx| {
            let idx = *next_filter_idx;
            *next_filter_idx += 1;
            filters.push((idx, f));
            Ok(idx)
        })
    }

    fn rem_can_filter(&mut self, filter_idx: u32) -> Result<()> {
        // The filters are gone already if the interface is closed.
        let _ = self.run_can(|_, filters, _| {
            filters.retain(|(idx, _)| *idx != filter_idx);
            Ok(())
        });
        Ok(())
    }

    fn add_iso15765_filter(&mut self, f: FilterType) -> Result<u32> {
        self.run_isotp(|_, channel| channel.add_filter(f))
    }

    fn rem_iso15765_filter(&mut self, filter_idx: u32) -> Result<()> {
        // The filters are gone already if the interface is closed.
        let _ = self.run_isotp(|_, channel| {
            channel.remove_filter(filter_idx);
            Ok(())
        });
        Ok(())
    }

    fn set_iso15765_params(&mut self, separation_time_min: u32, block_size: u32) -> Result<()> {
        if separation_time_min > 0xFF || block_size > 0xFF {
            return Err(create_error("Invalid ISO-TP parameters"));
        }
        self.run_isotp(|_, channel| {
            channel.set_params(separation_time_min as u8, block_size as u8);
            Ok(())
        })
    }

    fn clear_can_rx_buffer(&self) -> Result<()> {
        if !self.is_connected() {
            return Ok(());
        }
        self.run_can(|link, _, _| link.clear_rx_queue())
    }

    fn clear_can_tx_buffer(&self) -> Result<()> {
        Ok(()) // Not supported by the library
    }

    fn clear_iso15765_rx_buffer(&self) -> Result<()> {
        if !self.is_connected() {
            return Ok(());
        }
        self.run_isotp(|link, channel| {
            channel.clear();
            link.clear_rx_queue()
        })
    }

    fn clear_iso15765_tx_buffer(&self) -> Result<()> {
        Ok(()) // Not supported by the library
    }

    fn read_battery_voltage(&self) -> Result<f32> {
        Err(create_error("MacCAN adapters cannot measure the voltage"))
    }

    fn clone_box(&self) -> Box<dyn ComServer> {
        Box::new(self.clone())
    }

    fn get_capabilities(&self) -> DeviceCapabilities {
        DeviceCapabilities {
            name: self.hardware.clone(),
            vendor: self.device.info.vendor.into(),
            library_path: self.device.info.path.into(),
            device_fw_version: self.firmware.clone(),
            library_version: read_string(unsafe { (self.device.lib.can_version)() })
                .unwrap_or_default(),
            j1850vpw: Capability::NA,
            j1850pwm: Capability::NA,
            can: Capability::Yes,
            iso15765: Capability::Yes,
            iso9141: Capability::NA,
            iso14230: Capability::NA,
            ip: Capability::NA,
            battery_voltage: Capability::NA,
        }
    }

    fn get_api(&self) -> &str {
        "MacCAN"
    }
}

fn is_passed(filters: &[(u32, FilterType)], frame_id: u32) -> bool {
    let mut passed = false;
    for (_, filter) in filters {
        match filter {
            FilterType::Pass { id, mask } if frame_id & mask == id & mask => passed = true,
            FilterType::Block { id, mask } if frame_id & mask == id & mask => return false,
            _ => {}
        }
    }
    passed
}

/// Returns the bit rate settings for a bus speed. The libraries have predefined
/// settings for the common speeds. Some adapters only support these.
fn get_bitrate(bus_speed: u32, clock: u32) -> Option<RawBitrate> {
    const PREDEFINED_SPEEDS: [u32; 9] = [
        1_000_000, 800_000, 500_000, 250_000, 125_000, 100_000, 50_000, 20_000, 10_000,
    ];

    if let Some(idx) = PREDEFINED_SPEEDS.iter().position(|s| *s == bus_speed) {
        return Some(RawBitrate {
            index_or_frequency: -(idx as i32),
            ..Default::default()
        });
    }
    if bus_speed == 0 || bus_speed > 1_000_000 {
        return None;
    }
    let max_brp = if clock == SJA1000_CLOCK { 64 } else { 1024 };
    for (tseg1, tseg2) in [(13, 2), (16, 3), (7, 2), (5, 2), (16, 8)].iter() {
        let quanta = 1 + tseg1 + tseg2;
        let brp = clock / (bus_speed * quanta);
        // Speeds like 33.3 kbit/s are rounded.
        if (1..=max_brp).contains(&brp) && clock / (brp * quanta) == bus_speed {
            return Some(RawBitrate {
                index_or_frequency: clock as i32,
                nominal: RawNominalTiming {
                    brp: brp as u16,
                    tseg1: *tseg1 as u16,
                    tseg2: *tseg2 as u16,
                    sjw: 1,
                    sam: 0,
                },
                data: [0; 4],
            });
        }
    }
    None
}

fn read_string(string: *const c_char) -> Option<String> {
    if string.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(string) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn check(rc: c_int) -> Result<()> {
    let desc = match rc {
        CANERR_NOERROR => return Ok(()),
        -1 => "Bus off",
        CANERR_OFFLINE => "CAN controller not started",
        -20 => "Transmitter busy",
        CANERR_TIMEOUT => "Timeout, no other node acknowledged the frame",
        -91 => "Illegal bit rate",
        -93 => "Illegal parameter",
        -95 => "Adapter not initialized",
        -96 => "Adapter already in use",
        _ => "MacCAN library error",
    };
    Err(ComServerError {
        err_code: rc.unsigned_abs(),
        err_desc: desc.into(),
    })
}

/// Single errors do not set the status flags. The error counters of the CAN
/// controller have to reach a limit first.
fn check_bus_status(status: u8, error_frames: u32) -> Result<()> {
    if status & (CANSTAT_BOFF | CANSTAT_EWRN) != 0 || error_frames > MAX_ERROR_FRAMES {
        return Err(create_error("Bus errors, check bus speed and wiring"));
    }
    Ok(())
}

fn create_error(desc: impl Into<String>) -> ComServerError {
    ComServerError {
        err_code: 99,
        err_desc: desc.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_c_struct_sizes() {
        assert_eq!(std::mem::size_of::<RawBitrate>(), 24);
        assert_eq!(std::mem::size_of::<RawMessage>(), 88);
        assert_eq!(std::mem::size_of::<RawSerialParam>(), 16);
    }

    #[test]
    fn detects_bus_errors() {
        assert!(check_bus_status(0, 0).is_ok());
        // Receiver empty
        assert!(check_bus_status(0x04, MAX_ERROR_FRAMES).is_ok());
        assert!(check_bus_status(CANSTAT_EWRN, 0).is_err());
        assert!(check_bus_status(CANSTAT_BOFF, 0).is_err());
        assert!(check_bus_status(0, MAX_ERROR_FRAMES + 1).is_err());
    }

    // Needs a MacCAN library and a connected adapter. Does not send frames.
    #[test]
    #[ignore]
    fn opens_adapter() {
        let device = MacCANDevice::find_all()
            .unwrap()
            .pop()
            .expect("No MacCAN adapter found");
        let mut server = MacCANAPI::new(device);
        server.open_device().unwrap();
        println!("{:?}", server.get_capabilities());
        for _ in 0..2 {
            server.open_can_interface(500_000, false).unwrap();
            assert!(server.is_connected());
            server
                .add_can_filter(FilterType::Pass { id: 0, mask: 0 })
                .unwrap();
            server.read_can_packets(100, 10).unwrap();
        }
        server.open_iso15765_interface(83_333, true, false).unwrap();
        assert!(server.read_can_packets(0, 1).is_err());
        assert!(server.read_iso15765_packets(10, 1).unwrap().is_empty());
        server.close_iso15765_interface().unwrap();
        assert!(!server.is_connected());
        server.close_device().unwrap();
    }

    #[test]
    fn supports_tracer_speeds() {
        for info in USB_LIBRARIES.iter() {
            for bus_speed in [
                5_000, 10_000, 20_000, 25_000, 33_333, 50_000, 80_000, 83_333, 100_000, 125_000,
                200_000, 250_000, 500_000, 1_000_000,
            ]
            .iter()
            {
                let bitrate = get_bitrate(*bus_speed, info.clock);
                assert!(bitrate.is_some(), "{} {}", info.vendor, bus_speed);
            }
            assert_eq!(get_bitrate(0, info.clock), None);
            assert_eq!(get_bitrate(123_456, info.clock), None);
            assert_eq!(get_bitrate(2_000_000, info.clock), None);
        }
    }

    #[test]
    fn selects_predefined_bitrates() {
        let get_index = |speed| {
            get_bitrate(speed, SJA1000_CLOCK)
                .unwrap()
                .index_or_frequency
        };
        assert_eq!(get_index(1_000_000), 0);
        assert_eq!(get_index(500_000), -2);
        assert_eq!(get_index(10_000), -8);
        assert_eq!(get_index(83_333), SJA1000_CLOCK as i32);
    }

    #[test]
    fn applies_filters() {
        assert!(!is_passed(&[], 0x7E8));
        let mut filters = vec![(0, FilterType::Pass { id: 0, mask: 0 })];
        assert!(is_passed(&filters, 0x7E8));
        filters.push((
            1,
            FilterType::Block {
                id: 0x7E8,
                mask: 0xFFFF,
            },
        ));
        assert!(!is_passed(&filters, 0x7E8));
        assert!(is_passed(&filters, 0x7E9));
    }
}
