//! Text must not reach the host with a hole in it: a command with letters
//! missing, and its Return, is another command. So once a key is kept back, for
//! whatever reason, all that follow are, until the user has stopped typing for a
//! moment or begun anew. The host does the same for the keys that it gives up
//! (`typing` there), but it does not see those that are kept back here.

use macremote_proto::{Control, ViewKey, ViewOnly};
use std::time::Duration;

/// Who has not pressed a key for this long begins something new.
const STOPPED: Duration = Duration::from_secs(1);

/// All times are those at which something was pressed, counted from the same
/// moment. When it is dealt with can be later, and is no measure: keys that had
/// to wait would seem to come after a pause.
#[derive(Default)]
pub(super) struct Pause {
    cut: Option<Cut>,
    /// The last key that went out, and to which view.
    sent: Option<(ViewKey, Duration)>,
}

/// What is cut off of a text.
#[derive(Clone, Copy)]
struct Cut {
    pressed: Duration,
    /// There is a key that was kept back, and not only a click.
    keys: bool,
}

impl Pause {
    /// A key goes down, or repeats. `view` is the one that is shown and `control`
    /// what it takes, if there is one. Returns whether the key goes out.
    pub fn press(
        &mut self,
        at: Duration,
        view: Option<ViewKey>,
        control: Option<Control>,
        (code, flags): (u16, u32),
    ) -> bool {
        let takes = control.is_some_and(|control| control.takes_key(code, flags));
        if takes && control == Some(Control::ViewOnly(ViewOnly::Menu)) {
            // Escape is no text. It closes a menu in the middle of typing too.
            self.any_key(at);
            return true;
        }
        self.cut = self.cut.filter(|cut| at < cut.pressed + STOPPED);
        // What was sent to a view that has ended may have got there too late.
        let lost = self.sent.is_some_and(|(to, sent)| Some(to) != view && at < sent + STOPPED);
        if self.cut.is_none() && takes && !lost {
            self.sent = view.map(|view| (view, at));
            return true;
        }
        self.cut = Some(Cut { pressed: self.latest(at), keys: true });
        false
    }

    /// A key that gives no text, such as Shift: the user is still typing.
    pub fn any_key(&mut self, at: Duration) {
        let cut = self.cut.as_mut().map(|cut| &mut cut.pressed);
        let sent = self.sent.as_mut().map(|(_, sent)| sent);
        for last in cut.into_iter().chain(sent).filter(|last| at < **last + STOPPED) {
            *last = at.max(*last);
        }
    }

    /// A click into the window was kept back. What was to be typed there must not
    /// end up where the text was before.
    pub fn lost_click(&mut self, at: Duration) {
        let keys = self.cut.is_some_and(|cut| cut.keys);
        self.cut = Some(Cut { pressed: self.latest(at), keys });
    }

    /// The user begins anew: with a click that went out, or by coming back to the
    /// window.
    pub fn ends(&mut self) {
        *self = Pause::default();
    }

    /// For how long the next key will still be kept back, if one has been.
    pub fn left(&self, now: Duration) -> Option<Duration> {
        let cut = self.cut.filter(|cut| cut.keys)?;
        Some((cut.pressed + STOPPED).saturating_sub(now)).filter(|left| !left.is_zero())
    }

    fn latest(&self, at: Duration) -> Duration {
        self.cut.map_or(at, |cut| cut.pressed.max(at))
    }
}

#[cfg(test)]
mod tests;
