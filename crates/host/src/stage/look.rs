//! Where one window stands, by what the window server says about it alone.
//! Cheaper than the whole list, and it knows windows that are not on screen.

use super::{Points, Seen};
use crate::cf;
use crate::window::{Desktop, Identity, Mac, Rect, Shown, Standing};
use objc2_core_foundation::{CFArray, CFDictionary, CGRect};
use objc2_core_graphics::{
    kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowOwnerPID, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCreateDescriptionFromArray,
};
use std::ffi::c_void;

pub fn at(window: &Identity) -> Seen {
    let found = row(window.window);
    let shown = found.map(|(pid, bounds, _)| Shown { id: window.window, pid, layer: 0, bounds, alpha: 1.0 });
    let standing = window.standing(shown.as_ref(), Mac::new().started(window.pid));
    match found {
        Some((_, bounds, on_screen)) if standing == Standing::There => {
            if on_screen {
                Seen::OnScreen(Points { width: bounds.width, height: bounds.height })
            } else {
                Seen::OffScreen
            }
        }
        _ => Seen::Gone,
    }
}

/// Owner, place, and whether it is on screen. While a window is minimised that
/// place is the animation's, see `Settling`; after it is the window's own again.
fn row(window: u32) -> Option<(i32, Rect, bool)> {
    let ids = [window as usize as *const c_void];
    // SAFETY: an array of one plain number, which is what the list takes, and
    // without callbacks nothing is done to it.
    let rows = unsafe {
        let ids = CFArray::new(None, ids.as_ptr().cast_mut(), 1, std::ptr::null())?;
        // Not `CGWindowListCopyWindowInfo`: that has no row for a window that is
        // not on screen, as if it were closed.
        CGWindowListCreateDescriptionFromArray(Some(&ids))?
    };
    if rows.count() == 0 {
        return None;
    }
    // SAFETY: the array holds one dictionary per window and outlives this
    // function; the keys are constants of the framework and stand for a number,
    // a dictionary and a boolean.
    unsafe {
        let row = &*(rows.value_at_index(0) as *const CFDictionary);
        let pid = i32::try_from(cf::get_i64(row, kCGWindowOwnerPID)?).ok()?;
        let on_screen = cf::get_bool(row, kCGWindowIsOnscreen).unwrap_or(false);
        let bounds = (row.value(cf::key_ptr(kCGWindowBounds)) as *const CFDictionary).as_ref();
        let mut place = CGRect::default();
        if !CGRectMakeWithDictionaryRepresentation(bounds, &mut place) {
            return None;
        }
        let (at, size) = (place.origin, place.size);
        Some((pid, Rect::new(at.x, at.y, size.width, size.height), on_screen))
    }
}

#[cfg(test)]
mod tests;
