//! What the window server says about the windows on screen.
//!
//! Numbers, places and owners can be read by any process; titles only come with
//! the Screen Recording grant.

use super::geometry::{Point, Rect};
use objc2::rc::{autoreleasepool, Retained};
use objc2::{class, msg_send, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSScreen, NSWindowNumberListOptions};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFString, CFType, CGPoint, CGRect, ConcreteType,
};
use objc2_core_graphics::{
    kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerName, kCGWindowOwnerPID, CGDisplayBounds, CGError, CGGetActiveDisplayList,
    CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGWindowLevelForKey, CGWindowLevelKey,
    CGWindowListCopyWindowInfo, CGWindowListCreateDescriptionFromArray, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSNumber};
use std::ffi::c_void;

/// A window as it is on screen right now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub id: u32,
    pub pid: i32,
    /// 0 for an app's ordinary windows; panels, menus and the system are above.
    pub layer: i32,
    pub bounds: Rect,
    pub alpha: f64,
}

/// The displays in use: the main one, and the others.
#[derive(Debug, Clone, PartialEq)]
pub struct Displays {
    pub main: Rect,
    /// How far the camera housing reaches down into the main one, or 0.
    pub housing: f64,
    pub others: Vec<Rect>,
}

const MOST_DISPLAYS: usize = 16;

/// Every window on screen, front to back.
pub fn on_screen() -> Vec<Shown> {
    let mut windows = Vec::new();
    each(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID, |row| windows.extend(shown(row)));
    windows
}

/// Those windows on screen that `wanted` picks, front to back, with what their
/// app and they are called. Nothing is read of the others' names.
pub fn on_screen_named(wanted: impl Fn(&Shown) -> bool) -> Vec<(Shown, String, String)> {
    let mut windows = Vec::new();
    each(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID, |row| {
        windows.extend(shown(row).filter(&wanted).map(|window| {
            // SAFETY: the keys are constants of the framework.
            let (app, title) = unsafe { (text(row, kCGWindowOwnerName), text(row, kCGWindowName)) };
            (window, app.unwrap_or_default(), title.unwrap_or_default())
        }));
    });
    windows
}

/// `window` and everything in front of it, front to back, seen at one moment.
/// Without `window` itself when it is not on screen.
pub fn down_to(window: u32) -> Vec<Shown> {
    let option = CGWindowListOption::OptionOnScreenAboveWindow | CGWindowListOption::OptionIncludingWindow;
    let mut windows = Vec::new();
    each(option, window, |row| {
        // SAFETY: the key is a constant of the framework.
        let on_screen = unsafe { value::<CFBoolean>(row, kCGWindowIsOnscreen) }.is_some_and(|on| on.as_bool());
        windows.extend(shown(row).filter(|_| on_screen));
    });
    windows
}

/// Title and place of a window, whether it is on screen or not.
pub fn looks(window: u32) -> Option<(String, Rect)> {
    let ids = [window as usize as *const c_void];
    // SAFETY: an array of one plain number, which is what the list takes, and
    // without callbacks nothing is done to it.
    let rows = unsafe {
        let ids = CFArray::new(None, ids.as_ptr().cast_mut(), 1, std::ptr::null())?;
        // Not `CGWindowListCopyWindowInfo`, which has no row for a window that
        // is minimised, and one with the size of its Dock tile on the way there.
        CGWindowListCreateDescriptionFromArray(Some(&ids))?
    };
    if rows.count() == 0 {
        return None;
    }
    // SAFETY: the array holds one dictionary per window and outlives `row`.
    let row = unsafe { &*(rows.value_at_index(0) as *const CFDictionary) };
    let bounds = shown(row).filter(|shown| shown.id == window)?.bounds;
    // SAFETY: the key is a constant of the framework.
    Some((unsafe { text(row, kCGWindowName) }?, bounds))
}

/// The layer that menus are on, while they are open.
pub fn menu_layer() -> i32 {
    CGWindowLevelForKey(CGWindowLevelKey::PopUpMenuWindowLevelKey)
}

/// The layer of the window that draws the pointer.
pub fn cursor_layer() -> i32 {
    CGWindowLevelForKey(CGWindowLevelKey::CursorWindowLevelKey)
}

/// Opens AppKit's connection to the window server, without which `hit` has no
/// answer. Nothing else of AppKit's is started.
pub fn connect(_main_thread: MainThreadMarker) {
    NSApplication::load();
}

/// The window that a click at `at` would go to, by the window server's own
/// rules: it knows which windows let clicks through and what shape they have.
/// `None` before `connect`.
pub fn hit(at: Point) -> Option<u32> {
    autoreleasepool(|_| {
        // AppKit counts from the bottom of the first screen and turns that back
        // with the height it remembers, so it has to be given the same one, out
        // of date or not. Half a point is the middle of the one asked about.
        let at = CGPoint { x: at.x + 0.5, y: first_screen_height()? - (at.y + 0.5) };
        // SAFETY: a class method that takes a point and a number and returns a
        // number. It asks the window server and touches nothing of AppKit's that
        // belongs to the main thread.
        let number: isize =
            unsafe { msg_send![class!(NSWindow), windowNumberAtPoint: at, belowWindowWithWindowNumber: 0isize] };
        u32::try_from(number).ok().filter(|number| *number != 0)
    })
}

