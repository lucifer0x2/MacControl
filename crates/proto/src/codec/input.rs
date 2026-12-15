//! Byte layout of input events.

use super::reader::Reader;
use super::{DecodeError, T_WINDOW_INPUT};
use crate::message::{buttons, InputEvent};
use crate::window::{ScrollPhase, WindowEvent, WindowInput};

const I_KEY: u8 = 0;
const I_POINTER: u8 = 1;
const I_SCROLL: u8 = 2;

pub(super) fn encode_input(event: &InputEvent, out: &mut Vec<u8>) {
    match *event {
        InputEvent::Key { code, down, flags } => {
            out.push(I_KEY);
            out.extend(code.to_be_bytes());
            out.push(down as u8);
            out.extend(flags.to_be_bytes());
        }
        InputEvent::Pointer { x, y, buttons, clicks } => {
            out.push(I_POINTER);
            out.extend(x.to_be_bytes());
            out.extend(y.to_be_bytes());
            out.push(buttons);
            out.push(clicks);
        }
        InputEvent::Scroll { dx, dy, precise } => {
            out.push(I_SCROLL);
            out.extend(dx.to_be_bytes());
            out.extend(dy.to_be_bytes());
            out.push(precise as u8);
        }
    }
}

fn finite(v: f32, what: &'static str) -> Result<f32, DecodeError> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(DecodeError::BadValue(what))
    }
}

pub(super) fn decode_input(r: &mut Reader<'_>) -> Result<InputEvent, DecodeError> {
    Ok(match r.u8()? {
        I_KEY => InputEvent::Key { code: r.u16()?, down: r.flag("key down")?, flags: r.u32()? },
        I_POINTER => InputEvent::Pointer {
            x: finite(r.f32()?, "pointer x")?,
            y: finite(r.f32()?, "pointer y")?,
            buttons: r.u8()?,
            clicks: r.u8()?,
        },
        I_SCROLL => InputEvent::Scroll {
            dx: finite(r.f32()?, "scroll dx")?,
            dy: finite(r.f32()?, "scroll dy")?,
            precise: r.flag("precise")?,
        },
        _ => return Err(DecodeError::BadValue("input kind")),
    })
}

pub(super) fn put_window_input(input: &WindowInput, out: &mut Vec<u8>) {
    out.push(T_WINDOW_INPUT);
    out.extend(input.geometry.to_be_bytes());
    match input.event {
        WindowEvent::Key { code, down, flags } => encode_input(&InputEvent::Key { code, down, flags }, out),
        WindowEvent::Pointer { x, y, buttons, clicks } => {
            encode_input(&InputEvent::Pointer { x, y, buttons, clicks }, out)
        }
        // The position and the phase, which an ordinary scroll does not have,
        // go last.
        WindowEvent::Scroll { x, y, dx, dy, precise, phase } => {
            encode_input(&InputEvent::Scroll { dx, dy, precise }, out);
            out.extend(x.to_be_bytes());
            out.extend(y.to_be_bytes());
            out.push(phase.to_byte());
        }
    }
}

pub(super) fn take_window_input(r: &mut Reader<'_>) -> Result<WindowInput, DecodeError> {
    let geometry = r.u32()?;
    let event = match decode_input(r)? {
        InputEvent::Key { code, down, flags } => WindowEvent::Key { code, down, flags },
        InputEvent::Pointer { buttons, .. } if buttons > buttons::LEFT | buttons::RIGHT | buttons::MIDDLE => {
            return Err(DecodeError::BadValue("pointer buttons"));
        }
        InputEvent::Pointer { x, y, buttons, clicks } => WindowEvent::Pointer { x, y, buttons, clicks },
        InputEvent::Scroll { dx, dy, precise } => {
            let (x, y) = (finite(r.f32()?, "scroll x")?, finite(r.f32()?, "scroll y")?);
            let phase = ScrollPhase::from_byte(r.u8()?).ok_or(DecodeError::BadValue("scroll phase"))?;
            WindowEvent::Scroll { x, y, dx, dy, precise, phase }
        }
    };
    Ok(WindowInput { geometry, event })
}
