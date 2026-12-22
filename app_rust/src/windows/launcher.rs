use std::process::Command;

use crate::commapi::passthru_api::PassthruApi;
use crate::passthru::{PassthruDevice, PassthruDrv};
use crate::themes::{button_coloured, container, picklist, radio_btn, text, ButtonType, TextType};
use crate::windows::launcher::LauncherMessage::LaunchRequested;
use crate::windows::window::ApplicationError::DriverError;
use crate::windows::window::{ApplicationError, WindowMessage};
use crate::{
    commapi::comm_api::{ComServer, ComServerError},
    themes::images::get_launcher_image,
};
use iced::{button, pick_list, Align, Column, Element, Length, Row, Text};

#[cfg(target_os = "linux")]
use crate::commapi::socket_can_api::SocketCanAPI;

#[cfg(target_os = "macos")]
use crate::commapi::maccan_api::{MacCANAPI, MacCANDevice};

#[derive(Debug, Clone)]
pub struct Launcher {
    device_list_passthru: Vec<PassthruDevice>,
    device_names_passthru: Vec<String>,
    selected_device_passthru: String,

    selection: pick_list::State<String>,

    device_names_dpdu: Vec<String>,
    selected_device_dpdu: String,

    #[cfg(target_os = "linux")]
    device_names_socketcan: Vec<String>,
    #[cfg(target_os = "linux")]
    selected_device_socketcan: String,

    #[cfg(target_os = "macos")]
    device_list_maccan: Vec<MacCANDevice>,
    #[cfg(target_os = "macos")]
    device_names_maccan: Vec<String>,
    #[cfg(target_os = "macos")]
    selected_device_maccan: String,

    api_selection: API,

    launch_state: button::State,

    status_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum API {
    DPdu,
    Passthru,
    SocketCAN,
    #[cfg(target_os = "macos")]
    MacCAN,
}

#[derive(Debug, Clone)]
pub enum LauncherMessage {
    SwitchAPI(API),
    DeviceSelected(String),
    LaunchRequested,
}

impl ToString for ApplicationError {
    fn to_string(&self) -> String {
        match self {
            ApplicationError::DriverError(x) => x.to_string(),
        }
    }
}

type Result<T> = std::result::Result<T, ApplicationError>;
impl Launcher {
    pub fn new() -> Self {
        let passthru_devices = PassthruDevice::find_all().unwrap_or_default();
        let passthru_device_names: Vec<String> =
            passthru_devices.iter().map(|d| d.name.clone()).collect();
        let selected_passthru_device: String =
            passthru_device_names.get(0).cloned().unwrap_or_default();

        Self {
            device_list_passthru: passthru_devices,

            device_names_passthru: passthru_device_names,
            selected_device_passthru: selected_passthru_device,

            device_names_dpdu: vec![],
            selected_device_dpdu: "".to_string(),

            #[cfg(target_os = "linux")]
            device_names_socketcan: Self::find_devices_socketcan(),
            #[cfg(target_os = "linux")]
            selected_device_socketcan: "".to_string(),

            #[cfg(target_os = "macos")]
            device_list_maccan: vec![],
            #[cfg(target_os = "macos")]
            device_names_maccan: vec![],
            #[cfg(target_os = "macos")]
            selected_device_maccan: "".to_string(),

            selection: pick_list::State::default(),
            api_selection: API::Passthru,
            launch_state: button::State::default(),
            status_text: "".into(),
        }
    }

