//! What the viewer's user types and points at, on its way to the thread that
//! does it here: a thread of its own, as a paste may have to wait for its text.
//! All views share it, so what one of them holds is let go before the next one
//! begins.

mod doing;
mod life;
mod waiting;

use super::coming::Coming;
use super::hands::WindowHands;
use crate::input::Injector;
use doing::Doing;
use life::Life;
use macremote_proto::{InputEvent, Name, Size, ViewKey, WindowInput};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

/// Whoever carries the events for the desktop out.
pub trait Hands {
    fn act(&mut self, event: InputEvent);
    /// Lets go of every key and button that is still held.
    fn let_go(&mut self);
}

impl Hands for Injector {
    fn act(&mut self, event: InputEvent) {
        self.handle(event);
    }
    fn let_go(&mut self) {
        self.release_all();
    }
}

/// As `Stage` gives them.
impl Hands for Box<dyn Hands> {
    fn act(&mut self, event: InputEvent) {
        (**self).act(event);
    }
    fn let_go(&mut self) {
        (**self).let_go();
    }
}

/// The hands of one view. They are made on the input thread and stay there.
pub enum ViewHands {
    Desktop(Box<dyn Hands>),
    Window(Box<dyn WindowHands>),
}

type MakeHands = Box<dyn FnOnce() -> ViewHands + Send>;

#[derive(Clone, Copy)]
pub enum Event {
    Desktop(InputEvent),
    Window(WindowInput),
}

#[derive(Clone, Copy)]
struct Happened {
    /// The stretch it belongs to.
    stretch: u64,
    view: ViewKey,
    event: Event,
    /// When it got here.
    at: Instant,
}

enum Typed {
    Event(Happened),
    Resize(ViewKey, u32, Size),
    Menus(ViewKey, u32),
    PressMenu(ViewKey, u32, Vec<u16>, Name),
    /// With the stretch it was opened in.
    Open(u64, ViewKey, Arc<Life>, MakeHands),
    Close(ViewKey),
    /// With the stretch that begins with it. The sender goes when the view that
    /// had the focus has let go.
    Focus(u64, Option<ViewKey>, Sender<()>),
    /// The sender goes when that has been done, which tells who waits for it.
    LetGo(Sender<()>),
}

/// The one picture of a session without views, which always has the focus.
const SOLE: ViewKey = ViewKey { view: 0, generation: 0 };

#[derive(Default)]
struct Focus {
    view: Option<ViewKey>,
    /// Until the view that had it before has let go.
    letting_go: Option<Receiver<()>>,
}

/// The reader thread's and the session loop's end. With it goes the thread at
/// the other one.
pub struct Typing {
    typed: Sender<Typed>,
    /// Rises with every pause and every change of the focus: events from before
    /// that still wait are dropped.
    stretch: Arc<AtomicU64>,
    coming: Arc<Coming>,
    focus: Mutex<Focus>,
    lives: Mutex<BTreeMap<ViewKey, Arc<Life>>>,
}

