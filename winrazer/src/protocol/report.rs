// SPDX-License-Identifier: GPL-2.0-or-later
// Exact port of MacRazer's RazerReport.swift (itself a port of OpenRazer's
// struct razer_report, 90 bytes on the wire).

/// 90-byte HID feature report (report id 0).
///
/// Wire layout (big-endian remaining_packets):
///   [0]      status
///   [1]      transaction_id
///   [2..3]   remaining_packets (be16)
///   [4]      protocol_type (0x00)
///   [5]      data_size
///   [6]      command_class
///   [7]      command_id
///   [8..87]  arguments[80]
///   [88]     crc (xor of bytes [2..87])
///   [89]     reserved (0x00)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RazerReport {
    pub status: u8,
    pub transaction_id: u8,
    pub remaining_packets: u16,
    pub protocol_type: u8,
    pub data_size: u8,
    pub command_class: u8,
    pub command_id: u8,
    pub arguments: [u8; 80],
}

impl Default for RazerReport {
    fn default() -> Self {
        Self {
            status: 0,
            transaction_id: 0,
            remaining_packets: 0,
            protocol_type: 0,
            data_size: 0,
            command_class: 0,
            command_id: 0,
            arguments: [0u8; 80],
        }
    }
}

impl RazerReport {
    pub const WIRE_SIZE: usize = 90;

    /// Mirror of get_razer_report(command_class, command_id, data_size).
    pub fn new(command_class: u8, command_id: u8, data_size: u8) -> Self {
        Self {
            command_class,
            command_id,
            data_size,
            ..Default::default()
        }
    }

    /// Serialize to the 90-byte wire buffer, computing the CRC.
    pub fn serialized(&self) -> [u8; Self::WIRE_SIZE] {
        let mut b = [0u8; Self::WIRE_SIZE];
        b[0] = self.status;
        b[1] = self.transaction_id;
        b[2] = ((self.remaining_packets >> 8) & 0xFF) as u8;
        b[3] = (self.remaining_packets & 0xFF) as u8;
        b[4] = self.protocol_type;
        b[5] = self.data_size;
        b[6] = self.command_class;
        b[7] = self.command_id;
        b[8..88].copy_from_slice(&self.arguments);
        b[88] = Self::crc(&b);
        b[89] = 0;
        b
    }

    /// Parse a 90-byte response buffer back into a report.
    /// CRC mismatch is reported via the returned tuple's bool flag rather than
    /// rejecting the report (matches MacRazer's diagnostic-only behaviour).
    pub fn parse(b: &[u8]) -> Option<(Self, bool)> {
        if b.len() < Self::WIRE_SIZE {
            return None;
        }
        let mut r = Self::new(b[6], b[7], b[5]);
        r.status = b[0];
        r.transaction_id = b[1];
        r.remaining_packets = ((b[2] as u16) << 8) | (b[3] as u16);
        r.protocol_type = b[4];
        r.arguments.copy_from_slice(&b[8..88]);
        let crc_ok = b[88] == Self::crc(b);
        Some((r, crc_ok))
    }

    /// Mirror of razer_calculate_crc: xor of bytes index 2..87 inclusive.
    pub fn crc(buffer: &[u8]) -> u8 {
        let mut crc = 0u8;
        for &byte in buffer.iter().skip(2).take(86) {
            crc ^= byte;
        }
        crc
    }
}

/// Response status codes (razercommon.h "Report Responses").
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RazerStatus {
    New = 0x00,
    Busy = 0x01,
    Successful = 0x02,
    Failure = 0x03,
    Timeout = 0x04,
    NotSupported = 0x05,
}

impl TryFrom<u8> for RazerStatus {
    type Error = ();
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x00 => Ok(Self::New),
            0x01 => Ok(Self::Busy),
            0x02 => Ok(Self::Successful),
            0x03 => Ok(Self::Failure),
            0x04 => Ok(Self::Timeout),
            0x05 => Ok(Self::NotSupported),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialized_layout_matches_swift_port() {
        let mut r = RazerReport::new(0x00, 0x05, 0x01);
        r.transaction_id = 0x1f;
        r.arguments[0] = 0x01; // 1000 Hz
        let wire = r.serialized();
        assert_eq!(wire.len(), 90);
        assert_eq!(wire[0], 0);
        assert_eq!(wire[1], 0x1f);
        assert_eq!(wire[5], 0x01);
        assert_eq!(wire[6], 0x00);
        assert_eq!(wire[7], 0x05);
        assert_eq!(wire[8], 0x01);
        assert_eq!(wire[89], 0);
        assert_eq!(wire[88], RazerReport::crc(&wire));
    }

    #[test]
    fn crc_is_xor_of_bytes_2_to_87() {
        let mut buf = [0u8; 90];
        buf[2] = 0x12;
        buf[50] = 0x34;
        buf[87] = 0x56;
        assert_eq!(RazerReport::crc(&buf), 0x12 ^ 0x34 ^ 0x56);
    }

    #[test]
    fn parse_roundtrip() {
        let mut r = RazerReport::new(0x07, 0x80, 0x02);
        r.status = 0x02;
        r.transaction_id = 0x1f;
        r.arguments[1] = 200;
        let wire = r.serialized();
        let (parsed, crc_ok) = RazerReport::parse(&wire).unwrap();
        assert!(crc_ok);
        assert_eq!(parsed.status, 0x02);
        assert_eq!(parsed.command_class, 0x07);
        assert_eq!(parsed.command_id, 0x80);
        assert_eq!(parsed.arguments[1], 200);
    }

    #[test]
    fn parse_rejects_short_buffer() {
        assert!(RazerReport::parse(&[0u8; 89]).is_none());
    }

    #[test]
    fn crc_mismatch_is_flagged_not_rejected() {
        let mut wire = RazerReport::new(0, 5, 1).serialized();
        wire[20] ^= 0xff;
        let (_, crc_ok) = RazerReport::parse(&wire).unwrap();
        assert!(!crc_ok);
    }
}
