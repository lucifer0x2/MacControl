//! `Debug` for messages. It ends up in logs, so it tells what a message is and
//! its numbers, but not the keys pressed, the clipboard's text or any bytes.
//! Names and icons hide themselves, see `Name` and `AppIcon`.

use super::{InputEvent, Message};
use std::fmt;

macro_rules! show {
    ($f:ident, $name:literal $(, $field:ident)*) => {
        $f.debug_struct($name)$(.field(stringify!($field), $field))*.finish()
    };
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Message::Hello { version, width, height, locked } => show!(f, "Hello", version, width, height, locked),
            Message::VideoConfig { width, height, fps, .. } => show!(f, "VideoConfig", width, height, fps),
            Message::VideoFrame { number, capture_us, keyframe, data } => {
                let bytes = &data.len();
                show!(f, "VideoFrame", number, capture_us, keyframe, bytes)
            }
            Message::State { locked, bitrate_bps } => show!(f, "State", locked, bitrate_bps),
            Message::Paused { first_frame, clipboard_sent, locked, lock_failed } => {
                show!(f, "Paused", first_frame, clipboard_sent, locked, lock_failed)
            }
            Message::Resumed { locked } => show!(f, "Resumed", locked),
            Message::Input(InputEvent::Key { down, .. }) => show!(f, "Input(Key)", down),
            Message::Input(event) => f.debug_tuple("Input").field(event).finish(),
            Message::MaxResolution { cap, view_width, view_height } => {
                show!(f, "MaxResolution", cap, view_width, view_height)
            }
            Message::Feedback(feedback) => feedback.fmt(f),
            Message::RequestKeyframe => f.write_str("RequestKeyframe"),
            Message::Resend { frame, fragments } => show!(f, "Resend", frame, fragments),
            Message::Recover { from } => show!(f, "Recover", from),
            Message::Confirm { frame } => show!(f, "Confirm", frame),
            Message::RequestClipboard => f.write_str("RequestClipboard"),
            Message::WatchClipboard { on } => show!(f, "WatchClipboard", on),
            Message::ClipboardComing => f.write_str("ClipboardComing"),
            Message::Pause { lock_screen } => show!(f, "Pause", lock_screen),
            Message::Resume => f.write_str("Resume"),
            Message::NoClipboard(why) => f.debug_tuple("NoClipboard").field(why).finish(),
            Message::Clipboard { text } => {
                let bytes = &text.len();
                show!(f, "Clipboard", bytes)
            }
            Message::StartView(start) => start.fmt(f),
            Message::StopView(key) => f.debug_tuple("StopView").field(key).finish(),
            Message::FocusView(key) => f.debug_tuple("FocusView").field(key).finish(),
            Message::ListWindows { request } => show!(f, "ListWindows", request),
            Message::ViewStarted { key, pixels } => show!(f, "ViewStarted", key, pixels),
            Message::ViewStopped { key, reason } => show!(f, "ViewStopped", key, reason),
            Message::Windows { request, locked, windows } => show!(f, "Windows", request, locked, windows),
            Message::View { key, message } => show!(f, "View", key, message),
            Message::WindowInput(input) => input.fmt(f),
            Message::ResizeWindow { request, points } => show!(f, "ResizeWindow", request, points),
            Message::WindowState(state) => state.fmt(f),
            Message::AppIcon(icon) => icon.fmt(f),
            Message::WindowTitle(title) => f.debug_tuple("WindowTitle").field(title).finish(),
            Message::ListMenus { request } => show!(f, "ListMenus", request),
            Message::PressMenu { request, path, title } => show!(f, "PressMenu", request, path, title),
            Message::Menus { request, menus } => {
                let items = &crate::menu::MenuItem::count(menus);
                show!(f, "Menus", request, items)
            }
            Message::MenuPressed { request, outcome } => show!(f, "MenuPressed", request, outcome),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::icon::{tests::png, AppIcon};
    use crate::window::{Name, Size, WindowEvent, WindowHandle, WindowInfo, WindowInput};
    use crate::{InputEvent, Message, ViewKey};

    #[test]
    fn nothing_the_user_typed_copied_or_has_open_is_printed() {
        let key = ViewKey { view: 1, generation: 2 };
        let info = WindowInfo {
            handle: WindowHandle(5),
            app: Name::new("Secretapp"),
            title: Name::new("Secret title"),
            points: Size::new(800, 600).unwrap(),
        };
        let icon = AppIcon::new(png(16, 16, 900)).unwrap();
        let messages = [
            Message::Windows { request: 1, locked: false, windows: vec![info] },
            Message::AppIcon(icon).in_view(key),
            Message::Clipboard { text: "Secret text".into() },
            Message::Input(InputEvent::Key { code: 7777, down: true, flags: 7777 }),
            Message::WindowInput(WindowInput {
                geometry: 3,
                event: WindowEvent::Key { code: 7777, down: true, flags: 7777 },
            })
            .in_view(key),
            Message::VideoFrame { number: 1, capture_us: 2, keyframe: false, data: vec![211, 212, 213] }.in_view(key),
        ];
        for message in messages {
            for shown in [format!("{message:?}"), format!("{message:#?}")] {
                for hidden in ["ecret", "7777", "IHDR", "73, 73", "211"] {
                    assert!(!shown.contains(hidden), "{shown}");
                }
            }
        }
    }

    #[test]
    fn what_is_left_still_says_which_message_it_was() {
        let key = ViewKey { view: 1, generation: 2 };
        let shown = format!("{:?}", Message::Recover { from: 41 }.in_view(key));
        assert_eq!(shown, "View { key: 1/2, message: Recover { from: 41 } }");
        assert_eq!(format!("{:?}", Message::Clipboard { text: "chào".into() }), "Clipboard { bytes: 5 }");
        assert_eq!(format!("{:?}", Message::Resume), "Resume");
    }
}
