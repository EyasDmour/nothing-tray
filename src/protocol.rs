//! The slice of the Nothing RFCOMM protocol needed to read battery levels.
//!
//! Frame: `55 | control | 01 | command u16 LE | payload length u16 LE | op id | payload [| CRC16 LE]`.

pub const SERVICE_UUID: u128 = 0xaeac4a03_dff5_498f_843a_34487cf133eb;

const GET_BATTERY: u16 = 0xC007;
const BATTERY_REPLY: u16 = 0x4007;
const BATTERY_PUSH: u16 = 0xE001;

const SYNC: u8 = 0x55;
const HEADER_LEN: usize = 8;
/// Control bit 5: the frame ends with a CRC.
const CRC_FLAG: u8 = 0x20;
/// Longer lengths are treated as corruption, so a bad header can't stall the stream.
const MAX_PAYLOAD: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub command: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub level: u8,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Battery {
    pub left: Option<Reading>,
    pub right: Option<Reading>,
    pub case: Option<Reading>,
    /// Headphones and neckbands report one battery instead of left and right.
    pub single: Option<Reading>,
}

pub fn battery_request(op_id: u8) -> Vec<u8> {
    let [low, high] = GET_BATTERY.to_le_bytes();
    let mut frame = vec![SYNC, 0x60, 0x01, low, high, 0, 0, op_id];
    frame.extend(crc16(&frame).to_le_bytes());
    frame
}

impl Frame {
    /// The battery levels in this frame, or `None` if it is about something else.
    pub fn battery(&self) -> Option<Battery> {
        if !matches!(self.command, BATTERY_REPLY | BATTERY_PUSH) {
            return None;
        }
        let (&count, entries) = self.payload.split_first()?;
        let mut battery = Battery::default();
        for &[part, value] in entries.as_chunks().0.iter().take(count as usize) {
            let reading = Some(Reading { level: (value & 0x7F).min(100), charging: value & 0x80 != 0 });
            match part {
                0x02 => battery.left = reading,
                0x03 => battery.right = reading,
                0x04 => battery.case = reading,
                0x06 => battery.single = reading,
                _ => {}
            }
        }
        Some(battery)
    }
}

#[derive(Default)]
pub struct StreamParser {
    buffer: Vec<u8>,
}

impl StreamParser {
    pub fn feed(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    pub fn next_frame(&mut self) -> Option<Frame> {
        loop {
            let start = self.buffer.iter().position(|b| *b == SYNC).unwrap_or(self.buffer.len());
            self.buffer.drain(..start);
            if self.buffer.len() < HEADER_LEN {
                return None;
            }
            let header = &self.buffer[..HEADER_LEN];
            let has_crc = header[1] & CRC_FLAG != 0;
            let command = u16::from_le_bytes([header[3], header[4]]);
            let payload_end = HEADER_LEN + u16::from_le_bytes([header[5], header[6]]) as usize;
            if header[2] != 0x01 || payload_end > HEADER_LEN + MAX_PAYLOAD {
                self.buffer.remove(0);
                continue;
            }
            let end = payload_end + if has_crc { 2 } else { 0 };
            if self.buffer.len() < end {
                return None;
            }
            if has_crc && self.buffer[payload_end..end] != crc16(&self.buffer[..payload_end]).to_le_bytes() {
                self.buffer.remove(0);
                continue;
            }
            let payload = self.buffer[HEADER_LEN..payload_end].to_vec();
            self.buffer.drain(..end);
            return Some(Frame { command, payload });
        }
    }
}

/// CRC-16/MODBUS.
fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |crc, byte| {
        (0..8)
            .fold(crc ^ u16::from(*byte), |crc, _| if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_crc(mut frame: Vec<u8>) -> Vec<u8> {
        let crc = crc16(&frame);
        frame.extend(crc.to_le_bytes());
        frame
    }

    fn reply() -> Vec<u8> {
        with_crc(vec![0x55, 0x60, 0x01, 0x07, 0x40, 0x05, 0x00, 0x01, 0x02, 0x02, 0x50, 0x03, 0x4B])
    }

    const PUSH: [u8; 11] = [0x55, 0x00, 0x01, 0x01, 0xE0, 0x03, 0x00, 0x00, 0x01, 0x04, 0x3C];

    fn frames(chunks: &[&[u8]]) -> Vec<Frame> {
        let mut parser = StreamParser::default();
        let mut out = vec![];
        for chunk in chunks {
            parser.feed(chunk);
            while let Some(frame) = parser.next_frame() {
                out.push(frame);
            }
        }
        out
    }

    fn battery(command: u16, payload: &[u8]) -> Option<Battery> {
        Frame { command, payload: payload.to_vec() }.battery()
    }

    #[test]
    fn crc_matches_the_modbus_check_value() {
        assert_eq!(crc16(b"123456789"), 0x4B37);
    }

    #[test]
    fn battery_request_has_header_op_id_and_crc() {
        let request = battery_request(7);
        assert_eq!(request[..8], [0x55, 0x60, 0x01, 0x07, 0xC0, 0x00, 0x00, 0x07]);
        assert_eq!(request[8..], crc16(&request[..8]).to_le_bytes());
    }

    #[test]
    fn parses_frames_split_at_every_byte() {
        let wire = [reply(), PUSH.to_vec()].concat();
        let chunks: Vec<&[u8]> = wire.chunks(1).collect();
        let got = frames(&chunks);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], Frame { command: 0x4007, payload: vec![0x02, 0x02, 0x50, 0x03, 0x4B] });
        assert_eq!(got[1], Frame { command: 0xE001, payload: vec![0x01, 0x04, 0x3C] });
    }

