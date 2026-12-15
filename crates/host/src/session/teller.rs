//! Tells the viewer how a window stands, from the one copy of that there is:
//! the session's loop changes it, and so does the first frame of a new size.

use super::newest::Newest;
use super::outgoing::{Outgoing, Queue};
use macremote_proto::{Message, Name, Size, ViewKey, WindowState};
use std::sync::{Arc, Mutex};

pub struct Teller {
    key: ViewKey,
    queue: Arc<Queue>,
    /// What waits to be sent. A viewer that asks for sizes faster than it takes
    /// the answers gets the last one.
    saying: Arc<Newest>,
    /// The same for the title, which changes apart from the rest.
    titling: Arc<Newest>,
    told: Mutex<Told>,
}

#[derive(Default)]
struct Told {
    /// `None` until the window is open.
    state: Option<WindowState>,
    /// The newest geometry that the window has and that no frame has shown yet.
    coming: Option<u32>,
    /// A request that is answered together with that one.
    answers: Option<u32>,
}

impl Teller {
    pub fn new(key: ViewKey, queue: Arc<Queue>) -> Teller {
        Teller { key, queue, saying: Arc::default(), titling: Arc::default(), told: Mutex::default() }
    }

    /// An answer about the window, in turn with everything else on the stream.
    pub fn say(&self, message: Message) {
        self.queue.push(Outgoing::Message(message.in_view(self.key).encode()));
    }

    /// What the window is called now. Only the newest title waits to be sent.
    pub fn title(&self, title: Name) {
        self.titling.say(&self.queue, &Message::WindowTitle(title).in_view(self.key));
    }

    /// The window is open and stands like this.
    pub fn open(&self, state: WindowState) {
        let mut told = self.told.lock().unwrap();
        told.state = Some(state);
        self.send(state);
    }

    /// The window has another size, which `size` tells once a frame shows it.
    /// Until then what is said still goes with the picture on screen.
    pub fn size_is_coming(&self, geometry: u32) {
        self.told.lock().unwrap().coming = Some(geometry);
    }

    /// The request has been carried out. The answer says what came of it, so it
    /// waits for a size that is coming.
    pub fn answer(&self, request: u32) {
        let mut told = self.told.lock().unwrap();
        if told.coming.is_some() {
            told.answers = Some(request);
            return;
        }
        drop(told);
        self.change(|state| state.resize = Some(request));
    }

    /// The window has another size from the frame `first_frame` on.
    pub fn size(&self, geometry: u32, points: Size, pixels: Size, first_frame: u32) {
        let mut told = self.told.lock().unwrap();
        // The frame may be of a size that another one has followed already.
        let newest = told.coming.is_none_or(|coming| coming == geometry);
        let answers = if newest { told.answers.take() } else { None };
        told.coming = told.coming.filter(|_| !newest);
        let Some(state) = told.state.as_mut() else { return };
        let resize = answers.or(state.resize);
        *state = WindowState { geometry, points, pixels, first_frame, resize, ..*state };
        self.send(*state);
    }

    /// Says it again if this changes anything. Nothing before `open`.
    pub fn change(&self, how: impl FnOnce(&mut WindowState)) {
        let mut told = self.told.lock().unwrap();
        let Some(state) = told.state.as_mut() else { return };
        let before = *state;
        how(state);
        if *state != before {
            self.send(*state);
        }
    }

    /// Called with the state locked, so that the newest one is sent last.
    fn send(&self, state: WindowState) {
        self.saying.say(&self.queue, &Message::WindowState(state).in_view(self.key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use macremote_proto::{Control, ViewOnly};

    #[test]
    fn only_what_changes_is_said_and_nothing_before_the_window_is_open() {
        let queue = Arc::new(Queue::default());
        let teller = Teller::new(ViewKey { view: 1, generation: 2 }, queue.clone());
        let size = Size::new(800, 600).unwrap();
        let control = Control::ViewOnly(ViewOnly::NotIdentified);
        let state = WindowState { geometry: 0, points: size, pixels: size, first_frame: 0, control, resize: None };
        // What is said next, if anything is.
        let said = || {
            queue.push(Outgoing::Message(Vec::new()));
            let Some(Outgoing::Newest(newest)) = queue.pop() else { return None };
            assert!(matches!(queue.pop(), Some(Outgoing::Message(_))), "one at a time");
            let Ok(Message::View { key, message }) = Message::decode(&newest.take().unwrap()[4..]) else { panic!() };
            assert_eq!(key, ViewKey { view: 1, generation: 2 });
            let Message::WindowState(state) = *message else { panic!("{message:?}") };
            Some((state.geometry, state.control, state.resize))
        };
        let allowed = Control::Allowed;
        teller.change(|state| state.control = allowed);
        assert_eq!(said(), None);
        teller.open(state);
        assert_eq!(said(), Some((0, control, None)));
        teller.change(|_| ());
        assert_eq!(said(), None);
        teller.change(|state| state.control = allowed);
        assert_eq!(said(), Some((0, allowed, None)));
        // Nothing is coming: the window has kept its size.
        teller.answer(4);
        assert_eq!(said(), Some((0, allowed, Some(4))));
        teller.size_is_coming(1);
        teller.answer(5);
        assert_eq!(said(), None, "the size is still to come");
        teller.change(|state| state.control = control);
        assert_eq!(said(), Some((0, control, Some(4))), "of the picture on screen");
        teller.size(1, size, size, 20);
        assert_eq!(said(), Some((1, control, Some(5))));
        teller.size_is_coming(2);
        teller.size(2, size, size, 30);
        teller.change(|state| state.control = allowed);
        assert_eq!(said(), Some((2, allowed, Some(5))), "both in one");
        teller.answer(6);
        assert_eq!(said(), Some((2, allowed, Some(6))), "its frame is out");
        // A frame of one size comes out when the next one has been taken.
        teller.size_is_coming(3);
        teller.size_is_coming(4);
        teller.answer(7);
        teller.size(3, size, size, 40);
        assert_eq!(said(), Some((3, allowed, Some(6))));
        teller.size(4, size, size, 50);
        assert_eq!(said(), Some((4, allowed, Some(7))));
    }
}
