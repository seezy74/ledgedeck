//! The framing of Discord's local socket: opcode and length as little endian
//! `u32`, then the body.

use std::fmt;

pub const HANDSHAKE: u32 = 0;
pub const FRAME: u32 = 1;
pub const CLOSE: u32 = 2;
pub const PING: u32 = 3;
pub const PONG: u32 = 4;

const HEADER: usize = 8;
/// Longer bodies are refused before they are read.
pub const MAX_BODY: usize = 1024 * 1024;

#[derive(PartialEq, Eq)]
pub struct Frame {
    pub op: u32,
    pub body: Vec<u8>,
}

/// Bodies can contain tokens.
impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame {{ op: {}, {} bytes }}", self.op, self.body.len())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct TooLong;

pub fn encode(op: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(body.len()).expect("our own frames are small");
    let mut frame = Vec::with_capacity(HEADER + body.len());
    frame.extend(op.to_le_bytes());
    frame.extend(length.to_le_bytes());
    frame.extend(body);
    frame
}

/// Puts frames together from whatever pieces the socket delivers.
#[derive(Default)]
pub struct Decoder {
    buffer: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend(bytes);
    }

    /// `None` until the next frame is complete.
    pub fn take(&mut self) -> Result<Option<Frame>, TooLong> {
        let Some((op, rest)) = self.buffer.split_first_chunk() else {
            return Ok(None);
        };
        let Some((length, rest)) = rest.split_first_chunk() else {
            return Ok(None);
        };
        let length = u32::from_le_bytes(*length) as usize;
        if length > MAX_BODY {
            return Err(TooLong);
        }
        let Some(body) = rest.get(..length) else {
            return Ok(None);
        };
        let frame = Frame {
            op: u32::from_le_bytes(*op),
            body: body.to_vec(),
        };
        self.buffer.drain(..HEADER + length);
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(op: u32, body: &[u8]) -> Frame {
        Frame {
            op,
            body: body.to_vec(),
        }
    }

    #[test]
    fn the_header_is_little_endian() {
        assert_eq!(encode(1, b"{}"), b"\x01\0\0\0\x02\0\0\0{}");
        assert_eq!(encode(3, b""), b"\x03\0\0\0\0\0\0\0");
    }

    #[test]
    fn a_split_frame_is_put_together() {
        let mut decoder = Decoder::default();
        let bytes = encode(FRAME, b"hello");
        let (last, rest) = bytes.split_last().unwrap();
        for byte in rest {
            decoder.push(&[*byte]);
            assert_eq!(decoder.take(), Ok(None));
        }
        decoder.push(&[*last]);
        assert_eq!(decoder.take(), Ok(Some(frame(FRAME, b"hello"))));
        assert_eq!(decoder.take(), Ok(None));
    }

    #[test]
    fn frames_stuck_together_are_separated() {
        let mut decoder = Decoder::default();
        let third = encode(FRAME, b"third");
        let mut bytes = encode(FRAME, b"first");
        bytes.extend(encode(PING, b""));
        bytes.extend(&third[..9]);
        decoder.push(&bytes);
        assert_eq!(decoder.take(), Ok(Some(frame(FRAME, b"first"))));
        assert_eq!(decoder.take(), Ok(Some(frame(PING, b""))));
        assert_eq!(decoder.take(), Ok(None));
        decoder.push(&third[9..]);
        assert_eq!(decoder.take(), Ok(Some(frame(FRAME, b"third"))));
    }

    #[test]
    fn one_mebibyte_is_the_limit() {
        let mut decoder = Decoder::default();
        decoder.push(&encode(FRAME, &vec![b'x'; MAX_BODY]));
        assert_eq!(decoder.take().unwrap().unwrap().body.len(), MAX_BODY);

        // The header alone is enough to refuse.
        decoder.push(&encode(FRAME, &vec![b'x'; MAX_BODY + 1])[..HEADER]);
        assert_eq!(decoder.take(), Err(TooLong));
    }

    #[test]
    fn debug_hides_the_body() {
        assert_eq!(
            format!("{:?}", frame(1, b"token")),
            "Frame { op: 1, 5 bytes }"
        );
    }
}
