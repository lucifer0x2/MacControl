//! Byte layout of input events.

use super::reader::Reader;
use super::DecodeError;
use crate::message::InputEvent;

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

pub(super) fn decode_input(r: &mut Reader<'_>) -> Result<InputEvent, DecodeError> {
    let finite = |v: f32, what| if v.is_finite() { Ok(v) } else { Err(DecodeError::BadValue(what)) };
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