    #[test]
    fn skips_garbage_and_corrupt_frames() {
        let mut corrupt = reply();
        *corrupt.last_mut().unwrap() ^= 0xFF;
        let wire = [vec![0xAA, 0x55, 0xBB], corrupt, reply()].concat();
        assert_eq!(frames(&[&wire]).len(), 1);
    }

    #[test]
    fn oversized_length_does_not_swallow_the_next_frame() {
        let bad = [0x55, 0x60, 0x01, 0x07, 0x40, 0xFF, 0xFF, 0x01];
        assert_eq!(frames(&[&bad, &reply()]).len(), 1);
    }

    #[test]
    fn crc_is_checked_whenever_the_control_flag_is_set() {
        let mut frame = with_crc(vec![0x55, 0x20, 0x01, 0x01, 0xE0, 0x01, 0x00, 0x00, 0x00]);
        assert_eq!(frames(&[&frame]).len(), 1);
        *frame.last_mut().unwrap() ^= 0xFF;
        assert_eq!(frames(&[&frame]).len(), 0);
    }

    #[test]
    fn headers_without_the_fixed_third_byte_are_skipped() {
        let mut frame = PUSH;
        frame[2] = 0x02;
        assert_eq!(frames(&[&frame]).len(), 0);
    }

    #[test]
    fn battery_ignores_bytes_after_the_counted_entries() {
        let got = battery(BATTERY_REPLY, &[1, 0x02, 50, 0x03, 60]).unwrap();
        assert_eq!(got.right, None);
    }

    #[test]
    fn battery_separates_level_from_charging_bit() {
        let got = battery(BATTERY_REPLY, &[3, 0x02, 0x80 | 85, 0x03, 80, 0x04, 0]).unwrap();
        assert_eq!(got.left, Some(Reading { level: 85, charging: true }));
        assert_eq!(got.right, Some(Reading { level: 80, charging: false }));
        assert_eq!(got.case, Some(Reading { level: 0, charging: false }));
        assert_eq!(got.single, None);
    }

    #[test]
    fn battery_reads_single_unit_headsets_and_clamps() {
        let got = battery(BATTERY_PUSH, &[1, 0x06, 120]).unwrap();
        assert_eq!(got.single, Some(Reading { level: 100, charging: false }));
    }

    #[test]
    fn battery_tolerates_truncated_and_empty_payloads() {
        let got = battery(BATTERY_REPLY, &[3, 0x02, 50, 0x03]).unwrap();
        assert_eq!(got, Battery { left: Some(Reading { level: 50, charging: false }), ..Default::default() });
        assert_eq!(battery(BATTERY_REPLY, &[]), None);
    }

    #[test]
    fn other_commands_are_not_battery_readings() {
        assert_eq!(battery(0xE003, &[1, 0x02, 50]), None);
    }
}
