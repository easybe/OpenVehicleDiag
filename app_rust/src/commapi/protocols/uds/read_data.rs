use crate::commapi::protocols::{ProtocolResult, ProtocolServer};

use super::UDSECU;

pub fn read_variant_id(ecu: &UDSECU) -> ProtocolResult<u32> {
    // Mercedes stores the diagnostic variant under DID 0xF100. VW MEB
    // ECUs do not carry it, so try the VW system identifier (0xF19E)
    // and spare part number (0xF187) as well. A read that the ECU
    // rejects is not fatal. Returning 0 lets the session fall back to
    // the first variant.
    for did in [[0xF1u8, 0x00], [0xF1, 0x9E], [0xF1, 0x87]] {
        if let Ok(mut res) = ecu.run_command(super::UDSCommand::ReadDataByID.into(), &did) {
            if res.len() >= 6 {
                res.drain(0..2);
                return Ok((res[0] as u32) << 24
                    | (res[1] as u32) << 16
                    | (res[2] as u32) << 8
                    | res[3] as u32);
            }
        }
    }
    Ok(0)
}
