//! What the viewer and the program of a local window say to each other over
//! their socket: a `u32` length, a byte for the kind, and the rest. What is
//! about the host's window is in the protocol's own encoding, inside its
//! envelope for a view. Integers are big-endian.

mod from_window;
mod reader;
mod to_window;

pub(crate) use from_window::FromWindow;
pub(crate) use to_window::{Label, ToWindow};

use macremote_proto::{DecodeError, Message};
use std::io::{self, Read};

/// One direction of the conversation.
pub(crate) trait Wire: Sized {
    /// The longest kind and rest. Nothing longer is read, nor room made for it.
    const LIMIT: usize;
    fn put(&self, out: &mut Vec<u8>);
    fn take(kind: u8, rest: &[u8]) -> Result<Self, DecodeError>;

    fn encode(&self) -> Vec<u8> {
        let mut out = vec![0; 4];
        self.put(&mut out);
        let length = (out.len() - 4) as u32;
        out[..4].copy_from_slice(&length.to_be_bytes());
        out
    }

    /// Blocks until one message has arrived. `UnexpectedEof` when the other side
    /// is gone, `InvalidData` for anything it should not have said.
    fn read(stream: &mut impl Read) -> io::Result<Self> {
        let mut length = [0; 4];
        stream.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        if length == 0 || length > Self::LIMIT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a message of {length} bytes")));
        }
        let mut message = vec![0; length];
        stream.read_exact(&mut message)?;
        Self::take(message[0], &message[1..]).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

/// Puts a message of the protocol, which brings a length of its own.
fn put_message(kind: u8, message: &Message, out: &mut Vec<u8>) {
    out.push(kind);
    out.extend_from_slice(&message.encode()[4..]);
}

#[cfg(test)]
mod tests;
