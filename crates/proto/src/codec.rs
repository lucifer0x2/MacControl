//! Byte layout of every message.

mod input;
pub(crate) mod reader;

use crate::message::{Feedback, MaxRes, Message, NoClipboard, MAX_CLIPBOARD_LEN};
use input::{decode_input, encode_input};
use reader::Reader;
use std::fmt;

const T_HELLO: u8 = 1;
const T_VIDEO_CONFIG: u8 = 2;
const T_VIDEO_FRAME: u8 = 3;
const T_STATE: u8 = 4;
const T_NO_CLIPBOARD: u8 = 5;
const T_PAUSED: u8 = 6;
const T_RESUMED: u8 = 7;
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
const T_CLIPBOARD: u8 = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Empty,
    UnknownType(u8),
    Truncated,
    BadValue(&'static str),
    TrailingBytes(usize),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Empty => write!(f, "empty message"),
            DecodeError::UnknownType(t) => write!(f, "unknown message type {t}"),
            DecodeError::Truncated => write!(f, "message is shorter than its type requires"),
            DecodeError::BadValue(what) => write!(f, "invalid value for {what}"),
            DecodeError::TrailingBytes(n) => write!(f, "{n} unexpected bytes after the message"),
        }
    }
}

impl std::error::Error for DecodeError {}

