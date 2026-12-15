//! From the viewer to the window.

use super::reader::{put_name, Reader};
use super::{put_message, Wire};
use crate::helper::Cover;
use macremote_proto::{
    AppIcon, DecodeError, MenuItem, MenuOutcome, Message, Name, StopReason, ViewKey, WindowState, MAX_MESSAGE_LEN,
};

const WHO: u8 = 1;
const TITLE: u8 = 2;
const AWAIT: u8 = 3;
const COVER: u8 = 4;
const CONFIGURE: u8 = 5;
const SHOW: u8 = 6;
const CLEAR: u8 = 7;
const ICON: u8 = 8;
const STATE: u8 = 9;
const ABOUT_MENUS: u8 = 10;

/// HEVC has three; an encoder may split them further.
const MAX_PARAMETER_SETS: usize = 16;

/// Which frame of which view it is.
pub(crate) type Label = (ViewKey, u32);

#[derive(Clone, PartialEq)]
pub(crate) enum ToWindow {
    /// First of all; the window opens with it.
    Who {
        title: Name,
        app: Name,
        host: Name,
    },
    Title(Name),
    Icon(AppIcon),
    State(ViewKey, WindowState),
    /// The host's answer to `FromWindow::ListMenus`.
    Menus(ViewKey, u32, Vec<MenuItem>),
    /// The same to `FromWindow::PressMenu`.
    MenuPressed(ViewKey, u32, MenuOutcome),
    /// Pictures of this view come next, and older ones count no more.
    Await(ViewKey),
    Cover(Cover),
    /// This and `Show` are questions: each has one `Answer`, in order.
    Configure {
        question: u32,
        parameter_sets: Vec<Vec<u8>>,
    },
    Show {
        question: u32,
        label: Option<Label>,
        capture_us: u64,
        data: Vec<u8>,
    },
    Clear,
}

/// Every cover with the byte that stands for it.
const COVERS: [(u8, Cover); 9] = [
    (0, Cover::Paused),
    (1, Cover::ConnectionLost),
    (2, Cover::Stopped(StopReason::Asked)),
    (3, Cover::Stopped(StopReason::SourceClosed)),
    (4, Cover::Stopped(StopReason::Locked)),
    (5, Cover::Stopped(StopReason::NotAvailable)),
    (6, Cover::Stopped(StopReason::NoPermission)),
    (7, Cover::Stopped(StopReason::CaptureFailed)),
    (8, Cover::Stopped(StopReason::EncoderFailed)),
];

impl Wire for ToWindow {
    /// A frame as large as the host may send one, and what goes with it.
    const LIMIT: usize = MAX_MESSAGE_LEN + 64;

    fn put(&self, out: &mut Vec<u8>) {
        match self {
            ToWindow::Who { title, app, host } => {
                out.push(WHO);
                [title, app, host].into_iter().for_each(|name| put_name(name, out));
            }
            ToWindow::Title(title) => {
                out.push(TITLE);
                put_name(title, out);
            }
            ToWindow::Icon(icon) => {
                out.push(ICON);
                out.extend_from_slice(icon.png());
            }
            ToWindow::State(key, state) => put_message(STATE, &Message::WindowState(*state).in_view(*key), out),
            ToWindow::Menus(key, request, menus) => {
                let message = Message::Menus { request: *request, menus: menus.clone() };
                put_message(ABOUT_MENUS, &message.in_view(*key), out);
            }
            ToWindow::MenuPressed(key, request, outcome) => {
                let message = Message::MenuPressed { request: *request, outcome: *outcome };
                put_message(ABOUT_MENUS, &message.in_view(*key), out);
            }
            ToWindow::Await(key) => {
                out.push(AWAIT);
                out.extend_from_slice(&key.prefix());
            }
            ToWindow::Cover(cover) => {
                let known = COVERS.iter().find(|(_, other)| other == cover);
                out.extend_from_slice(&[COVER, known.expect("every cover is listed").0]);
            }
            ToWindow::Configure { question, parameter_sets } => {
                out.push(CONFIGURE);
                out.extend_from_slice(&question.to_be_bytes());
                out.push(parameter_sets.len().min(MAX_PARAMETER_SETS) as u8);
                for set in parameter_sets.iter().take(MAX_PARAMETER_SETS) {
                    out.extend_from_slice(&(set.len() as u32).to_be_bytes());
                    out.extend_from_slice(set);
                }
            }
            ToWindow::Show { question, label, capture_us, data } => {
                out.reserve(data.len() + 32);
                out.push(SHOW);
                out.extend_from_slice(&question.to_be_bytes());
                out.push(label.is_some() as u8);
                if let Some((key, number)) = label {
                    out.extend_from_slice(&key.prefix());
                    out.extend_from_slice(&number.to_be_bytes());
                }
                out.extend_from_slice(&capture_us.to_be_bytes());
                out.extend_from_slice(data);
            }
            ToWindow::Clear => out.push(CLEAR),
        }
    }

    fn take(kind: u8, rest: &[u8]) -> Result<ToWindow, DecodeError> {
        let mut r = Reader(rest);
        let message = match kind {
            WHO => ToWindow::Who { title: r.name()?, app: r.name()?, host: r.name()? },
            TITLE => ToWindow::Title(r.name()?),
            AWAIT => ToWindow::Await(take_key(&mut r)?),
            COVER => {
                let byte = r.u8()?;
                let known = COVERS.iter().find(|(other, _)| *other == byte);
                ToWindow::Cover(known.ok_or(DecodeError::BadValue("cover"))?.1)
            }
            CONFIGURE => {
                let (question, count) = (r.u32()?, r.u8()? as usize);
                if count > MAX_PARAMETER_SETS {
                    return Err(DecodeError::BadValue("number of parameter sets"));
                }
                let set = |_| {
                    let length = r.u32()? as usize;
                    Ok(r.bytes(length)?.to_vec())
                };
                let parameter_sets = (0..count).map(set).collect::<Result<_, DecodeError>>()?;
                ToWindow::Configure { question, parameter_sets }
            }
            SHOW => {
                let question = r.u32()?;
                let label = if r.flag()? { Some((take_key(&mut r)?, r.u32()?)) } else { None };
                let capture_us = u64::from_be_bytes(r.array()?);
                let data = std::mem::take(&mut r.0).to_vec();
                ToWindow::Show { question, label, capture_us, data }
            }
            CLEAR => ToWindow::Clear,
            ICON => return Ok(ToWindow::Icon(AppIcon::new(rest.to_vec())?)),
            STATE => return take_state(rest),
            ABOUT_MENUS => return take_menus(rest),
            other => return Err(DecodeError::UnknownType(other)),
        };
        r.end(message)
    }
}

fn take_key(r: &mut Reader<'_>) -> Result<ViewKey, DecodeError> {
    Ok(ViewKey { view: r.u16()?, generation: r.u32()? })
}

fn take_state(message: &[u8]) -> Result<ToWindow, DecodeError> {
    if let Message::View { key, message } = Message::decode(message)? {
        if let Message::WindowState(state) = *message {
            return Ok(ToWindow::State(key, state));
        }
    }
    Err(DecodeError::BadValue("a message that is not for the window"))
}

fn take_menus(message: &[u8]) -> Result<ToWindow, DecodeError> {
    if let Message::View { key, message } = Message::decode(message)? {
        match *message {
            Message::Menus { request, menus } => return Ok(ToWindow::Menus(key, request, menus)),
            Message::MenuPressed { request, outcome } => return Ok(ToWindow::MenuPressed(key, request, outcome)),
            _ => {}
        }
    }
    Err(DecodeError::BadValue("a message that is not about menus"))
}
