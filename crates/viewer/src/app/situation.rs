//! What the main window shows and which commands can be used, from how the
//! session stands. Menus, switches and the window all go by this one answer.

use crate::net::{Link, Session, Standby};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Situation {
    /// The user has chosen a host, connected or not.
    pub host: bool,
    pub connected: bool,
    pub session: Session,
    pub standby: Standby,
    /// The host's screen.
    pub locked: bool,
    pub desktop_wanted: bool,
    pub can_pause: bool,
    /// Whether the clipboard can be sent and fetched, and if not, whether only
    /// because it rests while the host is locked.
    pub clipboard: bool,
    pub clipboard_rests: bool,
}

/// What the main window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    /// For the host's address.
    Form,
    Desktop,
    Paused,
    /// Desktop is off: the host's windows to pick from.
    Windows,
    /// Desktop is off, and there is nothing to pick from before the user has
    /// unlocked the host.
    Locked,
}

/// Whether something can be used, and if not why, for the user.
pub(super) type Usable = Result<(), &'static str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Offer {
    pub open_window: Usable,
    pub switch_desktop: Usable,
    /// How the switch stands.
    pub desktop: bool,
    pub pause: Usable,
    pub resume: bool,
    pub disconnect: bool,
    pub clipboard: Usable,
}

const NO_HOST: &str = "Needs a connected Mac";
const PAUSED: &str = "Resume the session first";
const NO_WINDOWS: &str = "The other Mac's MacControl is too old to show single windows. Update it there.";
const ALWAYS_DESKTOP: &str = "The other Mac's MacControl is too old to be used without its desktop. Update it there.";
const NO_CLIPBOARD: &str = "Needs a connected host whose MacControl knows the clipboard";
const CLIPBOARD_RESTS: &str =
    "The other Mac is locked. Its clipboard can be used once it is unlocked, or with Remote Desktop on.";
const CANNOT_PAUSE: &str = "Needs a connected host whose MacControl can pause as well";

impl Situation {
    pub fn of(link: &Link, host: bool) -> Situation {
        Situation {
            host,
            connected: link.connected(),
            session: link.session(),
            standby: link.standby(),
            locked: link.locked(),
            desktop_wanted: link.desktop_wanted(),
            can_pause: link.standby_usable(),
            clipboard: link.clipboard_usable(),
            clipboard_rests: link.clipboard_rests(),
        }
    }

    pub fn face(&self) -> Face {
        match self {
            Situation { host: false, .. } => Face::Form,
            Situation { standby, .. } if *standby != Standby::Off => Face::Paused,
            _ if self.desktop() => Face::Desktop,
            Situation { connected: true, locked: true, .. } => Face::Locked,
            _ => Face::Windows,
        }
    }

    pub fn offer(&self) -> Offer {
        let paused = self.standby != Standby::Off;
        let open_window = match self.session {
            _ if !self.host || !self.connected => Err(NO_HOST),
            Session::DesktopOnly => Err(NO_WINDOWS),
            _ if paused => Err(PAUSED),
            _ => Ok(()),
        };
        Offer {
            open_window,
            switch_desktop: if self.session == Session::DesktopOnly { Err(ALWAYS_DESKTOP) } else { Ok(()) },
            desktop: self.desktop(),
            pause: if self.host && self.can_pause && !paused { Ok(()) } else { Err(CANNOT_PAUSE) },
            resume: self.host && matches!(self.standby, Standby::Pausing | Standby::On { .. }),
            disconnect: self.host,
            clipboard: match self.host {
                true if self.clipboard => Ok(()),
                true if self.connected && !paused && self.clipboard_rests => Err(CLIPBOARD_RESTS),
                _ => Err(NO_CLIPBOARD),
            },
        }
    }