/// Whether a window can be seen on any Space. Not one that is closed, minimised
/// or hidden. Takes some milliseconds. `None` if that is not to be had.
pub fn is_on_any_space(window: u32) -> Option<bool> {
    let options = NSWindowNumberListOptions::AllApplications | NSWindowNumberListOptions::AllSpaces;
    autoreleasepool(|_| {
        // SAFETY: a class method that takes options and returns numbers. It asks
        // the window server and touches nothing of AppKit's own.
        let all: Option<Retained<NSArray<NSNumber>>> =
            unsafe { msg_send![class!(NSWindow), windowNumbersWithOptions: options] };
        let all = all.filter(|all| all.count() > 0)?; // there is always something
        Some(all.iter().any(|number| number.unsignedIntValue() == window))
    })
}

/// The height AppKit flips by. A process without a main run loop, as the host,
/// may not hear of another main display, and then this is still the old one's.
pub fn first_screen_height() -> Option<f64> {
    autoreleasepool(|_| {
        // SAFETY: a class method that returns an array of screens. They are
        // kept behind a lock, and no other method than `frame` is called.
        let frame: CGRect = unsafe {
            let screens: Retained<NSArray<NSScreen>> = msg_send![class!(NSScreen), screens];
            let first = screens.firstObject()?;
            msg_send![&*first, frame]
        };
        (frame.size.height > 0.0).then_some(frame.size.height)
    })
}

fn housing() -> f64 {
    autoreleasepool(|_| {
        // SAFETY: as in `first_screen_height`.
        let insets: Option<NSEdgeInsets> = unsafe {
            let screens: Retained<NSArray<NSScreen>> = msg_send![class!(NSScreen), screens];
            screens.firstObject().map(|first| msg_send![&*first, safeAreaInsets])
        };
        insets.map_or(0.0, |insets| insets.top.max(0.0))
    })
}

/// The main display's height as CoreGraphics has it, which is always up to date.
pub fn main_display_height() -> f64 {
    CGDisplayBounds(CGMainDisplayID()).size.height
}

pub fn displays() -> Displays {
    let main = CGMainDisplayID();
    let (mut ids, mut count) = ([0u32; MOST_DISPLAYS], 0u32);
    // SAFETY: `ids` has room for the number of displays asked for.
    let listed = unsafe { CGGetActiveDisplayList(MOST_DISPLAYS as u32, ids.as_mut_ptr(), &mut count) };
    let count = if listed == CGError::Success { (count as usize).min(MOST_DISPLAYS) } else { 0 };
    let others = ids[..count].iter().filter(|id| **id != main).map(|id| rect(CGDisplayBounds(*id))).collect();
    Displays { main: rect(CGDisplayBounds(main)), housing: housing(), others }
}

fn each(option: CGWindowListOption, relative_to: u32, mut look: impl FnMut(&CFDictionary)) {
    let Some(rows) = CGWindowListCopyWindowInfo(option, relative_to) else { return };
    for index in 0..rows.count() {
        // SAFETY: the array holds one dictionary per window and outlives the call.
        look(unsafe { &*(rows.value_at_index(index) as *const CFDictionary) });
    }
}

fn shown(row: &CFDictionary) -> Option<Shown> {
    // SAFETY: the keys are constants of the framework.
    unsafe {
        let number = |key: &CFString| value::<CFNumber>(row, key).and_then(|number| number.as_i64());
        let mut bounds = CGRect::default();
        if !CGRectMakeWithDictionaryRepresentation(value::<CFDictionary>(row, kCGWindowBounds), &mut bounds) {
            return None;
        }
        Some(Shown {
            id: u32::try_from(number(kCGWindowNumber)?).ok()?,
            pid: i32::try_from(number(kCGWindowOwnerPID)?).ok()?,
            layer: i32::try_from(number(kCGWindowLayer)?).ok()?,
            bounds: rect(bounds),
            alpha: value::<CFNumber>(row, kCGWindowAlpha).and_then(|alpha| alpha.as_f64()).unwrap_or(1.0),
        })
    }
}

fn text(row: &CFDictionary, key: &CFString) -> Option<String> {
    value::<CFString>(row, key).map(|text| text.to_string())
}

/// The value under `key`, if it is there and of that type.
fn value<'a, T: ConcreteType>(row: &'a CFDictionary, key: &CFString) -> Option<&'a T> {
    // SAFETY: the rows have strings as keys and CoreFoundation objects as
    // values, which live as long as the row.
    let value = unsafe { (row.value(crate::cf::key_ptr(key)) as *const CFType).as_ref() }?;
    value.downcast_ref::<T>()
}

pub fn rect(rect: CGRect) -> Rect {
    Rect::new(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only as long as no other display has become the main one.
    #[test]
    #[ignore = "needs a display"]
    fn hw_both_heights_agree_at_first() {
        assert_eq!(first_screen_height(), Some(main_display_height()));
    }
}
