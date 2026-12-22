use crate::commapi::protocols::ProtocolServer;

use super::{format_dtc, query_supported, service01::format_pid, ObdServer, ObdService};

/// Freeze frame data. Only frame 0 is read, which is the one stored with the
/// trouble code that turned on the MIL.
#[derive(Debug, Clone)]
pub struct Service02 {
    supported_pids: Vec<u8>,
}

impl ObdService for Service02 {
    fn init(s: &ObdServer) -> Option<Self> {
        let supported_pids = query_supported(s, 0x02, &[0x00])?;
        Some(Service02 { supported_pids })
    }
}

impl Service02 {
    /// Reads all supported PIDs of frame 0 and formats their values.
    pub fn read_frame(&self, s: &ObdServer) -> Vec<String> {
        let mut lines = Vec::new();
        for &pid in &self.supported_pids {
            let bytes = match s.run_command(0x02, &[pid, 0x00]) {
                Ok(bytes) => bytes,
                Err(e) => {
                    lines.push(format!("PID {:02X}: {}", pid, e.get_text()));
                    continue;
                }
            };
            // Skip the service, the PID and the frame number.
            let data = &bytes[3.min(bytes.len())..];
            if pid == 0x02 && data.len() >= 2 {
                lines.push(format!("Trouble code: {}", format_dtc(data[0], data[1])));
            } else {
                lines.append(&mut format_pid(pid, data));
            }
        }
        lines
    }
}
