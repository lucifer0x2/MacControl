//! Byte layout of every message.

mod decode;
mod encode;
mod error;
mod input;
mod menu;
pub(crate) mod reader;
mod view;
mod window;

use crate::message::Message;
pub use error::DecodeError;
use reader::Reader;

const T_HELLO: u8 = 1;
const T_VIDEO_CONFIG: u8 = 2;
const T_VIDEO_FRAME: u8 = 3;
const T_STATE: u8 = 4;
const T_NO_CLIPBOARD: u8 = 5;
const T_PAUSED: u8 = 6;
const T_RESUMED: u8 = 7;
const T_VIEW_STARTED: u8 = 8;
const T_VIEW_STOPPED: u8 = 9;
const T_WINDOWS: u8 = 10;
const T_WINDOW_STATE: u8 = 11;
const T_APP_ICON: u8 = 12;
const T_WINDOW_TITLE: u8 = 13;
const T_MENUS: u8 = 14;
const T_MENU_PRESSED: u8 = 15;
const T_INPUT: u8 = 16;
const T_MAX_RESOLUTION: u8 = 17;
const T_FEEDBACK: u8 = 18;
const T_REQUEST_KEYFRAME: u8 = 19;
const T_RESEND: u8 = 20;
const T_RECOVER: u8 = 21;
const T_CONFIRM: u8 = 22;
const T_REQUEST_CLIPBOARD: u8 = 23;
const T_WATCH_CLIPBOARD: u8 = 24;
const T_CLIPBOARD_COMING: u8 = 25;
const T_PAUSE: u8 = 26;
const T_RESUME: u8 = 27;
const T_START_VIEW: u8 = 28;
const T_STOP_VIEW: u8 = 29;
const T_FOCUS_VIEW: u8 = 30;
const T_LIST_WINDOWS: u8 = 31;
const T_CLIPBOARD: u8 = 32;
const T_VIEW: u8 = 33;
const T_RESIZE_WINDOW: u8 = 34;
const T_WINDOW_INPUT: u8 = 35;
const T_LIST_MENUS: u8 = 36;
const T_PRESS_MENU: u8 = 37;

impl Message {
    /// The complete frame: length prefix, type, body.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![0u8; 4];
        self.put(&mut out);
        let len = (out.len() - 4) as u32;
        out[..4].copy_from_slice(&len.to_be_bytes());
        out
    }

    /// Decodes type plus body, that is a frame without its length prefix.
    pub fn decode(payload: &[u8]) -> Result<Message, DecodeError> {
        let mut r = Reader { buf: payload };
        let msg = Message::take(&mut r)?;
        if msg.is_about_a_window() {
            return Err(DecodeError::BadValue("a message about a window outside its view"));
        }
        match r.buf.len() {
            0 => Ok(msg),
            n => Err(DecodeError::TrailingBytes(n)),
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod view_tests;
