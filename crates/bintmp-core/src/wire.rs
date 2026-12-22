//! Protobuf fields, the HID frames that carry them, and the LZ4 and XOR a preset is
//! wrapped in.

/// The most protobuf one 63-byte report holds after its three-byte header.
pub const MAX_BODY: usize = 60;

/// One report to the unit. The HID layer adds the report id.
pub type Report = [u8; 63];

const START: u8 = 0x33;
const CONTINUE: u8 = 0x34;
const FINAL: u8 = 0x35;

/// What a `.preset` file is XORed with, repeated.
const PRESET_KEY: &[u8; 3] = b"JLD";

/// The largest preset body worth inflating. The unit's own limit is 300,000 bytes.
const MAX_PRESET: usize = 1 << 20;

/// A protobuf message being written.
#[derive(Default)]
pub struct Message(Vec<u8>);

impl Message {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn uint(mut self, field: u32, value: u64) -> Self {
        self.varint(u64::from(field) << 3);
        self.varint(value);
        self
    }

    pub fn float(mut self, field: u32, value: f32) -> Self {
        self.varint(u64::from(field) << 3 | 5);
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn bytes(mut self, field: u32, value: &[u8]) -> Self {
        self.varint(u64::from(field) << 3 | 2);
        self.varint(value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    pub fn string(self, field: u32, value: &str) -> Self {
        self.bytes(field, value.as_bytes())
    }

    pub fn message(self, field: u32, value: Message) -> Self {
        self.bytes(field, &value.0)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Uint(u64),
    Float(f32),
    Double(f64),
    Bytes(&'a [u8]),
}

/// A decoded protobuf message.
#[derive(Debug, Clone, PartialEq)]
pub struct Fields<'a>(Vec<(u32, Value<'a>)>);

impl<'a> Fields<'a> {
    /// `None` when anything is cut short: a clipped field still reads as a plausible,
    /// shorter value, so a partial message is worth nothing.
    pub fn parse(mut buf: &'a [u8]) -> Option<Self> {
        let mut fields = Vec::new();
        while !buf.is_empty() {
            let tag = read_varint(&mut buf)?;
            let field = u32::try_from(tag >> 3).ok().filter(|f| *f != 0)?;
            let value = match tag & 7 {
                0 => Value::Uint(read_varint(&mut buf)?),
                1 => Value::Double(f64::from_le_bytes(take(&mut buf, 8)?.try_into().ok()?)),
                2 => {
                    let len = usize::try_from(read_varint(&mut buf)?).ok()?;
                    Value::Bytes(take(&mut buf, len)?)
                }
                5 => Value::Float(f32::from_le_bytes(take(&mut buf, 4)?.try_into().ok()?)),
                _ => return None,
            };
            fields.push((field, value));
        }
        Some(Self(fields))
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, Value<'a>)> + '_ {
        self.0.iter().copied()
    }

    /// An integer field. Protobuf leaves out a zero, so a missing field reads as one.
    pub fn uint(&self, field: u32) -> u64 {
        self.iter()
            .find_map(|(f, v)| match v {
                Value::Uint(v) if f == field => Some(v),
                _ => None,
            })
            .unwrap_or(0)
    }

    pub fn float(&self, field: u32) -> Option<f32> {
        self.iter().find_map(|(f, v)| match v {
            Value::Float(v) if f == field => Some(v),
            _ => None,
        })
    }

    pub fn bytes(&self, field: u32) -> Option<&'a [u8]> {
        self.all(field).next()
    }

    pub fn string(&self, field: u32) -> Option<String> {
        self.bytes(field)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    pub fn message(&self, field: u32) -> Option<Fields<'a>> {
        Fields::parse(self.bytes(field)?)
    }

    pub fn all(&self, field: u32) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.iter().filter_map(move |(f, v)| match v {
            Value::Bytes(b) if f == field => Some(b),
            _ => None,
        })
    }
}

fn take<'a>(buf: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
    let (head, rest) = buf.split_at_checked(len)?;
    *buf = rest;
    Some(head)
}

fn read_varint(buf: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(buf, 1)?[0];
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Split a message into the reports that carry it.
pub fn frame(body: &[u8]) -> Vec<Report> {
    let count = body.len().div_ceil(MAX_BODY).max(1);
    (0..count)
        .map(|i| {
            let piece = &body[i * MAX_BODY..body.len().min((i + 1) * MAX_BODY)];
            let mut report = [0; 63];
            report[0] = match i {
                _ if i + 1 == count => FINAL,
                0 => START,
                _ => CONTINUE,
            };
            report[2] = piece.len() as u8;
            report[3..3 + piece.len()].copy_from_slice(piece);
            report
        })
        .collect()
}

/// Puts the unit's reports back together. It frames one message at a time, so a final
/// frame always closes the message that is open.
#[derive(Default)]
pub struct Reassembler(Vec<u8>);

impl Reassembler {
    pub fn push(&mut self, report: &[u8]) -> Option<Vec<u8>> {
        let [0, magic, _, len, body @ ..] = report else {
            return None;
        };
        let body = &body[..body.len().min(usize::from(*len))];
        match *magic {
            START => {
                self.0 = body.to_vec();
                None
            }
            CONTINUE => {
                self.0.extend_from_slice(body);
                None
            }
            FINAL => {
                self.0.extend_from_slice(body);
                Some(std::mem::take(&mut self.0))
            }
            _ => None,
        }
    }
}

/// A preset body as it travels: one LZ4 block with no length in front.
pub fn inflate(block: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0; MAX_PRESET];
    let len = lz4_flex::block::decompress_into(block, &mut out).ok()?;
    out.truncate(len);
    Some(out)
}

pub fn deflate(body: &[u8]) -> Vec<u8> {
    lz4_flex::block::compress(body)
}

/// Turn a `.preset` file into its JSON, or JSON into a `.preset` file.
pub fn xor_preset(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .zip(PRESET_KEY.iter().cycle())
        .map(|(byte, key)| byte ^ key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A report as the unit sends it: a leading zero, then the same frame.
    fn inbound(report: Report) -> Vec<u8> {
        [&[0], &report[..]].concat()
    }

    #[test]
    fn a_long_message_survives_its_frames() {
        for len in [0, 1, 60, 61, 120, 121, 5000] {
            let body: Vec<u8> = (0..len).map(|i| i as u8).collect();
            let mut reassembler = Reassembler::default();
            let mut done: Vec<_> = frame(&body)
                .into_iter()
                .filter_map(|r| reassembler.push(&inbound(r)))
                .collect();
            assert_eq!(done.len(), 1, "{len}");
            assert_eq!(done.pop().unwrap(), body);
        }
    }

    #[test]
    fn a_new_start_drops_a_message_that_was_cut() {
        let mut reassembler = Reassembler::default();
        let cut = frame(&[1; 200]);
        assert_eq!(reassembler.push(&inbound(cut[0])), None);
        let whole = frame(&[2; 100]);
        assert_eq!(reassembler.push(&inbound(whole[0])), None);
        assert_eq!(reassembler.push(&inbound(whole[1])), Some(vec![2; 100]));
    }

    #[test]
    fn a_cut_field_is_not_a_shorter_one() {
        let body = Message::new().string(1, "Clean").into_bytes();
        assert!(Fields::parse(&body).is_some());
        assert!(Fields::parse(&body[..body.len() - 1]).is_none());
    }

    #[test]
    fn a_preset_file_is_its_json_under_the_key() {
        let file = xor_preset(br#"{"a":1}"#);
        assert_eq!(&file[..2], &[b'{' ^ b'J', b'"' ^ b'L']);
        assert_eq!(xor_preset(&file), br#"{"a":1}"#);
    }

    #[test]
    fn a_preset_body_inflates_to_what_went_in() {
        let body = br#"{"level":0.5,"level":0.5,"level":0.5,"level":0.5}"#;
        assert_eq!(inflate(&deflate(body)).as_deref(), Some(&body[..]));
    }
}