impl Typing {
    /// For a session with one picture. `hands` runs on the new thread, which
    /// its result belongs to.
    pub fn start<H: Hands + 'static>(
        coming: Arc<Coming>,
        hands: impl FnOnce() -> H + Send + 'static,
    ) -> std::io::Result<(Typing, JoinHandle<()>)> {
        let (typing, thread) = Typing::without_views(coming)?;
        typing.open(SOLE, || ViewHands::Desktop(Box::new(hands())));
        typing.focus(Some(SOLE));
        Ok((typing, thread))
    }

    /// For a session whose views come and go, see `open`.
    pub fn without_views(coming: Arc<Coming>) -> std::io::Result<(Typing, JoinHandle<()>)> {
        let (typed, events) = mpsc::channel();
        let stretch = Arc::new(AtomicU64::new(0));
        let focus = Mutex::default();
        let typing = Typing { typed, stretch: stretch.clone(), coming: coming.clone(), focus, lives: Mutex::default() };
        let thread = std::thread::Builder::new()
            .name("input".into())
            .spawn(move || Doing::new(stretch, coming).go_on(events))?;
        Ok((typing, thread))
    }

    /// For the one picture.
    pub fn event(&self, event: InputEvent) {
        self.input(SOLE, Event::Desktop(event));
    }

    /// Returns whether the view has the focus. Without it nothing is done.
    pub fn input(&self, view: ViewKey, event: Event) -> bool {
        let focus = self.focus.lock().unwrap();
        let has_focus = focus.view == Some(view);
        if has_focus {
            let happened = Happened { stretch: self.stretch.load(SeqCst), view, event, at: Instant::now() };
            let _ = self.typed.send(Typed::Event(happened));
        }
        has_focus
    }

    /// The user wants a window of another size. Needs no focus.
    pub fn resize(&self, view: ViewKey, request: u32, points: Size) {
        let _ = self.typed.send(Typed::Resize(view, request, points));
    }

    /// The viewer wants the menus of the window's app. Needs no focus.
    pub fn list_menus(&self, view: ViewKey, request: u32) {
        let _ = self.typed.send(Typed::Menus(view, request));
    }

    /// The user chose an item in them. Only done while the view has the focus.
    pub fn press_menu(&self, view: ViewKey, request: u32, path: Vec<u16>, title: Name) {
        let _ = self.typed.send(Typed::PressMenu(view, request, path, title));
    }

    /// The view takes input from now on, once it has the focus. `hands` runs
    /// on the input thread.
    pub fn open(&self, view: ViewKey, hands: impl FnOnce() -> ViewHands + Send + 'static) {
        // Held, so that the focus does not change between the two: the hands
        // would not hear that they have it.
        let _focus = self.focus.lock().unwrap();
        let life = Life::new();
        self.lives.lock().unwrap().insert(view, life.clone());
        let _ = self.typed.send(Typed::Open(self.stretch.load(SeqCst), view, life, Box::new(hands)));
    }

    /// The view is over. Returns once nothing is done for it any more and it
    /// holds nothing, without waiting for what another view still has to do.
    pub fn close(&self, view: ViewKey) {
        // What still waits for it, as behind a paste into another view, is not
        // done, and what is under way stops.
        if let Some(life) = self.lives.lock().unwrap().remove(&view) {
            life.end();
        }
        let letting_go = {
            let mut focus = self.focus.lock().unwrap();
            if focus.view == Some(view) {
                self.change(&mut focus, None);
            }
            // Before anything that the reader thread may still have for it.
            let _ = self.typed.send(Typed::Close(view));
            focus.letting_go.take()
        };
        // Not with the focus locked, which would hold up the reader thread and
        // with it all other views.
        if let Some(let_go) = letting_go {
            // An error as well if that thread is gone, which lets go at its end.
            let _ = let_go.recv();
        }
    }

    /// Only this view's input counts from now on. What was typed into the one
    /// before and not done yet is dropped, a paste that waits included.
    pub fn focus(&self, view: Option<ViewKey>) {
        let mut focus = self.focus.lock().unwrap();
        if focus.view != view {
            self.change(&mut focus, view);
        }
    }

    fn change(&self, focus: &mut Focus, view: Option<ViewKey>) {
        let stretch = self.stretch.fetch_add(1, SeqCst) + 1;
        self.coming.nudge();
        let (let_go, done) = mpsc::channel();
        let _ = self.typed.send(Typed::Focus(stretch, view, let_go));
        *focus = Focus { view, letting_go: Some(done) };
    }

    /// Drops what was not done yet and lets go of what is held. Returns once that
    /// is so: an event that is just being carried out is then over too.
    pub fn pause(&self) {
        let (let_go, done) = mpsc::channel();
        {
            let _focus = self.focus.lock().unwrap();
            self.stretch.fetch_add(1, SeqCst);
            // After that, so that a paste this wakes finds itself out of date.
            self.coming.pause();
            let _ = self.typed.send(Typed::LetGo(let_go));
        }
        // An error as well if that thread is gone, which lets go at its end.
        let _ = done.recv();
    }

    pub fn resume(&self) {
        self.coming.resume();
    }
}

#[cfg(test)]
pub mod tests;
#[cfg(test)]
mod view_tests;
