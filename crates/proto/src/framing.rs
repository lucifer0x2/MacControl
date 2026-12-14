//! Reading and writing whole messages on a byte stream.

use crate::message::Message;
use std::io::{self, Read, Write};

/// Largest accepted `type + body`. A keyframe of a 3024x1964 screen is well
/// under 2 MB; anything near this limit is a corrupt or hostile stream.
pub const MAX_MESSAGE_LEN: usize = 16 * 1024 * 1024;

pub fn write_message<W: Write>(w: &mut W, msg: &Message) -> io::Result<()> {
    w.write_all(&msg.encode())
}

/// Blocks until one message has arrived. A stream that ends cleanly between
/// messages gives `UnexpectedEof`; a malformed message gives `InvalidData`.
pub fn read_message<R: Read>(r: &mut R) -> io::Result<Message> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 || len > MAX_MESSAGE_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("message length {len} is outside 1..={MAX_MESSAGE_LEN}"),
        ));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Message::decode(&payload).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::{InputEvent, MaxRes};
    use std::io::Cursor;

    #[test]
    fn messages_are_read_back_in_order() {
        let sent = [
            Message::Hello { version: 1, width: 10, height: 20, locked: false },
            Message::VideoFrame { number: 1, capture_us: 5, keyframe: true, data: vec![9; 70_000] },
            Message::Input(InputEvent::Key { code: 1, down: false, flags: 0 }),
            Message::MaxResolution { cap: MaxRes::Native, view_width: 5, view_height: 6 },
        ];
        let mut wire = Vec::new();
        for msg in &sent {
            write_message(&mut wire, msg).unwrap();
        }
        let mut r = Cursor::new(wire);
        for msg in &sent {
            assert_eq!(&read_message(&mut r).unwrap(), msg);
        }
        assert_eq!(read_message(&mut r).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_stream_cut_inside_a_message_is_an_eof() {
        let wire = Message::State { locked: true, bitrate_bps: 5 }.encode();
        let mut r = Cursor::new(&wire[..wire.len() - 1]);
        assert_eq!(read_message(&mut r).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn absurd_lengths_are_refused_before_allocating() {
        for len in [0u32, MAX_MESSAGE_LEN as u32 + 1, u32::MAX] {
            let mut r = Cursor::new(len.to_be_bytes().to_vec());
            assert_eq!(read_message(&mut r).unwrap_err().kind(), io::ErrorKind::InvalidData);
        }
    }

    #[test]
    fn a_malformed_body_is_invalid_data() {
        let mut r = Cursor::new(vec![0, 0, 0, 1, 99]);
        assert_eq!(read_message(&mut r).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
