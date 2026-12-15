//! From the window to the viewer.

use super::reader::Reader;
use super::{put_message, Wire};
use crate::display::ShowError;
use macremote_proto::{DecodeError, Message, Name, Size, ViewKey, WindowInput};

const OPENED: u8 = 1;
const ANSWER: u8 = 2;
const COVERS: u8 = 3;
const FOCUS: u8 = 4;
const CLOSED: u8 = 5;
const FOR_HOST: u8 = 6;

/// `PartialEq` and no `Debug`: the input is what the user types.
#[derive(Clone, PartialEq)]
pub(crate) enum FromWindow {
    /// It is on screen.
    Opened,
    /// What became of a `Configure` or a `Show`.
    Answer {
        question: u32,
        outcome: Result<(), ShowError>,
    },
    /// The picture can be this many pixels large.
    Covers {
        width: u16,
        height: u16,
    },
    Focus(bool),
    /// The user closed it. The end of the connection follows.
    Closed,
    Input(ViewKey, WindowInput),
    Resize {
        key: ViewKey,
        request: u32,
        points: Size,
    },
    /// The menus of the host's app are wanted, as they are now.
    ListMenus {
        key: ViewKey,
        request: u32,
    },
    /// The user chose this item of them.
    PressMenu {
        key: ViewKey,
        request: u32,
        path: Vec<u16>,
        title: Name,
    },
}

impl Wire for FromWindow {
    /// A menu item's title is the longest part.
    const LIMIT: usize = 512;

    fn put(&self, out: &mut Vec<u8>) {
        match self {
            FromWindow::Opened => out.push(OPENED),
            FromWindow::Answer { question, outcome } => {
                out.push(ANSWER);
                out.extend_from_slice(&question.to_be_bytes());
                let (kind, status) = match outcome {
                    Ok(()) => (0, 0),
                    Err(ShowError::NoFormat) => (1, 0),
                    Err(ShowError::RendererFailed) => (2, 0),
                    Err(ShowError::CoreMedia(status)) => (3, *status),
                    Err(ShowError::NoAnswer) => (4, 0),
                };
                out.push(kind);
                out.extend_from_slice(&status.to_be_bytes());
            }
            FromWindow::Covers { width, height } => {
                out.push(COVERS);
                out.extend_from_slice(&width.to_be_bytes());
                out.extend_from_slice(&height.to_be_bytes());
            }
            FromWindow::Focus(on) => out.extend_from_slice(&[FOCUS, *on as u8]),
            FromWindow::Closed => out.push(CLOSED),
            FromWindow::Input(key, input) => put_message(FOR_HOST, &Message::WindowInput(*input).in_view(*key), out),
            FromWindow::Resize { key, request, points } => {
                let message = Message::ResizeWindow { request: *request, points: *points };
                put_message(FOR_HOST, &message.in_view(*key), out);
            }
            FromWindow::ListMenus { key, request } => {
                put_message(FOR_HOST, &Message::ListMenus { request: *request }.in_view(*key), out);
            }
            FromWindow::PressMenu { key, request, path, title } => {
                let message = Message::PressMenu { request: *request, path: path.clone(), title: title.clone() };
                put_message(FOR_HOST, &message.in_view(*key), out);
            }
        }
    }

    fn take(kind: u8, rest: &[u8]) -> Result<FromWindow, DecodeError> {
        let mut r = Reader(rest);
        let message = match kind {
            OPENED => FromWindow::Opened,
            ANSWER => {
                let question = r.u32()?;
                let (kind, status) = (r.u8()?, i32::from_be_bytes(r.array()?));
                let outcome = match kind {
                    0 => Ok(()),
                    1 => Err(ShowError::NoFormat),
                    2 => Err(ShowError::RendererFailed),
                    3 => Err(ShowError::CoreMedia(status)),
                    4 => Err(ShowError::NoAnswer),
                    _ => return Err(DecodeError::BadValue("answer")),
                };
                FromWindow::Answer { question, outcome }
            }
            COVERS => FromWindow::Covers { width: r.u16()?, height: r.u16()? },
            FOCUS => FromWindow::Focus(r.flag()?),
            CLOSED => FromWindow::Closed,
            FOR_HOST => return for_host(rest),
            other => return Err(DecodeError::UnknownType(other)),
        };
        r.end(message)
    }
}

fn for_host(message: &[u8]) -> Result<FromWindow, DecodeError> {
    if let Message::View { key, message } = Message::decode(message)? {
        match *message {
            Message::WindowInput(input) => return Ok(FromWindow::Input(key, input)),
            Message::ResizeWindow { request, points } => return Ok(FromWindow::Resize { key, request, points }),
            Message::ListMenus { request } => return Ok(FromWindow::ListMenus { key, request }),
            Message::PressMenu { request, path, title } => {
                return Ok(FromWindow::PressMenu { key, request, path, title });
            }
            _ => {}
        }
    }
    Err(DecodeError::BadValue("a message that is not for the host"))
}
