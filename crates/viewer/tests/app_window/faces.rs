//! From the form over the picker to a remote window and back.

use super::*;

pub fn the_window_shows_what_there_is_to_use() {
    let opener = Opener::default();
    let start = Start {
        peer: None,
        remote_command: "none".into(),
        keep_cursor: false,
        desktop: true,
        transport: Default::default(),
    };
    let app = App::new(start, Box::new(opener.clone()));
    app.resize(760.0, 560.0);
    let item = |title: &str, enabled, on| Item { title: title.into(), enabled, on };
    assert_eq!(
        app.session_menu()[..2],
        [item("Open Remote Window…", false, false), item("Remote Desktop", true, true)]
    );
    assert!(!app.can("Disconnect") && app.text().contains("Connect to a Mac"));
    app.keeps("1-form-with-the-desktop-switch");

    // A host that has only its desktop to show.
    app.command(sel!(toggleDesktop:));
    let (dial, _none) = loopback(Views::Off);
    app.connect(dial);
    app.until("the way out is offered", |app| app.text().contains("Connect with Remote Desktop"));
    assert!(app.text().contains("can only show its whole desktop"));
    app.keeps("2-form-after-an-older-host-without-desktop");

    // One with windows, and without its desktop.
    let (dial, dialled) = loopback(Views::Offered);
    app.connect(dial);
    assert!(app.text().contains("Remote Desktop is off") && app.text().contains("Connecting…"));
    app.keeps("3-desktop-off-while-connecting");
    let host = dialled.host();
    let windows = vec![
        window(1, "TextEdit", "Notes"),
        window(2, "Preview", "Invoice.pdf"),
        window(3, "TextEdit", "Bản nháp — a rather long title that does not fit into its column whatever one does"),
    ];
    lists(&app, &host, vec![]);
    app.until("it is said that there are none", |app| app.text().contains("No windows."));
    app.keeps("4-picker-empty");
    // The host can say so before it says that it was locked.
    app.link().list_windows();
    let Message::ListWindows { request } = app.hears(&host) else { panic!("it was asked") };
    host.says(Message::Windows { request, locked: true, windows: vec![] });
    app.until("the list says it is locked", |app| app.text().contains("The other Mac is locked."));
    app.keeps("5-picker-locked");
    app.link().list_windows();
    lists(&app, &host, windows.clone());
    app.until("the windows are listed", |app| app.text().contains("Invoice.pdf"));
    assert!(app.can("Open Remote Window…") && app.can("Pause") && app.can("Disconnect"));
    app.keeps("6-picker-list-desktop-off");
    app.type_in_search("ban nhap");
    assert!(!app.text().contains("Invoice.pdf"));
    app.open_selected();
    let remote = app.starts(&host);
    assert_eq!(*opener.opened.borrow(), [(WindowHandle(3), "this machine".to_string())]);
    app.until("it says that one is open", |app| app.text().contains("A remote window is open"));
    app.keeps("7-picker-while-a-window-is-open");

    // The host is locked; Desktop comes only when the user says so.
    host.says(Message::State { locked: true, bitrate_bps: 0 });
    app.until("it is said", |app| app.text().contains("The other Mac is locked"));
    assert!(!app.text().contains("Notes"));
    app.keeps("8-locked-face");
    app.command(sel!(turnOnDesktop:));
    let desktop = app.starts(&host);
    assert!(desktop.is_desktop() && !app.text().contains("locked"));
    host.says(Message::State { locked: false, bitrate_bps: 0 });
    let remote_again = app.starts(&host);
    assert!(remote_again.view == remote.view && remote_again.generation > remote.generation);

    // With Desktop on the picker has a window of its own.
    app.command(sel!(openRemoteWindow:));
    assert!(app.is_picker_panel_open());
    lists(&app, &host, windows);
    app.until("the panel has the list", |app| !app.link().window_list().loading);
    app.settle();
    keep("9-picker-panel-beside-desktop", app.panel_picture());

    // The window is closed: the app stays for the remote one, without Desktop.
    assert!(!app.close_window());
    assert!(app.is_window_hidden() && !app.is_picker_panel_open());
    assert_eq!(app.hears(&host), Message::StopView(desktop));
    host.shows(Some(remote_again), 0, By::OwnStream);
    host.says(Message::ViewStopped { key: remote_again, reason: StopReason::SourceClosed });
    app.until("the window is back when nothing else is left", |app| !app.is_window_hidden());
    assert!(app.text().contains("The window was closed on the other Mac."));
    app.keeps("10-picker-after-the-window-ended");

    app.command(sel!(pauseSession:));
    assert!(app.text().contains("Pausing"));
    assert!(app.can("Resume") && app.can("Disconnect") && !app.can("Pause") && !app.can("Open Remote Window…"));
    app.command(sel!(disconnect:));
    assert!(app.text().contains("Connect to a Mac") && !app.can("Disconnect"));
    assert!(app.close_window(), "nothing keeps the app");
}
