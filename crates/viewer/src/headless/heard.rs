//! What the link has said about the one window the headless viewer opened.

use crate::net::{WindowEnd, WindowNews};
use macremote_proto::ViewKey;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    starts: u32,
    key: Option<ViewKey>,
    geometry: Option<u32>,
    titles: u32,
    ended: Option<WindowEnd>,
}

impl Heard {
    /// For `OpenWindow::news`: returns at once.
    pub fn note(&self, news: WindowNews) {
        let mut inner = self.0.lock().unwrap();
        match news {
            WindowNews::Starting(key) => {
                inner.starts += 1;
                inner.key = Some(key);
                inner.geometry = None;
            }
            WindowNews::State(key, state) if inner.key == Some(key) => inner.geometry = Some(state.geometry),
            WindowNews::Title(_) => inner.titles += 1,
            WindowNews::Ended(why) => inner.ended = Some(why),
            _ => {}
        }
    }

    /// How often the window was asked for: once, unless it was suspended.
    pub fn starts(&self) -> u32 {
        self.0.lock().unwrap().starts
    }

    /// The view and the geometry that input has to name, once both are known.
    pub fn target(&self) -> Option<(ViewKey, u32)> {
        let inner = self.0.lock().unwrap();
        inner.key.zip(inner.geometry)
    }

    pub fn titles(&self) -> u32 {
        self.0.lock().unwrap().titles
    }

    pub fn ended(&self) -> Option<WindowEnd> {
        self.0.lock().unwrap().ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{Control, Name, Size, WindowState};

    #[test]
    fn input_goes_to_the_newest_start_once_its_state_is_known() {
        let heard = Heard::default();
        let (first, second) = (ViewKey { view: 1, generation: 1 }, ViewKey { view: 1, generation: 2 });
        let size = Size::new(400, 300).unwrap();
        let state = |geometry| WindowState {
            geometry,
            points: size,
            pixels: size,
            first_frame: 0,
            control: Control::Allowed,
            resize: None,
        };
        heard.note(WindowNews::Starting(first));
        assert_eq!(heard.target(), None);
        heard.note(WindowNews::State(first, state(3)));
        assert_eq!(heard.target(), Some((first, 3)));
        heard.note(WindowNews::Starting(second));
        heard.note(WindowNews::State(first, state(4)));
        assert_eq!((heard.target(), heard.starts()), (None, 2), "a late state of the first start");
        heard.note(WindowNews::Title(Name::new("x")));
        heard.note(WindowNews::Ended(WindowEnd::Closed));
        assert_eq!((heard.titles(), heard.ended()), (1, Some(WindowEnd::Closed)));
    }
}
