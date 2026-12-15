//! The menus of a window's app, asked for and chosen over the connection.

use super::*;
use macremote_proto::{MenuItem, MenuOutcome, Name};

fn item(title: &str, items: Vec<MenuItem>) -> MenuItem {
    MenuItem { title: Name::new(title), enabled: true, items, ..MenuItem::default() }
}

#[test]
fn the_viewer_gets_the_menus_and_chooses_an_item_of_its_window() {
    let mac = mac();
    let menus = vec![item("File", vec![item("Save", vec![]), item("Close", vec![])])];
    mac.with(|world| world.menus = menus.clone());
    let mut session = Session::with_views(mac, VideoMode::Stream);
    let key = session.start_window(LETTER, view(1, 1));
    session.viewer.send(Message::FocusView(Some(key)));
    session.viewer.send(Message::ListMenus { request: 5 }.in_view(key));
    let heard = session.viewer.message("the menus", |about, message| match message {
        Message::Menus { request: 5, menus } if about == Some(key) => Some(menus.clone()),
        _ => None,
    });
    assert_eq!(heard, menus);
    let outcome = |session: &mut Session, request, path: Vec<u16>, title: &str| {
        session.viewer.send(Message::PressMenu { request, path, title: Name::new(title) }.in_view(key));
        session.viewer.message("the outcome", |about, message| match message {
            Message::MenuPressed { request: answered, outcome } if *answered == request && about == Some(key) => {
                Some(*outcome)
            }
            _ => None,
        })
    };
    assert_eq!(outcome(&mut session, 6, vec![0, 1], "Close"), MenuOutcome::Done);
    assert_eq!(outcome(&mut session, 7, vec![0, 1], "Save"), MenuOutcome::Changed);
    assert_eq!(session.mac.with(|world| world.chosen.clone()), [(LETTER, vec![0, 1])]);

    // Nothing for a view that has ended.
    session.stop(key);
    session.viewer.send(Message::PressMenu { request: 8, path: vec![0, 0], title: Name::new("Save") }.in_view(key));
    session.viewer.watch(A_WHILE);
    assert_eq!(session.mac.with(|world| world.chosen.len()), 1);
    session.end();
}
