//! Says of every event that reaches the app which window it is for:
//!
//!     arrived WINDOW KIND NUMBER TIME
//!
//! `NUMBER` is what the one who posted it wrote on it, 0 for any other event.
//! `TIME` is in nanoseconds on the clock that all processes share.

use block2::RcBlock;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
use objc2_core_graphics::{CGEvent, CGEventField};
use std::ptr::NonNull;

pub fn print_them() {
    NSEvent::setMouseCoalescingEnabled(false);
    let block = RcBlock::new(|event: NonNull<NSEvent>| {
        // SAFETY: the event is valid while the block runs.
        say(unsafe { event.as_ref() });
        event.as_ptr()
    });
    let mask = NSEventMask::KeyDown
        | NSEventMask::KeyUp
        | NSEventMask::FlagsChanged
        | NSEventMask::LeftMouseDown
        | NSEventMask::LeftMouseUp
        | NSEventMask::LeftMouseDragged
        | NSEventMask::MouseMoved
        | NSEventMask::ScrollWheel;
    // SAFETY: the block returns the event it was given.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    std::mem::forget(monitor); // for as long as the app runs
}

fn say(event: &NSEvent) {
    let kind = match event.r#type() {
        NSEventType::KeyDown => "key-down",
        NSEventType::KeyUp => "key-up",
        NSEventType::FlagsChanged => "modifier",
        NSEventType::LeftMouseDown => "press",
        NSEventType::LeftMouseUp => "release",
        NSEventType::LeftMouseDragged => "drag",
        NSEventType::MouseMoved => "move",
        NSEventType::ScrollWheel => "scroll",
        _ => "other",
    };
    let number = CGEvent::integer_value_field(event.CGEvent().as_deref(), CGEventField::EventSourceUserData);
    println!("arrived {} {kind} {number} {}", event.windowNumber(), now());
}

fn now() -> u64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` outlives the call.
    unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut time) };
    time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
}
