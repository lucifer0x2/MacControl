//! What the user holds down in the window, and which of the events that this Mac
//! reports are for the host: a release only if the press was, and the pointer
//! only where the picture is.

use super::keys::COMMAND_KEY;
use macremote_proto::{Control, ScrollPhase, WindowEvent};

const RIGHT_COMMAND_KEY: u16 = 54;
const CAPS_LOCK_KEY: u16 = 57;

/// A place in the picture: 0..1 from its left and from its top, and beyond that
/// beside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spot {
    pub x: f64,
    pub y: f64,
}

impl Spot {
    pub fn inside(self) -> bool {
        (0.0..=1.0).contains(&self.x) && (0.0..=1.0).contains(&self.y)
    }

    fn clamped(self) -> (f32, f32) {
        (self.x.clamp(0.0, 1.0) as f32, self.y.clamp(0.0, 1.0) as f32)
    }
}

/// Only what the host has been told of.
#[derive(Default)]
pub(super) struct Hands {
    /// In the order they were pressed.
    keys: Vec<u16>,
    modifiers: Vec<u16>,
    buttons: u8,
    at: (f32, f32),
    /// Where a gesture of scrolling went last that has not ended.
    scrolling: Option<(f32, f32)>,
}

impl Hands {
    /// A key without Command, or one that repeats. `taken` is whether the window
    /// takes it now; a release always goes where the press went.
    pub fn key(&mut self, code: u16, down: bool, flags: u32, taken: bool) -> Option<WindowEvent> {
        let held = self.keys.iter().position(|key| *key == code);
        match (down, held) {
            (true, _) if !taken => return None,
            (true, None) => self.keys.push(code),
            (true, Some(_)) => {}
            (false, None) => return None,
            (false, Some(at)) => drop(self.keys.remove(at)),
        }
        Some(WindowEvent::Key { code, down, flags })
    }

    /// Both halves: AppKit does not report the release of a key while Command is
    /// down.
    pub fn shortcut(&self, code: u16, flags: u32) -> [WindowEvent; 2] {
        [true, false].map(|down| WindowEvent::Key { code, down, flags })
    }

    pub fn modifier(&mut self, code: u16, down: bool, flags: u32, taken: bool) -> Vec<WindowEvent> {
        let event = WindowEvent::Key { code, down, flags };
        // It is a state rather than something that is held.
        if code == CAPS_LOCK_KEY {
            return taken.then_some(event).into_iter().collect();
        }
        let held = self.modifiers.iter().position(|key| *key == code);
        match (down, held) {
            (true, None) if taken => self.modifiers.push(code),
            (false, Some(at)) => drop(self.modifiers.remove(at)),
            _ => return Vec::new(),
        }
        let mut events = Vec::new();
        if !down && matches!(code, COMMAND_KEY | RIGHT_COMMAND_KEY) {
            // Keys that were let go while Command was down were not reported.
            events = released(&mut self.keys, flags);
        }
        events.push(event);
        events
    }

    pub fn button(&mut self, at: Spot, bit: u8, down: bool, clicks: u8, taken: bool) -> Option<WindowEvent> {
        match (down, self.buttons & bit != 0) {
            (true, _) if taken && at.inside() => self.buttons |= bit,
            (false, true) => self.buttons &= !bit,
            _ => return None,
        }
        self.at = at.clamped();
        Some(self.pointer(clicks))
    }

    /// A drag that began in the picture may leave it.
    pub fn moved(&mut self, at: Spot, taken: bool) -> Option<WindowEvent> {
        (taken && (self.buttons != 0 || at.inside())).then(|| {
            self.at = at.clamped();
            self.pointer(0)
        })
    }

    /// The end of a gesture goes to the host if the gesture did, as a release
    /// does, and where the gesture went last.
    pub fn scroll(
        &mut self,
        at: Spot,
        (dx, dy): (f32, f32),
        precise: bool,
        phase: ScrollPhase,
        taken: bool,
    ) -> Option<WindowEvent> {
        if phase.ends() {
            let (x, y) = self.scrolling.take()?;
            return Some(WindowEvent::Scroll { x, y, dx: 0.0, dy: 0.0, precise, phase });
        }
        // Where a gesture begins it says so before anything moves.
        let any = (dx, dy) != (0.0, 0.0) || !phase.goes_on();
        if !(taken && any && (self.buttons != 0 || at.inside())) {
            return None;
        }
        let (x, y) = at.clamped();
        if phase != ScrollPhase::None {
            self.scrolling = Some((x, y));
        }
        Some(WindowEvent::Scroll { x, y, dx, dy, precise, phase })
    }

    /// Releases what the window no longer takes, all of it without `control`. The
    /// last key goes first, a modifier after what it modifies.
    pub fn let_go(&mut self, control: Option<Control>) -> Vec<WindowEvent> {
        let takes = |code: &u16| control.is_some_and(|control| control.takes_key(*code, 0));
        let (kept, mut gone) = std::mem::take(&mut self.keys).into_iter().partition(takes);
        self.keys = kept;
        let mut events = released(&mut gone, 0);
        if control != Some(Control::Allowed) {
            events.extend(released(&mut self.modifiers, 0));
        }
        if !control.is_some_and(Control::takes_pointer) {
            if self.buttons != 0 {
                self.buttons = 0;
                events.push(self.pointer(1));
            }
            if let Some((x, y)) = self.scrolling.take() {
                let phase = ScrollPhase::Cancelled;
                events.push(WindowEvent::Scroll { x, y, dx: 0.0, dy: 0.0, precise: true, phase });
            }
        }
        events
    }

    /// The host let go of everything itself: what it was held in has ended.
    pub fn forget(&mut self) {
        *self = Hands::default();
    }

    fn pointer(&self, clicks: u8) -> WindowEvent {
        WindowEvent::Pointer { x: self.at.0, y: self.at.1, buttons: self.buttons, clicks }
    }
}

fn released(keys: &mut Vec<u16>, flags: u32) -> Vec<WindowEvent> {
    keys.drain(..).rev().map(|code| WindowEvent::Key { code, down: false, flags }).collect()
}

#[cfg(test)]
mod tests;