    pub fn update(&mut self, msg: &LauncherMessage) -> Option<WindowMessage> {
        match msg {
            LauncherMessage::SwitchAPI(api) => {
                self.api_selection = *api;
                self.status_text.clear();
                #[cfg(target_os = "macos")]
                {
                    if self.api_selection == API::MacCAN {
                        self.find_devices_maccan()
                    }
                }
            }
            LauncherMessage::DeviceSelected(d) => {
                if self.api_selection == API::Passthru {
                    self.selected_device_passthru = d.clone()
                } else if self.api_selection == API::DPdu {
                    self.selected_device_dpdu = d.clone()
                } else {
                    #[cfg(target_os = "linux")]
                    {
                        self.selected_device_socketcan = d.clone()
                    }
                    #[cfg(target_os = "macos")]
                    {
                        self.selected_device_maccan = d.clone()
                    }
                }
            }
            LauncherMessage::LaunchRequested => {
                if self.api_selection == API::Passthru {
                    match self.get_device_passthru() {
                        Ok((details, driver)) => {
                            let mut server = PassthruApi::new(details, driver);
                            if let Err(e) = server.open_device() {
                                self.status_text = e.to_string()
                            } else {
                                // Ready to launch OVD!
                                return Some(WindowMessage::StartApp(server.clone_box()));
                            }
                        }
                        Err(x) => self.status_text = x.to_string(),
                    }
                } else if self.api_selection == API::DPdu {
                    // TODO D-PDU Launching
                } else if self.api_selection == API::SocketCAN {
                    #[cfg(target_os = "linux")]
                    {
                        let mut server = SocketCanAPI::new(self.selected_device_socketcan.clone());
                        if let Err(e) = server.open_device() {
                            self.status_text = e.to_string()
                        } else {
                            // Ready to launch OVD!
                            return Some(WindowMessage::StartApp(server.clone_box()));
                        }
                    }
                } else {
                    #[cfg(target_os = "macos")]
                    {
                        return self.launch_maccan();
                    }
                }
            }
        }
        None
    }

    pub fn view(&mut self) -> Element<LauncherMessage> {
        let mut selection = Row::new()
            .push(Text::new("API:"))
            .push(radio_btn(
                API::DPdu,
                "D-PDU",
                Some(self.api_selection),
                LauncherMessage::SwitchAPI,
                ButtonType::Primary,
            ))
            .push(radio_btn(
                API::Passthru,
                "Passthru",
                Some(self.api_selection),
                LauncherMessage::SwitchAPI,
                ButtonType::Primary,
            ))
            .padding(20)
            .spacing(10)
            .align_items(Align::Center);

        #[cfg(target_os = "linux")] // Only available on Linux
        {
            selection = selection.push(radio_btn(
                API::SocketCAN,
                "Socket CAN",
                Some(self.api_selection),
                LauncherMessage::SwitchAPI,
                ButtonType::Primary,
            ));
        }

        #[cfg(target_os = "macos")] // MacCAN is only available on macOS
        {
            selection = selection.push(radio_btn(
                API::MacCAN,
                "MacCAN",
                Some(self.api_selection),
                LauncherMessage::SwitchAPI,
                ButtonType::Primary,
            ));
        }

        #[cfg(target_os = "macos")]
        {
            if self.api_selection == API::MacCAN {
                return self.view_maccan(selection);
            }
        }

        let mut contents = if self.api_selection == API::DPdu {
            Column::new()
                .push(
                    get_launcher_image()
                        .width(Length::Units(300))
                        .height(Length::Units(300)),
                )
                .push(selection)
                .push(Text::new(
                    "D-PDU API is unimplemented, check back in a future release!",
                ))
                .spacing(10)
        } else if self.api_selection == API::SocketCAN {
            let mut c = Column::new()
                .push(
                    get_launcher_image()
                        .width(Length::Units(300))
                        .height(Length::Units(300)),
                )
                .push(selection)
                .spacing(10);
            #[cfg(target_os = "linux")]
            {
                if self.device_names_socketcan.is_empty() {
                    c = c.push(text(
                        "No SocketCAN interfaces found on this system",
                        TextType::Normal,
                    ))
                } else {
                    c = c
                        .push(Text::new("Select SocketCAN Interface"))
                        .push(picklist(
                            &mut self.selection,
                            &self.device_names_socketcan,
                            Some(self.selected_device_socketcan.clone()),
                            LauncherMessage::DeviceSelected,
                        ))
                        .push(
                            button_coloured(
                                &mut self.launch_state,
                                "Launch OVD",
                                ButtonType::Primary,
                            )
                            .on_press(LaunchRequested),
                        )
                        .push(Text::new(&self.status_text));
                }
            }
            c
        } else {
            let mut c = Column::new()
                .push(
                    get_launcher_image()
                        .width(Length::Units(300))
                        .height(Length::Units(300)),
                )
                .spacing(10)
                .padding(20)
                .push(selection);
            if self.selected_device_passthru.is_empty() {
                // No passthru devices
                c = c.push(text(
                    "No Passthru devices found on this system",
                    TextType::Normal,
                ))
            } else {
                c = c
                    .push(Text::new("Select Passthru device"))
                    .push(picklist(
                        &mut self.selection,
                        &self.device_names_passthru,
                        Some(self.selected_device_passthru.clone()),
                        LauncherMessage::DeviceSelected,
                    ))
                    //.push(Button::new(&mut self.launch_state, Text::new("Launch OVD!"))
                    //    .on_press(LaunchRequested).style(MaterialButtonOutline)
                    .push(
                        button_coloured(&mut self.launch_state, "Launch OVD", ButtonType::Primary)
                            .on_press(LaunchRequested),
                    )
                    .push(Text::new(&self.status_text));
            }
            c.align_items(Align::Center)
        };
        contents = contents.align_items(Align::Center);
        container(contents)
            .center_x()
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    #[cfg(target_os = "macos")]
    fn view_maccan<'a>(
        &'a mut self,
        selection: Row<'a, LauncherMessage>,
    ) -> Element<'a, LauncherMessage> {
        let mut contents = Column::new()
            .push(
                get_launcher_image()
                    .width(Length::Units(300))
                    .height(Length::Units(300)),
            )
            .push(selection)
            .spacing(10)
            .padding(20)
            .align_items(Align::Center);
        if self.device_names_maccan.is_empty() {
            contents = contents.push(text(
                "No MacCAN devices found on this system",
                TextType::Normal,
            ))
        } else {
            contents = contents
                .push(Text::new("Select MacCAN device"))
                .push(picklist(
                    &mut self.selection,
                    &self.device_names_maccan,
                    Some(self.selected_device_maccan.clone()),
                    LauncherMessage::DeviceSelected,
                ))
                .push(
                    button_coloured(&mut self.launch_state, "Launch OVD", ButtonType::Primary)
                        .on_press(LaunchRequested),
                )
        }
        container(contents.push(Text::new(&self.status_text)))
            .center_x()
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    #[cfg(target_os = "macos")]
    fn launch_maccan(&mut self) -> Option<WindowMessage> {
        let device = self
            .device_list_maccan
            .iter()
            .find(|d| d.name == self.selected_device_maccan)?;
        let mut server = MacCANAPI::new(device.clone());
        if let Err(e) = server.open_device() {
            self.status_text = e.to_string();
            return None;
        }
        Some(WindowMessage::StartApp(server.clone_box()))
    }

