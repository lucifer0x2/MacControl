//! Reads every message. Nothing is guessed or repaired: what is not exactly a
//! message is an error.

use super::*;
use crate::icon::AppIcon;
use crate::message::{Feedback, MaxRes, NoClipboard, MAX_CLIPBOARD_LEN};
use input::decode_input;

impl Message {
    /// Type and body, whatever the message may mean where it stands.
    pub(super) fn take(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
        let kind = r.u8().map_err(|_| DecodeError::Empty)?;
        Ok(match kind {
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
            T_INPUT => Message::Input(decode_input(r)?),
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
            T_START_VIEW => Message::StartView(view::take_start(r)?),
            T_STOP_VIEW => Message::StopView(view::take_key(r)?),
            T_FOCUS_VIEW => Message::FocusView(view::take_focus(r)?),
            T_LIST_WINDOWS => Message::ListWindows { request: r.u32()? },
            T_VIEW_STARTED => Message::ViewStarted { key: view::take_key(r)?, pixels: window::take_size(r)? },
            T_VIEW_STOPPED => Message::ViewStopped { key: view::take_key(r)?, reason: view::take_reason(r)? },
            T_WINDOWS => window::take_windows(r)?,
            T_VIEW => view::take_envelope(r)?,
            T_WINDOW_INPUT => Message::WindowInput(input::take_window_input(r)?),
            T_RESIZE_WINDOW => Message::ResizeWindow { request: r.u32()?, points: window::take_size(r)? },
            T_WINDOW_STATE => Message::WindowState(window::take_state(r)?),
            T_APP_ICON => Message::AppIcon(AppIcon::copy_from(r.rest())?),
            T_WINDOW_TITLE => Message::WindowTitle(window::take_name(r)?),
            T_LIST_MENUS => Message::ListMenus { request: r.u32()? },
            T_MENUS => menu::take_menus(r)?,
            T_PRESS_MENU => menu::take_press(r)?,
            T_MENU_PRESSED => menu::take_pressed(r)?,
            other => return Err(DecodeError::UnknownType(other)),
        })
    }
}
