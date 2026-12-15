//! Byte layout of what starts, stops and addresses views.

use super::reader::Reader;
use super::{DecodeError, T_FOCUS_VIEW, T_START_VIEW, T_VIEW, T_VIEW_STOPPED};
use crate::message::{MaxRes, Message};
use crate::view::{Source, StartView, StopReason, ViewKey};
use crate::window::WindowHandle;

const SOURCE_DESKTOP: u8 = 0;
const SOURCE_WINDOW: u8 = 1;

pub(super) fn take_key(r: &mut Reader<'_>) -> Result<ViewKey, DecodeError> {
    Ok(ViewKey { view: r.u16()?, generation: r.u32()? })
}

pub(super) fn put_start(start: &StartView, out: &mut Vec<u8>) {
    out.push(T_START_VIEW);
    out.extend(start.key.prefix());
    match start.source {
        Source::Desktop => out.push(SOURCE_DESKTOP),
        Source::Window(WindowHandle(handle)) => {
            out.push(SOURCE_WINDOW);
            out.extend(handle.to_be_bytes());
        }
    }
    out.push(start.cap.to_wire());
    out.extend(start.view_width.to_be_bytes());
    out.extend(start.view_height.to_be_bytes());
}

pub(super) fn take_start(r: &mut Reader<'_>) -> Result<StartView, DecodeError> {
    let key = take_key(r)?;
    let source = match r.u8()? {
        SOURCE_DESKTOP if key.is_desktop() => Source::Desktop,
        SOURCE_WINDOW if !key.is_desktop() => Source::Window(WindowHandle(r.u64()?)),
        _ => return Err(DecodeError::BadValue("view source")),
    };
    let cap = MaxRes::from_wire(r.u8()?).ok_or(DecodeError::BadValue("max resolution"))?;
    Ok(StartView { key, source, cap, view_width: r.u16()?, view_height: r.u16()? })
}

pub(super) fn put_focus(key: Option<ViewKey>, out: &mut Vec<u8>) {
    out.extend([T_FOCUS_VIEW, key.is_some() as u8]);
    out.extend(key.iter().flat_map(|key| key.prefix()));
}

pub(super) fn take_focus(r: &mut Reader<'_>) -> Result<Option<ViewKey>, DecodeError> {
    r.flag("focus")?.then(|| take_key(r)).transpose()
}

pub(super) fn put_stopped(key: ViewKey, reason: StopReason, out: &mut Vec<u8>) {
    out.push(T_VIEW_STOPPED);
    out.extend(key.prefix());
    out.push(match reason {
        StopReason::Asked => 0,
        StopReason::SourceClosed => 1,
        StopReason::Locked => 2,
        StopReason::NotAvailable => 3,
        StopReason::NoPermission => 4,
        StopReason::CaptureFailed => 5,
        StopReason::EncoderFailed => 6,
    });
}

pub(super) fn take_reason(r: &mut Reader<'_>) -> Result<StopReason, DecodeError> {
    Ok(match r.u8()? {
        0 => StopReason::Asked,
        1 => StopReason::SourceClosed,
        2 => StopReason::Locked,
        3 => StopReason::NotAvailable,
        4 => StopReason::NoPermission,
        5 => StopReason::CaptureFailed,
        6 => StopReason::EncoderFailed,
        _ => return Err(DecodeError::BadValue("stop reason")),
    })
}

/// The view, then the message about it up to the end.
pub(super) fn take_envelope(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
    let key = take_key(r)?;
    // Looked at first, so that envelopes in envelopes cost nothing.
    if r.buf.first() == Some(&T_VIEW) {
        return Err(DecodeError::BadValue("a view inside a view"));
    }
    let message = Message::take(r)?;
    if !message.fits_view(key) {
        return Err(DecodeError::BadValue("a message that does not fit its view"));
    }
    Ok(Message::View { key, message: Box::new(message) })
}
