use crate::commapi::protocols::ProtocolServer;

use super::{query_supported, ObdServer, ObdService};

/// On-board monitoring test results, in the CAN format of ISO 15765-4.
#[derive(Debug, Clone)]
pub struct Service06 {
    supported_mids: Vec<u8>,
}

impl ObdService for Service06 {
    fn init(s: &ObdServer) -> Option<Self> {
        let supported_mids = query_supported(s, 0x06, &[])?;
        Some(Service06 { supported_mids })
    }
}

impl Service06 {
    /// Reads the results of all supported monitors, one line per test.
    pub fn read_results(&self, s: &ObdServer) -> Vec<String> {
        let mut lines = Vec::new();
        for &mid in &self.supported_mids {
            match s.run_command(0x06, &[mid]) {
                Ok(bytes) => lines.extend(bytes[1..].chunks_exact(9).map(format_result)),
                Err(e) => lines.push(format!("MID {:02X}: {}", mid, e.get_text())),
            }
        }
        lines
    }
}

/// Formats one test record: MID, TID, unit and scaling ID, then the test
/// value, the minimum and the maximum as 16-bit numbers. Scaling IDs from 0x80
/// on are signed. The values are not scaled.
fn format_result(record: &[u8]) -> String {
    let signed = record[2] >= 0x80;
    let value = |i: usize| {
        let raw = u16::from_be_bytes([record[i], record[i + 1]]);
        if signed {
            raw as i16 as i32
        } else {
            raw as i32
        }
    };
    let (test, min, max) = (value(3), value(5), value(7));
    let result = if (min..=max).contains(&test) {
        "passed"
    } else {
        "failed"
    };
    format!(
        "MID {:02X} TID {:02X}: {} (min {}, max {}, scaling {:02X}) {}",
        record[0], record[1], test, min, max, record[2], result
    )
}

#[cfg(test)]
mod tests {
    use super::format_result;

    #[test]
    fn formats_result() {
        let record = [0x01, 0x85, 0x0B, 0x00, 0x64, 0x00, 0x00, 0x00, 0xC8];
        assert_eq!(
            format_result(&record),
            "MID 01 TID 85: 100 (min 0, max 200, scaling 0B) passed"
        );
        let record = [0x21, 0x01, 0x81, 0xFF, 0xF6, 0x00, 0x00, 0x00, 0x10];
        assert_eq!(
            format_result(&record),
            "MID 21 TID 01: -10 (min 0, max 16, scaling 81) failed"
        );
    }
}
