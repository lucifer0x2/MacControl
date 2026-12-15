//! One of the host's windows, opened without a screen: how soon its first
//! picture comes, whether it goes on while Desktop is switched on and off, and
//! whether Desktop's pictures stop when it is off. It can also scroll in the
//! window, and click into it and type, for a test app on the host to count what
//! arrives. Names of windows are never printed, only where in the list the
//! chosen one is.

use super::counted::Counted;
use super::heard::Heard;
use super::{Plan, Scroll};
use crate::display::DecodeCheck;
use crate::net::{Desktop, Link, Listing, OpenWindow, RemoteWindow, Session};
use macremote_proto::{ScrollPhase, WindowEvent, WindowInfo, WindowInput};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// For the connection, the list and the first picture each.
const WAIT: Duration = Duration::from_secs(30);
/// Desktop stays on, and off, this long at each toggle.
const TOGGLE_EVERY: Duration = Duration::from_secs(2);
/// After this long a picture of Desktop that was switched off would be late.
const LATE_AFTER: Duration = Duration::from_millis(300);
const LOOK_EVERY: Duration = Duration::from_millis(10);
/// The key A, where a Latin layout has it.
const KEY_A: u16 = 0;
const KEY_EVERY: Duration = Duration::from_millis(60);
/// For the host to raise the window that was clicked into.
const AFTER_CLICK: Duration = Duration::from_millis(500);
/// A trackpad's pace, and how far it scrolls at each step, in points.
const SCROLL_EVERY: Duration = Duration::from_millis(8);
const SCROLL_STEP: f32 = 10.0;

pub fn run(link: &Arc<Link>, wanted: &str, plan: &Plan, desktop: &Counted<DecodeCheck>) -> Result<(), String> {
    until("a connection", || link.connected() && link.session() != Session::None)?;
    if link.session() != Session::Views {
        return Err("the host can only show its desktop".into());
    }
    let windows = list(link)?;
    let matches = |info: &WindowInfo| [info.app.as_str(), info.title.as_str()].iter().any(|name| has(name, wanted));
    let index = windows.iter().position(matches).ok_or(format!("none of the {} windows matches", windows.len()))?;
    eprintln!("window {} of {} matches", index + 1, windows.len());

    let shown = Counted::new(DecodeCheck::default());
    let heard = Heard::default();
    let noted = heard.clone();
    let asked = Instant::now();
    let opened = OpenWindow {
        handle: windows[index].handle,
        sink: Box::new(shown.clone()),
        news: Box::new(move |news| noted.note(news)),
    };
    let window = link.open_window(opened).map_err(|why| format!("not opened: {why:?}"))?;
    window.set_focused(true);
    until("the window's first picture", || shown.first().is_some())?;
    let first = shown.first().unwrap_or(asked).duration_since(asked);
    eprintln!("window: first picture {} ms after it was asked for", first.as_millis());
    if let Some(scroll) = plan.scroll {
        scroll_in(&window, &heard, scroll)?;
    }
    if plan.keys > 0 {
        type_into(&window, &heard, plan.keys)?;
    }

    let mut late = 0;
    for round in 1..=plan.toggles {
        let before = shown.frames();
        link.set_desktop(true);
        until("Desktop", || link.desktop() == Desktop::On && desktop.frames() > 0)?;
        std::thread::sleep(TOGGLE_EVERY);
        link.set_desktop(false);
        std::thread::sleep(LATE_AFTER);
        let off = desktop.frames();
        std::thread::sleep(TOGGLE_EVERY - LATE_AFTER);
        late += desktop.frames() - off;
        eprintln!("toggle {round}: window +{} frames, desktop {off} in all", shown.frames() - before);
    }
    std::thread::sleep(plan.duration.saturating_sub(asked.elapsed()));
    let (starts, ended) = (heard.starts(), heard.ended());
    eprintln!(
        "window: {} frames, {} refused, started {starts} time(s), {} title(s), ended {ended:?}; \
         desktop frames after it was off: {late}",
        shown.frames(),
        shown.refused(),
        heard.titles(),
    );
    window.close();
    match (starts, ended, late) {
        (1, None, 0) => Ok(()),
        _ => Err("the window started again or ended, or Desktop showed pictures after it was off".into()),
    }
}

