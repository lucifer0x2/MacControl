//! Every window there is, for when the viewer quits: then nobody is left to see
//! a program out that does not end by itself.

use super::line::Line;
use super::Ending;
use crate::launch::end_all;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The user has quit and waits for this. A program that is well ends in a few
/// hundredths of a second.
const ALL_WITHIN: Duration = Duration::from_millis(400);

static LINES: Mutex<Vec<Weak<Line>>> = Mutex::new(Vec::new());

/// From opening its program to having seen that out.
pub(super) fn add(line: &Arc<Line>) {
    let mut lines = LINES.lock().unwrap();
    lines.retain(|line| line.strong_count() > 0);
    lines.push(Arc::downgrade(line));
}

/// Closes all windows and returns once their programs have ended, which are made
/// to if they do not do it at once. Call it before this program ends.
pub fn close_all() {
    let lines: Vec<_> = LINES.lock().unwrap().iter().filter_map(Weak::upgrade).collect();
    lines.iter().for_each(|line| line.hang_up(Ending::Asked));
    let programs: Vec<_> = lines.iter().filter_map(|line| line.program()).collect();
    end_all(&programs, ALL_WITHIN);
}