    #[cfg(target_os = "macos")]
    fn find_devices_maccan(&mut self) {
        self.device_list_maccan = MacCANDevice::find_all().unwrap_or_else(|e| {
            self.status_text = e.to_string();
            Vec::new()
        });
        self.device_names_maccan = self
            .device_list_maccan
            .iter()
            .map(|d| d.name.clone())
            .collect();
        self.selected_device_maccan = self.device_names_maccan.get(0).cloned().unwrap_or_default();
    }

    fn get_device_passthru(&self) -> Result<(PassthruDevice, PassthruDrv)> {
        match self
            .device_list_passthru
            .iter()
            .find(|d| d.name == self.selected_device_passthru)
        {
            Some(d) => match PassthruDrv::load_lib(d.drv_path.clone()) {
                Ok(lib) => Ok((d.clone(), lib)),
                Err(_) => Err(DriverError(ComServerError {
                    err_code: 99,
                    err_desc: format!("Cannot locate driver at {}", d.drv_path),
                })),
            },
            // This should NEVER happen.
            None => Err(DriverError(ComServerError {
                err_code: 99,
                err_desc: "Located device is not valid??".to_string(),
            })),
        }
    }

    fn find_devices_socketcan() -> Vec<String> {
        let cmd = Command::new("ip")
            .arg("-o")
            .arg("link")
            .arg("show")
            .output()
            .map(|x| String::from_utf8(x.stdout).unwrap())
            .unwrap_or_default();
        if cmd.is_empty() {
            return Vec::new();
        }
        // Parse result
        cmd.split('\n')
            .filter(|x| !x.is_empty())
            .map(|x| {
                let parts: Vec<_> = x.split(' ').collect();
                let mut name = parts[1].to_string();
                name.remove(parts[1].len() - 1); // Remove the last ':'
                name
            })
            .filter(|s| s.contains("can"))
            .collect()
    }
}