impl Message {
    /// The complete frame: length prefix, type, body.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![0u8; 4];
        match self {
            Message::Hello { version, width, height, locked } => {
                out.push(T_HELLO);
                out.extend(version.to_be_bytes());
                out.extend(width.to_be_bytes());
                out.extend(height.to_be_bytes());
                out.push(*locked as u8);
            }
            Message::VideoConfig { width, height, fps, parameter_sets } => {
                out.push(T_VIDEO_CONFIG);
                out.extend(width.to_be_bytes());
                out.extend(height.to_be_bytes());
                out.push(*fps);
                out.push(parameter_sets.len() as u8);
                for set in parameter_sets {
                    out.extend((set.len() as u16).to_be_bytes());
                    out.extend(set);
                }
            }
            Message::VideoFrame { number, capture_us, keyframe, data } => {
                out.reserve(14 + data.len());
                out.push(T_VIDEO_FRAME);
                out.extend(number.to_be_bytes());
                out.extend(capture_us.to_be_bytes());
                out.push(*keyframe as u8);
                out.extend(data);
            }
            Message::State { locked, bitrate_bps } => {
                out.push(T_STATE);
                out.push(*locked as u8);
                out.extend(bitrate_bps.to_be_bytes());
            }
            Message::Paused { first_frame, clipboard_sent, locked, lock_failed } => {
                out.push(T_PAUSED);
                out.extend(first_frame.to_be_bytes());
                out.extend(clipboard_sent.to_be_bytes());
                out.extend([*locked as u8, *lock_failed as u8]);
            }
            Message::Resumed { locked } => out.extend([T_RESUMED, *locked as u8]),
            Message::Input(event) => {
                out.push(T_INPUT);
                encode_input(event, &mut out);
            }
            Message::MaxResolution { cap, view_width, view_height } => {
                out.push(T_MAX_RESOLUTION);
                out.push(cap.to_wire());
                out.extend(view_width.to_be_bytes());
                out.extend(view_height.to_be_bytes());
            }
            Message::Feedback(fb) => {
                out.push(T_FEEDBACK);
                out.extend(fb.frames.to_be_bytes());
                out.extend(fb.delay_p50_ms.to_be_bytes());
                out.extend(fb.delay_p95_ms.to_be_bytes());
                out.extend(fb.delay_max_ms.to_be_bytes());
                out.extend(fb.bytes.to_be_bytes());
                out.extend(fb.lost.to_be_bytes());
                out.extend(fb.repaired.to_be_bytes());
            }
            Message::RequestKeyframe => out.push(T_REQUEST_KEYFRAME),
            Message::Resend { frame, fragments } => {
                out.push(T_RESEND);
                out.extend(frame.to_be_bytes());
                out.extend((fragments.len() as u16).to_be_bytes());
                for index in fragments {
                    out.extend(index.to_be_bytes());
                }
            }
            Message::Recover { from } => {
                out.push(T_RECOVER);
                out.extend(from.to_be_bytes());
            }
            Message::Confirm { frame } => {
                out.push(T_CONFIRM);
                out.extend(frame.to_be_bytes());
            }
            Message::RequestClipboard => out.push(T_REQUEST_CLIPBOARD),
            Message::WatchClipboard { on } => out.extend([T_WATCH_CLIPBOARD, *on as u8]),
            Message::ClipboardComing => out.push(T_CLIPBOARD_COMING),
            Message::Pause { lock_screen } => out.extend([T_PAUSE, *lock_screen as u8]),
            Message::Resume => out.push(T_RESUME),
            Message::NoClipboard(why) => out.extend([
                T_NO_CLIPBOARD,
                match why {
                    NoClipboard::Nothing => 0,
                    NoClipboard::TooLong => 1,
                    NoClipboard::Denied => 2,
                },
            ]),
            Message::Clipboard { text } => {
                out.push(T_CLIPBOARD);
                out.extend(text.as_bytes());
            }
        }
        let len = (out.len() - 4) as u32;
        out[..4].copy_from_slice(&len.to_be_bytes());
        out
    }

    /// Decodes type plus body, that is a frame without its length prefix.
    pub fn decode(payload: &[u8]) -> Result<Message, DecodeError> {
        let mut r = Reader { buf: payload };
        let kind = r.u8().map_err(|_| DecodeError::Empty)?;
        let msg = match kind {
            T_HELLO => {
                Message::Hello { version: r.u16()?, width: r.u32()?, height: r.u32()?, locked: r.flag("locked")? }
            }
            T_VIDEO_CONFIG => {
                let (width, height, fps) = (r.u32()?, r.u32()?, r.u8()?);
                let count = r.u8()?;
                let mut parameter_sets = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    let len = r.u16()? as usize;
                    parameter_sets.push(r.take(len)?.to_vec());
                }
                Message::VideoConfig { width, height, fps, parameter_sets }
            }
            T_VIDEO_FRAME => Message::VideoFrame {
                number: r.u32()?,
                capture_us: r.u64()?,
                keyframe: r.flag("keyframe")?,
                data: r.rest().to_vec(),
            },
            T_STATE => Message::State { locked: r.flag("locked")?, bitrate_bps: r.u32()? },
            T_PAUSED => Message::Paused {
                first_frame: r.u32()?,
                clipboard_sent: r.u32()?,
                locked: r.flag("locked")?,
                lock_failed: r.flag("lock failed")?,
            },
            T_RESUMED => Message::Resumed { locked: r.flag("locked")? },
            T_INPUT => Message::Input(decode_input(&mut r)?),
            T_MAX_RESOLUTION => Message::MaxResolution {
                cap: MaxRes::from_wire(r.u8()?).ok_or(DecodeError::BadValue("max resolution"))?,
                view_width: r.u16()?,
                view_height: r.u16()?,
            },
            T_FEEDBACK => Message::Feedback(Feedback {
                frames: r.u16()?,
                delay_p50_ms: r.u16()?,
                delay_p95_ms: r.u16()?,
                delay_max_ms: r.u16()?,
                bytes: r.u32()?,
                lost: r.u16()?,
                repaired: r.u16()?,
            }),
            T_REQUEST_KEYFRAME => Message::RequestKeyframe,
            T_RESEND => {
                let (frame, count) = (r.u32()?, r.u16()?);
                let fragments = (0..count).map(|_| r.u16()).collect::<Result<_, _>>()?;
                Message::Resend { frame, fragments }
            }
            T_RECOVER => Message::Recover { from: r.u32()? },
            T_CONFIRM => Message::Confirm { frame: r.u32()? },
            T_REQUEST_CLIPBOARD => Message::RequestClipboard,
            T_WATCH_CLIPBOARD => Message::WatchClipboard { on: r.flag("watch clipboard")? },
            T_CLIPBOARD_COMING => Message::ClipboardComing,
            T_PAUSE => Message::Pause { lock_screen: r.flag("lock screen")? },
            T_RESUME => Message::Resume,
            T_NO_CLIPBOARD => Message::NoClipboard(match r.u8()? {
                0 => NoClipboard::Nothing,
                1 => NoClipboard::TooLong,
                2 => NoClipboard::Denied,
                _ => return Err(DecodeError::BadValue("no clipboard")),
            }),
            T_CLIPBOARD => {
                let text = r.rest();
                if text.len() > MAX_CLIPBOARD_LEN {
                    return Err(DecodeError::BadValue("clipboard length"));
                }
                let text = std::str::from_utf8(text).map_err(|_| DecodeError::BadValue("clipboard text"))?;
                Message::Clipboard { text: text.to_string() }
            }
            other => return Err(DecodeError::UnknownType(other)),
        };
        match r.buf.len() {
            0 => Ok(msg),
            n => Err(DecodeError::TrailingBytes(n)),
        }
    }
}

#[cfg(test)]
mod tests;