/// A click in the middle, which raises the window on the host, then `keys`
/// presses of A at a typist's pace.
fn type_into(window: &RemoteWindow, heard: &Heard, keys: u32) -> Result<(), String> {
    until("the window's state", || heard.target().is_some())?;
    let send = |event| {
        if let Some((key, geometry)) = heard.target() {
            window.input(key, WindowInput { geometry, event });
        }
    };
    for (buttons, clicks) in [(0, 0), (1, 1), (0, 1)] {
        send(WindowEvent::Pointer { x: 0.5, y: 0.5, buttons, clicks });
    }
    std::thread::sleep(AFTER_CLICK);
    for _ in 0..keys {
        send(WindowEvent::Key { code: KEY_A, down: true, flags: 0 });
        send(WindowEvent::Key { code: KEY_A, down: false, flags: 0 });
        std::thread::sleep(KEY_EVERY);
    }
    eprintln!("window: clicked once in the middle and typed {keys} keys");
    Ok(())
}

/// One gesture as a trackpad makes it: it begins, goes on and ends, and the
/// host's Mac adds its own momentum.
fn scroll_in(window: &RemoteWindow, heard: &Heard, scroll: Scroll) -> Result<(), String> {
    until("the window's state", || heard.target().is_some())?;
    let send = |dy, phase| {
        if let Some((key, geometry)) = heard.target() {
            let event = WindowEvent::Scroll { x: scroll.x, y: scroll.y, dx: 0.0, dy, precise: true, phase };
            window.input(key, WindowInput { geometry, event });
        }
    };
    // Down the page is up on the trackpad.
    let dy = if scroll.steps > 0 { -SCROLL_STEP } else { SCROLL_STEP };
    send(dy, ScrollPhase::Began);
    for _ in 1..scroll.steps.unsigned_abs() {
        std::thread::sleep(SCROLL_EVERY);
        send(dy, ScrollPhase::Changed);
    }
    std::thread::sleep(SCROLL_EVERY);
    send(0.0, ScrollPhase::Ended);
    eprintln!("window: scrolled once, {} steps of {SCROLL_STEP} points", scroll.steps);
    Ok(())
}

fn list(link: &Link) -> Result<Vec<WindowInfo>, String> {
    link.list_windows();
    let mut answer = None;
    until("the list of windows", || {
        answer = match link.window_list().listing {
            Listing::Windows(windows) => Some(Ok(windows)),
            Listing::Locked => Some(Err("the host's screen is locked".to_string())),
            Listing::NoAnswer => Some(Err("the host did not list its windows".to_string())),
            Listing::Unknown => None,
        };
        answer.is_some()
    })?;
    answer.expect("found")
}

/// Whether `name` has `wanted` in it, whatever the case.
fn has(name: &str, wanted: &str) -> bool {
    name.to_lowercase().contains(&wanted.to_lowercase())
}

fn until(what: &str, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let deadline = Instant::now() + WAIT;
    while !done() {
        if Instant::now() > deadline {
            return Err(format!("no {what} within {} s", WAIT.as_secs()));
        }
        std::thread::sleep(LOOK_EVERY);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_is_somewhere_in_the_window_and_goes_somewhere() {
        assert_eq!(Scroll::parse("0.2,0.5,-30"), Some(Scroll { x: 0.2, y: 0.5, steps: -30 }));
        for bad in ["0.2,0.5", "0.2,0.5,0", "1.5,0.5,3", "0.2,0.5,3,4", "a,b,c"] {
            assert_eq!(Scroll::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_name_matches_whatever_the_case() {
        assert!(has("TextEdit", "textedit") && has("Bản nháp.rtf", "NHÁP") && !has("Notes", "TextEdit"));
    }
}