    fn desktop(&self) -> bool {
        self.desktop_wanted || self.session == Session::DesktopOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON_A_BREAK: Standby = Standby::On { locked: true, lock_failed: false };

    const IN_USE: Situation = Situation {
        host: true,
        connected: true,
        session: Session::Views,
        standby: Standby::Off,
        locked: false,
        desktop_wanted: true,
        can_pause: true,
        clipboard: true,
        clipboard_rests: false,
    };
    const WITHOUT_DESKTOP: Situation = Situation { desktop_wanted: false, ..IN_USE };
    const CONNECTING: Situation =
        Situation { connected: false, session: Session::None, can_pause: false, clipboard: false, ..IN_USE };
    const NOBODY: Situation = Situation { host: false, ..CONNECTING };
    const OLD_HOST: Situation = Situation { session: Session::DesktopOnly, ..IN_USE };
    const PAUSED_NOW: Situation = Situation { standby: ON_A_BREAK, clipboard: false, ..IN_USE };

    #[test]
    fn the_window_shows_desktop_only_while_it_is_on() {
        assert_eq!(IN_USE.face(), Face::Desktop);
        assert_eq!(CONNECTING.face(), Face::Desktop);
        assert_eq!(WITHOUT_DESKTOP.face(), Face::Windows);
        assert_eq!(Situation { desktop_wanted: false, ..CONNECTING }.face(), Face::Windows);
        for desktop_wanted in [true, false] {
            assert_eq!(Situation { desktop_wanted, ..NOBODY }.face(), Face::Form);
            assert_eq!(Situation { desktop_wanted, ..PAUSED_NOW }.face(), Face::Paused);
        }
    }

    #[test]
    fn a_locked_host_is_shown_by_its_lock_screen_or_by_a_word() {
        assert_eq!(Situation { locked: true, ..IN_USE }.face(), Face::Desktop);
        assert_eq!(Situation { locked: true, ..WITHOUT_DESKTOP }.face(), Face::Locked);
        let lost = Situation { locked: true, connected: false, ..WITHOUT_DESKTOP };
        assert_eq!(lost.face(), Face::Windows, "what was said of the last connection is old");
    }

    #[test]
    fn everything_stays_in_reach_with_desktop_off() {
        for situation in [IN_USE, WITHOUT_DESKTOP, Situation { locked: true, ..IN_USE }] {
            let Offer { open_window, switch_desktop, desktop, pause, resume, disconnect, clipboard } =
                situation.offer();
            assert!(open_window.is_ok() && switch_desktop.is_ok() && pause.is_ok() && disconnect && clipboard.is_ok());
            assert_eq!((desktop, resume), (situation.desktop_wanted, false));
        }
    }

    #[test]
    fn the_clipboard_of_a_locked_host_waits_until_its_screen_can_be_seen() {
        let locked = Situation { locked: true, clipboard: false, clipboard_rests: true, ..WITHOUT_DESKTOP };
        let offer = locked.offer();
        assert_eq!(offer.clipboard, Err(CLIPBOARD_RESTS));
        assert!(offer.open_window.is_ok() && offer.switch_desktop.is_ok() && offer.pause.is_ok() && offer.disconnect);
        assert_eq!(Situation { standby: ON_A_BREAK, ..locked }.offer().clipboard, Err(NO_CLIPBOARD));
        assert_eq!(Situation { host: false, ..locked }.offer().clipboard, Err(NO_CLIPBOARD));
    }

    #[test]
    fn a_pause_leaves_the_switch_and_the_ways_out() {
        let offer = PAUSED_NOW.offer();
        assert_eq!(offer.open_window, Err(PAUSED));
        assert!(offer.switch_desktop.is_ok() && offer.resume && offer.disconnect);
        assert!(offer.pause.is_err() && offer.clipboard.is_err());
        let resuming = Situation { standby: Standby::Resuming { lock_failed: false }, ..PAUSED_NOW };
        assert!(!resuming.offer().resume, "once is enough");
    }

    #[test]
    fn an_old_host_has_desktop_and_says_why_it_has_no_more() {
        let offer = Situation { desktop_wanted: false, ..OLD_HOST }.offer();
        assert!(offer.desktop, "whatever was wanted");
        assert_eq!((offer.open_window, offer.switch_desktop), (Err(NO_WINDOWS), Err(ALWAYS_DESKTOP)));
        assert!(offer.pause.is_ok() && offer.disconnect && offer.clipboard.is_ok());
    }

    #[test]
    fn without_a_connection_only_the_next_one_can_be_prepared() {
        let offer = NOBODY.offer();
        assert!(offer.switch_desktop.is_ok() && !offer.disconnect && !offer.resume && offer.clipboard.is_err());
        assert!(offer.open_window.is_err() && offer.pause.is_err());
        let offer = CONNECTING.offer();
        assert!(offer.switch_desktop.is_ok() && offer.disconnect);
        assert!(offer.open_window.is_err() && offer.pause.is_err());
    }
}
