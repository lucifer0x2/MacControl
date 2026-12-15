//! Which messages are about one view, and putting them into its envelope.

use super::Message;
use crate::view::ViewKey;

impl Message {
    /// This message, said about one view of a session that has views. A video
    /// frame's bytes are moved, not copied.
    ///
    /// Only what `fits_view` lets through: the other side takes anything else
    /// for a broken connection.
    pub fn in_view(self, key: ViewKey) -> Message {
        debug_assert!(self.fits_view(key), "{self:?} does not belong into view {key}");
        Message::View { key, message: Box::new(self) }
    }

    /// Whether this message can be said about that view: it is one of those
    /// about a single picture, and of the kind the view is of.
    pub fn fits_view(&self, key: ViewKey) -> bool {
        match self {
            Message::VideoConfig { .. }
            | Message::VideoFrame { .. }
            | Message::MaxResolution { .. }
            | Message::Feedback(_)
            | Message::RequestKeyframe
            | Message::Resend { .. }
            | Message::Recover { .. }
            | Message::Confirm { .. } => true,
            Message::Input(_) => key.is_desktop(),
            _ => self.is_about_a_window() && !key.is_desktop(),
        }
    }

    /// Means nothing outside the view of a window.
    pub(crate) fn is_about_a_window(&self) -> bool {
        matches!(
            self,
            Message::WindowInput(_)
                | Message::ResizeWindow { .. }
                | Message::WindowState(_)
                | Message::AppIcon(_)
                | Message::WindowTitle(_)
                | Message::ListMenus { .. }
                | Message::PressMenu { .. }
                | Message::Menus { .. }
                | Message::MenuPressed { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Size, WindowEvent, WindowInput};
    use crate::InputEvent;

    const DESKTOP: ViewKey = ViewKey { view: 0, generation: 3 };
    const WINDOW: ViewKey = ViewKey { view: 1, generation: 3 };

    #[test]
    fn a_message_fits_only_the_kind_of_view_it_is_about() {
        let scroll = InputEvent::Scroll { dx: 0.0, dy: 1.0, precise: true };
        let key = WindowEvent::Key { code: 1, down: true, flags: 0 };
        let points = Size::new(800, 600).unwrap();
        let cases = [
            (Message::Confirm { frame: 1 }, true, true),
            (Message::Input(scroll), true, false),
            (Message::WindowInput(WindowInput { geometry: 1, event: key }), false, true),
            (Message::ResizeWindow { request: 1, points }, false, true),
            (Message::Pause { lock_screen: false }, false, false),
            (Message::StopView(WINDOW), false, false),
            (Message::RequestKeyframe.in_view(WINDOW), false, false),
        ];
        for (message, desktop, window) in cases {
            assert_eq!((message.fits_view(DESKTOP), message.fits_view(WINDOW)), (desktop, window), "{message:?}");
        }
    }
}
