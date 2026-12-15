//! What the user hears when a remote window is gone, and that Desktop is seen
//! once they turn it on.

use super::*;

/// The app connected to a host, with what that takes.
struct Session {
    app: App,
    opener: Opener,
    dialled: host::Dialled,
    host: Host,
}

fn connected(desktop: bool) -> Session {
    let opener = Opener::default();
    let start =
        Start { peer: None, remote_command: "none".into(), keep_cursor: false, desktop, transport: Default::default() };
    let app = App::new(start, Box::new(opener.clone()));
    app.resize(760.0, 560.0);
    let (dial, dialled) = loopback(Views::Offered);
    app.connect(dial);
    let host = dialled.host();
    let session = Session { app, opener, dialled, host };
    if desktop {
        assert!(session.app.starts(&session.host).is_desktop());
    } else {
        // The picker is there and asks.
        lists(&session.app, &session.host, vec![window(1, "TextEdit", "Notes")]);
    }
    session.app.until("it is connected", |app| app.can("Open Remote Window…"));
    session
}

impl Session {
    /// Picks the one window there is.
    fn opens(&self) -> ViewKey {
        self.app.command(sel!(openRemoteWindow:));
        lists(&self.app, &self.host, vec![window(1, "TextEdit", "Notes")]);
        self.app.until("the window is listed", |app| !app.link().window_list().loading);
        self.app.settle();
        self.app.open_selected();
        let key = self.app.starts(&self.host);
        assert!(!self.app.is_picker_panel_open(), "it has done its work");
        key
    }

    /// Where the picker is, with Desktop on or off.
    fn picker_says(&self, text: &str) -> bool {
        self.app.panel_text().contains(text) || self.app.text().contains(text)
    }

    /// The picker comes by itself and says this, until the user has read it.
    fn explains(&self, text: &str) {
        self.app.until(text, |_| self.picker_says(text));
        self.app.command(sel!(openRemoteWindow:));
        self.app.settle();
        assert!(self.picker_says(text), "looking at it does not take it away: {text}");
    }
}

pub fn the_user_hears_why_a_window_is_gone() {
    for desktop in [true, false] {
        let session = connected(desktop);
        for (reason, text) in [
            (StopReason::EncoderFailed, "could not encode one more picture"),
            (StopReason::CaptureFailed, "could not go on showing the window"),
            (StopReason::NotAvailable, "does not have that window any more"),
            (StopReason::NoPermission, "not allowed to record its screen"),
        ] {
            let key = session.opens();
            assert!(!session.picker_says("other Mac could not"), "opening another one is acting on it");
            session.host.says(Message::ViewStopped { key, reason });
            session.explains(text);
            if desktop && reason == StopReason::NoPermission {
                keep("13-panel-with-the-longest-reason", session.app.panel_picture());
            }
            while session.host.hears_now().is_some() {}
        }

        // What goes wrong on this Mac is said on its window's thread, which
        // closes the view as well.
        session.opens();
        let (remote, problem) = session.opener.last.take().unwrap();
        std::thread::spawn(move || {
            remote.close();
            problem("The window on this Mac stopped working and was closed.");
        });
        session.explains("stopped working");
        session.app.keeps(&format!("11-why-a-window-is-gone-desktop-{}", if desktop { "on" } else { "off" }));
        if desktop {
            keep("12-panel-why-a-window-is-gone", session.app.panel_picture());
        }
    }

    // The connection is lost, and made again by itself.
    for desktop in [true, false] {
        let session = connected(desktop);
        session.opens();
        session.host.handle.close();
        let lost = "The connection was lost, and the remote window ended with it.";
        session.app.until(lost, |_| session.picker_says(lost));
        let next = session.dialled.host();
        if desktop {
            session.app.starts(&next);
        }
        session.app.until("it is connected again", |app| app.can("Open Remote Window…"));
        session.app.settle();
        assert!(session.picker_says(lost), "until the user has done something about it");
        // Leaving is the user's own doing.
        session.app.command(sel!(disconnect:));
        for _ in 0..5 {
            session.app.settle();
        }
        assert!(!session.picker_says(lost) && !session.app.is_picker_panel_open());
    }

    // So it is with a window open.
    let session = connected(false);
    session.opens();
    session.app.command(sel!(disconnect:));
    for _ in 0..5 {
        session.app.settle();
    }
    let (dial, dialled) = loopback(Views::Offered);
    session.app.connect(dial);
    lists(&session.app, &dialled.host(), vec![]);
    assert!(!session.picker_says("connection was lost"));
}

/// With Command-W, most of the time.
pub fn a_window_closed_on_the_host_is_no_problem() {
    let closed = "The window was closed on the other Mac";
    for desktop in [true, false] {
        let session = connected(desktop);
        let app = &session.app;
        let key = session.opens();
        if !desktop {
            assert!(!app.close_window() && app.is_window_hidden());
        }
        session.host.says(Message::ViewStopped { key, reason: StopReason::SourceClosed });
        app.until("the status says so", |app| app.status().contains(closed));
        assert_eq!(app.link().open_windows(), 0);
        assert!(!app.is_picker_panel_open(), "nothing comes up over Desktop");
        assert!(!app.is_window_hidden(), "without Desktop the picker comes back");
        assert_eq!(app.text().contains(closed), !desktop);
        app.until("the status goes on", |app| !app.status().contains(closed));
        if desktop {
            app.command(sel!(openRemoteWindow:));
            app.settle();
            assert!(!app.panel_text().contains(closed), "it is old news by then");
        } else {
            app.keeps("14-picker-after-the-user-closed-the-window-there");
        }
    }
}

pub fn desktop_comes_into_view_when_turned_on() {
    let session = connected(false);
    let app = &session.app;
    session.opens();
    for action in [sel!(toggleDesktop:), sel!(turnOnDesktop:)] {
        assert!(!app.close_window() && app.is_window_hidden());
        app.command(action);
        let desktop = app.starts(&session.host);
        assert!(desktop.is_desktop() && !app.is_window_hidden(), "{action:?}");
        app.command(sel!(toggleDesktop:));
        assert_eq!(app.hears(&session.host), Message::StopView(desktop));
        assert!(!app.is_window_hidden(), "only closing it hides it");
        while session.host.hears_now().is_some() {}
    }
    assert!(!app.close_window() && app.is_window_hidden());
    app.command(sel!(openRemoteWindow:));
    assert!(!app.is_window_hidden(), "the picker is in it");
}
