//! The view's keys: which go to the host, and what is kept back.

use super::super::keys::{modifier_is_down, stays_here, COMMAND};
use super::RemoteView;
use objc2::{msg_send, DefinedClass};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSResponder};
use objc2_foundation::NSProcessInfo;
use std::time::Duration;

impl RemoteView {
    /// A key such as Shift goes down or up.
    pub(super) fn modifier(&self, event: &NSEvent) {
        let code = event.keyCode();
        // The bits that tell left from right are not for the host.
        if let Some(down) = modifier_is_down(code, event.modifierFlags().0 as u32) {
            // It gives no text, so it is neither a reason to keep others back
            // nor kept back with them.
            self.ivars().pause.borrow_mut().any_key(moment(event));
            let control = self.ivars().situation.get().control();
            let taken = control.is_some_and(|control| control.takes_key(code, flags(event)));
            let events = self.ivars().hands.borrow_mut().modifier(code, down, flags(event), taken);
            self.send(events);
        }
    }

    /// Whether it is one of the shortcuts that the host never gets, whichever
    /// way it comes here. Nothing happens if the menu has none for it either.
    pub(super) fn stays_here(&self, event: &NSEvent) -> bool {
        let character = event.charactersByApplyingModifiers(NSEventModifierFlags::Command);
        stays_here(character.and_then(|text| text.to_string().chars().next()), flags(event))
    }

    pub(super) fn key(&self, event: &NSEvent, down: bool) {
        // The release of one is dropped like that of any key the host has not
        // seen go down.
        if down && self.stays_here(event) {
            return;
        }
        let (code, flags) = (event.keyCode(), flags(event));
        let taken = down && self.takes_key(event);
        let event = self.ivars().hands.borrow_mut().key(code, down, flags, taken);
        self.send(event);
    }

    /// Returns whether it is the host's, also when the host does not take it now.
    pub(super) fn shortcut(&self, event: &NSEvent) -> bool {
        let (code, flags) = (event.keyCode(), flags(event));
        if flags & COMMAND == 0 || !self.has_the_keys() || self.stays_here(event) {
            return false;
        }
        if self.takes_key(event) {
            let events = self.ivars().hands.borrow().shortcut(code, flags);
            self.send(events);
        }
        true
    }

    /// Asked for every press of a key that gives text or is a shortcut, once.
    pub(super) fn takes_key(&self, event: &NSEvent) -> bool {
        let situation = self.ivars().situation.get();
        let (view, key) = (situation.state.map(|(view, _)| view), (event.keyCode(), flags(event)));
        let taken = self.ivars().pause.borrow_mut().press(moment(event), view, situation.control(), key);
        if !taken {
            self.look_again();
        }
        taken
    }

    /// For how long keys will still be kept back because some were.
    pub fn pausing(&self) -> Option<Duration> {
        self.ivars().pause.borrow().left(now())
    }

    /// The user begins something new, which may be typed.
    pub fn begin_anew(&self) {
        self.ivars().pause.borrow_mut().ends();
        self.look_again();
    }

    pub(super) fn look_again(&self) {
        if let Some(delegate) = self.window().and_then(|window| window.delegate()) {
            // SAFETY: the delegate has this method, which takes nothing.
            let _: () = unsafe { msg_send![&*delegate, lookAgain] };
        }
    }

    pub(super) fn has_the_keys(&self) -> bool {
        let view: &NSResponder = self;
        self.window().is_some_and(|window| {
            window.isKeyWindow() && window.firstResponder().is_some_and(|first| std::ptr::eq(&*first, view))
        })
    }
}

/// When it happened, which is before it is dealt with.
pub(super) fn moment(event: &NSEvent) -> Duration {
    // One that was made up by a program may not say.
    Some(event.timestamp()).filter(|at| *at > 0.0).map_or_else(now, Duration::from_secs_f64)
}

/// On the clock that events have.
fn now() -> Duration {
    Duration::from_secs_f64(NSProcessInfo::processInfo().systemUptime())
}

fn flags(event: &NSEvent) -> u32 {
    (event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask).0 as u32
}
