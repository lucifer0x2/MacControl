//! Byte layout of the list of windows and of a window's state.

use super::reader::Reader;
use super::{DecodeError, T_WINDOWS, T_WINDOW_STATE};
use crate::message::Message;
use crate::window::{Control, Name, Size, ViewOnly, WindowHandle, WindowInfo, WindowState, MAX_NAME_LEN, MAX_WINDOWS};

pub(super) fn put_size(size: Size, out: &mut Vec<u8>) {
    out.extend((size.width() as u16).to_be_bytes());
    out.extend((size.height() as u16).to_be_bytes());
}

pub(super) fn take_size(r: &mut Reader<'_>) -> Result<Size, DecodeError> {
    let (width, height) = (r.u16()?, r.u16()?);
    Size::new(width.into(), height.into()).ok_or(DecodeError::BadValue("size"))
}

fn put_name(name: &Name, out: &mut Vec<u8>) {
    let bytes = name.as_str().as_bytes();
    out.extend((bytes.len() as u16).to_be_bytes());
    out.extend(bytes);
}

fn take_name(r: &mut Reader<'_>) -> Result<Name, DecodeError> {
    let len = r.u16()? as usize;
    if len > MAX_NAME_LEN {
        return Err(DecodeError::BadValue("name length"));
    }
    let text = std::str::from_utf8(r.take(len)?).map_err(|_| DecodeError::BadValue("name"))?;
    Ok(Name::new(text))
}

pub(super) fn put_windows(request: u32, locked: bool, windows: &[WindowInfo], out: &mut Vec<u8>) {
    let windows = &windows[..windows.len().min(MAX_WINDOWS)];
    out.push(T_WINDOWS);
    out.extend(request.to_be_bytes());
    out.extend([locked as u8, windows.len() as u8]);
    for window in windows {
        out.extend(window.handle.0.to_be_bytes());
        put_size(window.points, out);
        put_name(&window.app, out);
        put_name(&window.title, out);
    }
}

pub(super) fn take_windows(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
    let (request, locked, count) = (r.u32()?, r.flag("locked")?, r.u8()? as usize);
    if count > MAX_WINDOWS {
        return Err(DecodeError::BadValue("number of windows"));
    }
    let window = |_| {
        let (handle, points) = (WindowHandle(r.u64()?), take_size(r)?);
        Ok(WindowInfo { handle, points, app: take_name(r)?, title: take_name(r)? })
    };
    let windows = (0..count).map(window).collect::<Result<_, DecodeError>>()?;
    Ok(Message::Windows { request, locked, windows })
}

pub(super) fn put_state(state: &WindowState, out: &mut Vec<u8>) {
    out.push(T_WINDOW_STATE);
    out.extend(state.geometry.to_be_bytes());
    put_size(state.points, out);
    put_size(state.pixels, out);
    out.extend(state.first_frame.to_be_bytes());
    out.push(match state.control {
        Control::Allowed => 0,
        Control::ViewOnly(ViewOnly::NoPermission) => 1,
        Control::ViewOnly(ViewOnly::NotIdentified) => 2,
        Control::ViewOnly(ViewOnly::Dialog) => 3,
        Control::ViewOnly(ViewOnly::NotOnScreen) => 4,
        Control::ViewOnly(ViewOnly::Menu) => 5,
        Control::ViewOnly(ViewOnly::Behind) => 6,
        Control::ViewOnly(ViewOnly::Busy) => 7,
    });
    out.push(state.resize.is_some() as u8);
    out.extend(state.resize.iter().flat_map(|request| request.to_be_bytes()));
}

pub(super) fn take_state(r: &mut Reader<'_>) -> Result<WindowState, DecodeError> {
    Ok(WindowState {
        geometry: r.u32()?,
        points: take_size(r)?,
        pixels: take_size(r)?,
        first_frame: r.u32()?,
        control: match r.u8()? {
            0 => Control::Allowed,
            1 => Control::ViewOnly(ViewOnly::NoPermission),
            2 => Control::ViewOnly(ViewOnly::NotIdentified),
            3 => Control::ViewOnly(ViewOnly::Dialog),
            4 => Control::ViewOnly(ViewOnly::NotOnScreen),
            5 => Control::ViewOnly(ViewOnly::Menu),
            6 => Control::ViewOnly(ViewOnly::Behind),
            7 => Control::ViewOnly(ViewOnly::Busy),
            _ => return Err(DecodeError::BadValue("window control")),
        },
        resize: r.flag("answered resize")?.then(|| r.u32()).transpose()?,
    })
}
