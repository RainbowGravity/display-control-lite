//! Pure (I/O-free) encoding of the scaler "UART over HID" protocol.
//!
//! Frames are ASCII, at most 63 bytes, sent in a HID output report with ID 1:
//!
//! * set: `5 b 0 0 R R R V V V \r` — `RRR` is a 3-char register, `VVV` the value
//! * get: `5 8 0 0 R R R \r`
//! * reply: `5 b 0 0 R R R V V V \r` (value chars at offsets 7..=9)
//!
//! Every value char is `'0' + n`, so values above 9 spill into `:;<=>?@A...`.

pub const FRAME_LEN: usize = 63;
pub const HEADER: u8 = b'5';
const BASE: u8 = b'0';
const VALUE_END: usize = 9;

/// How an integer value maps onto the value chars of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Last value char is `'0' + value` (enumerations, toggles). Reply is decoded as 3 decimal chars.
    Offset,
    /// Up to 3 decimal digits (brightness, contrast, ...).
    Decimal,
    /// Base-100 groups, one group per char (game timer counters).
    Base100,
    /// Base-1000 groups, one group per char (packed R/G/B values).
    Base1000,
    /// Reply value is the last char only.
    SingleChar,
    /// Multi-value frame built with [`PackedFrame`] (positions, schedules, ...).
    Packed,
}

#[derive(Debug, Clone, Copy)]
pub struct CommandSpec {
    pub name: &'static str,
    pub set: Option<&'static [u8]>,
    pub get: Option<&'static [u8]>,
    pub encoding: Encoding,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("command {0} cannot be written")]
    NotWritable(&'static str),
    #[error("command {0} cannot be read")]
    NotReadable(&'static str),
    #[error("value {1} out of range for {0}")]
    OutOfRange(&'static str, u32),
    #[error("malformed reply to {0}")]
    BadReply(&'static str),
}

fn groups(mut value: u32, base: u32) -> impl Iterator<Item = u32> {
    // least significant group first; zero produces no groups (as GI does)
    std::iter::from_fn(move || {
        (value != 0).then(|| {
            let g = value % base;
            value /= base;
            g
        })
    })
}

/// Build a set frame for `spec` carrying `value`.
pub fn encode_set(spec: &CommandSpec, value: u32) -> Result<Vec<u8>, ProtocolError> {
    let template = spec.set.ok_or(ProtocolError::NotWritable(spec.name))?;
    let mut frame = template.to_vec();
    if frame.len() < 3 {
        return Err(ProtocolError::NotWritable(spec.name));
    }
    let last = frame.len() - 2; // char before '\r'
    let base = match spec.encoding {
        Encoding::Decimal => Some(10),
        Encoding::Base100 => Some(100),
        Encoding::Base1000 => Some(1000),
        Encoding::Packed => return Err(ProtocolError::NotWritable(spec.name)),
        Encoding::Offset | Encoding::SingleChar => None,
    };
    match base {
        Some(b) => {
            for (i, g) in groups(value, b).enumerate() {
                if i >= 3 || last < i {
                    return Err(ProtocolError::OutOfRange(spec.name, value));
                }
                frame[last - i] = frame[last - i].wrapping_add(g as u8);
            }
        }
        None => {
            if value > (255 - BASE) as u32 {
                return Err(ProtocolError::OutOfRange(spec.name, value));
            }
            frame[last] += value as u8;
        }
    }
    Ok(frame)
}

pub fn encode_get(spec: &CommandSpec) -> Result<Vec<u8>, ProtocolError> {
    spec.get.map(<[u8]>::to_vec).ok_or(ProtocolError::NotReadable(spec.name))
}

/// Decode the integer value from a reply frame (without HID report id).
pub fn decode_value(spec: &CommandSpec, reply: &[u8]) -> Result<u32, ProtocolError> {
    if reply.len() <= VALUE_END || reply[0] != HEADER {
        return Err(ProtocolError::BadReply(spec.name));
    }
    let ch = |i: usize| reply[VALUE_END - i].wrapping_sub(BASE) as u32;
    let v = match spec.encoding {
        Encoding::SingleChar => ch(0),
        Encoding::Base1000 => ch(0) + ch(1) * 1000 + ch(2) * 1_000_000,
        Encoding::Base100 => ch(0) + ch(1) * 100 + ch(2) * 10_000,
        _ => ch(0) + ch(1) * 10 + ch(2) * 100,
    };
    Ok(v)
}

/// Reply value chars 7..=9 as raw bytes (GI's `cmdByte`).
pub fn value_chars(reply: &[u8]) -> Option<[u8; 3]> {
    reply.get(7..10).map(|s| [s[0], s[1], s[2]])
}

/// Length-prefixed ASCII string reply (`PanelName`): len at [7], text from [8].
pub fn decode_pstring(reply: &[u8]) -> Option<String> {
    let n = *reply.get(7)? as usize;
    let s = reply.get(8..8 + n)?;
    Some(String::from_utf8_lossy(s).trim_end_matches('\0').to_string())
}

/// Packed multi-value frame (GI `SetSpecialCommand`): 6-byte header from the
/// command template, then one `'0'+v` char per value, `\r` at offset 25.
pub struct PackedFrame {
    buf: Vec<u8>,
}

impl PackedFrame {
    pub const VALUES: usize = 19;

    pub fn new(spec: &CommandSpec) -> Result<Self, ProtocolError> {
        let t = spec.set.ok_or(ProtocolError::NotWritable(spec.name))?;
        if spec.encoding != Encoding::Packed {
            return Err(ProtocolError::NotWritable(spec.name));
        }
        Ok(Self { buf: t[..6].to_vec() })
    }

    pub fn push(&mut self, v: u8) -> &mut Self {
        if self.buf.len() < 6 + Self::VALUES {
            self.buf.push(BASE.wrapping_add(v));
        }
        self
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.buf.resize(25, 0);
        self.buf.push(b'\r');
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cmd;

    #[test]
    fn brightness_roundtrip() {
        let s = Cmd::Brightness.spec();
        assert_eq!(encode_set(&s, 75).unwrap(), b"5b00400075\r");
        assert_eq!(encode_set(&s, 100).unwrap(), b"5b00400100\r");
        assert_eq!(encode_set(&s, 0).unwrap(), b"5b00400000\r");
        assert_eq!(decode_value(&s, b"5b00400032\r").unwrap(), 32);
    }

    #[test]
    fn offset_values() {
        let s = Cmd::GamingMode.spec();
        assert_eq!(encode_set(&s, 12).unwrap(), b"5b0020000<\r");
        assert_eq!(decode_value(&s, b"5b0020000<\r").unwrap(), 12);
    }

    #[test]
    fn model_single_char() {
        let s = Cmd::Model.spec();
        assert_eq!(decode_value(&s, &[b'5', b'b', b'0', b'0', b'1', b'4', b'0', b'0', b'0', 0x9f, b'\r']).unwrap(), 111);
    }

    #[test]
    fn base1000_color() {
        let s = Cmd::Color.spec();
        let f = encode_set(&s, 50 * 1_000_000 + 60 * 1000 + 70).unwrap();
        assert_eq!(decode_value(&s, &f).unwrap(), 50_060_070);
    }

    #[test]
    fn panel_name() {
        let mut r = b"5b001?0".to_vec();
        r.push(4);
        r.extend_from_slice(b"QMC3");
        assert_eq!(decode_pstring(&r).unwrap(), "QMC3");
    }
}
