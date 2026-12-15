use super::*;
use crate::net::Standby;
use macremote_proto::{Name, Size};

const SITUATION: Situation = Situation {
    host: true,
    connected: true,
    session: Session::Views,
    standby: Standby::Off,
    locked: false,
    desktop_wanted: false,
    can_pause: true,
    clipboard: true,
    clipboard_rests: false,
};

fn window(handle: u64, app: &str, title: &str) -> WindowInfo {
    let points = Size::new(800, 600).unwrap();
    WindowInfo { handle: WindowHandle(handle), app: Name::new(app), title: Name::new(title), points }
}

fn listed(windows: Vec<WindowInfo>) -> WindowList {
    WindowList { listing: Listing::Windows(windows), loading: false }
}

fn model() -> Model {
    let mut model = Model::default();
    let windows = vec![
        window(1, "TextEdit", "Notes"),
        window(2, "Đồ họa", "Bản nháp"),
        window(3, "textedit", "agenda"),
        window(4, "Preview", "Notes.pdf"),
    ];
    model.update(&SITUATION, listed(windows), 0);
    model
}

fn handles(model: &Model) -> Vec<u64> {
    model.rows().iter().map(|window| window.handle.0).collect()
}

#[test]
fn windows_are_sorted_by_app_and_title_whatever_the_case() {
    assert_eq!(handles(&model()), [2, 4, 3, 1]);
}

#[test]
fn every_word_has_to_be_in_the_app_or_the_title() {
    let mut model = model();
    for (query, found) in [
        ("notes", vec![4, 1]),
        ("  NOTES text ", vec![1]),
        ("ban nhap", vec![2]),
        ("do hoa", vec![2]),
        ("Bản", vec![2]),
        ("", vec![2, 4, 3, 1]),
        ("nothing like it", vec![]),
    ] {
        model.search(query);
        assert_eq!(handles(&model), found, "{query:?}");
    }
    model.search("xyz");
    assert_eq!(model.placeholder().unwrap(), format!("No window matches “{}”.", isolated("xyz")));
    assert!(model.picked().is_none());
}

#[test]
fn a_name_is_found_by_what_the_user_sees_of_it() {
    let mut model = Model::default();
    let tricky = vec![window(1, "Text\u{202e}Edit", "Bản\u{2028}nháp"), window(2, "Text\u{7}Edit", "agenda")];
    model.update(&SITUATION, listed(tricky), 0);
    assert_eq!(handles(&model), [2, 1], "sorted by it, too");
    model.search("ban nhap");
    assert_eq!(handles(&model), [1]);
    model.search("textedit");
    assert_eq!(handles(&model), [2, 1]);
}

#[test]
fn the_choice_stays_while_it_is_listed_and_else_is_the_first() {
    let mut model = model();
    assert_eq!(model.selected_row(), Some(0));
    model.select(Some(2));
    assert_eq!(model.picked().unwrap().handle, WindowHandle(3));
    model.search("text");
    assert_eq!((model.selected_row(), model.picked().unwrap().handle), (Some(0), WindowHandle(3)));
    model.search("notes");
    assert_eq!(model.picked().unwrap().handle, WindowHandle(4));
    model.update(&SITUATION, listed(vec![window(1, "TextEdit", "Notes")]), 0);
    assert_eq!(model.picked().unwrap().handle, WindowHandle(1));
    model.select(None);
    assert!(model.picked().is_none());
}

#[test]
fn only_as_many_windows_open_as_this_release_has() {
    let mut model = model();
    let list = listed(vec![window(1, "TextEdit", "Notes")]);
    model.update(&SITUATION, list, MAX_OPEN_WINDOWS);
    assert!(model.picked().is_none());
    assert_eq!(model.remark(), Some(Remark::Info(TOO_MANY)));
    let why = why_ended(WindowEnd::Disconnected);
    model.say(why);
    assert_eq!(model.remark(), why, "that comes first");
}

#[test]
fn only_what_the_user_did_not_do_themselves_is_a_problem() {
    let ended = |reason| why_ended(WindowEnd::Stopped(reason));
    assert_eq!(why_ended(WindowEnd::Closed), None);
    assert!(matches!(ended(StopReason::SourceClosed), Some(Remark::Info(_))));
    assert!(matches!(why_ended(WindowEnd::Disconnected), Some(Remark::Problem(_))));
    for reason in
        [StopReason::NotAvailable, StopReason::NoPermission, StopReason::CaptureFailed, StopReason::EncoderFailed]
    {
        assert!(matches!(ended(reason), Some(Remark::Problem(_))), "{reason:?}");
    }
}

#[test]
fn the_host_is_asked_once_whenever_nothing_is_known() {
    let mut model = Model::default();
    let unknown = |loading| WindowList { listing: Listing::Unknown, loading };
    let connecting = Situation { connected: false, session: Session::None, ..SITUATION };
    assert!(!model.update(&connecting, unknown(false), 0));
    assert_eq!(model.placeholder().unwrap(), "Connecting…");
    assert!(model.update(&SITUATION, unknown(false), 0));
    assert!(!model.update(&SITUATION, unknown(true), 0));
    assert!(!model.update(&SITUATION, listed(vec![]), 0));
    for listing in [Listing::Locked, Listing::NoAnswer] {
        assert!(!model.update(&SITUATION, WindowList { listing, loading: false }, 0));
    }
}

#[test]
fn why_there_is_nothing_to_pick_is_said_in_different_words() {
    let mut texts = Vec::new();
    let listings = [Listing::Unknown, Listing::Locked, Listing::NoAnswer, Listing::Windows(vec![])];
    for listing in listings {
        let mut model = Model::default();
        model.update(&SITUATION, WindowList { listing, loading: false }, 0);
        assert!(model.rows().is_empty() && model.picked().is_none());
        texts.push(model.placeholder().unwrap());
    }
    texts.dedup();
    assert_eq!(texts.len(), 4);
    assert_eq!(model().placeholder(), None);
}
