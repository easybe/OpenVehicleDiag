use crate::commapi::protocols::ProtocolServer;

use super::{query_supported, OBDError, ObdServer, ObdService};

/// Control of on-board systems, e.g. TID 01 seals the evaporative system for
/// a leak test.
#[derive(Debug, Clone)]
pub struct Service08 {
    supported_tids: Vec<u8>,
}

impl ObdService for Service08 {
    fn init(s: &ObdServer) -> Option<Self> {
        let supported_tids = query_supported(s, 0x08, &[])?;
        Some(Service08 { supported_tids })
    }
}

impl Service08 {
    pub fn get_supported_tids(&self) -> &[u8] {
        &self.supported_tids
    }

    /// Starts a test. The five data bytes are 0 for all TIDs that J1979
    /// defines.
    pub fn run_test(&self, s: &ObdServer, tid: u8) -> OBDError<()> {
        s.run_command(0x08, &[tid, 0x00, 0x00, 0x00, 0x00, 0x00]).map(|_| ())
    }
}
