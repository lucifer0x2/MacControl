//! Byte layout of the menus of a window's app and of choosing an item.

use super::reader::Reader;
use super::window::{put_name, take_name, take_view_only, view_only_code};
use super::{DecodeError, T_LIST_MENUS, T_MENUS, T_MENU_PRESSED, T_PRESS_MENU};
use crate::menu::{MenuItem, MenuOutcome, MAX_MENU_DEPTH, MAX_MENU_ITEMS};
use crate::message::Message;
use crate::window::Name;

const ENABLED: u8 = 1;
const CHECKED: u8 = 2;
const SEPARATOR: u8 = 4;

pub(super) fn put_list(request: u32, out: &mut Vec<u8>) {
    out.push(T_LIST_MENUS);
    out.extend(request.to_be_bytes());
}

/// What is beyond `MAX_MENU_ITEMS` or `MAX_MENU_DEPTH` is left out.
pub(super) fn put_menus(request: u32, menus: &[MenuItem], out: &mut Vec<u8>) {
    out.push(T_MENUS);
    out.extend(request.to_be_bytes());
    let mut left = MAX_MENU_ITEMS;
    put_items(menus, 1, &mut left, out);
}

fn put_items(items: &[MenuItem], depth: usize, left: &mut usize, out: &mut Vec<u8>) {
    let items = if depth > MAX_MENU_DEPTH { &[][..] } else { items };
    let count = items.len().min(*left).min(u16::MAX.into());
    *left -= count;
    out.extend((count as u16).to_be_bytes());
    for item in &items[..count] {
        put_name(&item.title, out);
        let flags =
            (item.enabled as u8 * ENABLED) | (item.checked as u8 * CHECKED) | (item.separator as u8 * SEPARATOR);
        out.push(flags);
        put_items(&item.items, depth + 1, left, out);
    }
}

pub(super) fn take_menus(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
    let request = r.u32()?;
    let mut left = MAX_MENU_ITEMS;
    Ok(Message::Menus { request, menus: take_items(r, 1, &mut left)? })
}

fn take_items(r: &mut Reader<'_>, depth: usize, left: &mut usize) -> Result<Vec<MenuItem>, DecodeError> {
    let count = r.u16()? as usize;
    if count > *left || (depth > MAX_MENU_DEPTH && count > 0) {
        return Err(DecodeError::BadValue("number of menu items"));
    }
    *left -= count;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let title = take_name(r)?;
        let flags = r.u8()?;
        if flags & !(ENABLED | CHECKED | SEPARATOR) != 0 {
            return Err(DecodeError::BadValue("menu item"));
        }
        let (enabled, checked, separator) = (flags & ENABLED != 0, flags & CHECKED != 0, flags & SEPARATOR != 0);
        items.push(MenuItem { title, enabled, checked, separator, items: take_items(r, depth + 1, left)? });
    }
    Ok(items)
}

pub(super) fn put_press(request: u32, path: &[u16], title: &Name, out: &mut Vec<u8>) {
    out.push(T_PRESS_MENU);
    out.extend(request.to_be_bytes());
    let path = &path[..path.len().min(MAX_MENU_DEPTH)];
    out.push(path.len() as u8);
    out.extend(path.iter().flat_map(|index| index.to_be_bytes()));
    put_name(title, out);
}

pub(super) fn take_press(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
    let request = r.u32()?;
    let length = r.u8()? as usize;
    if length == 0 || length > MAX_MENU_DEPTH {
        return Err(DecodeError::BadValue("menu path"));
    }
    let path = (0..length).map(|_| r.u16()).collect::<Result<Vec<u16>, DecodeError>>()?;
    Ok(Message::PressMenu { request, path, title: take_name(r)? })
}

pub(super) fn put_pressed(request: u32, outcome: MenuOutcome, out: &mut Vec<u8>) {
    out.push(T_MENU_PRESSED);
    out.extend(request.to_be_bytes());
    out.push(match outcome {
        MenuOutcome::Done => 0,
        MenuOutcome::Changed => 1,
        MenuOutcome::Refused(why) => 1 + view_only_code(why),
    });
}

pub(super) fn take_pressed(r: &mut Reader<'_>) -> Result<Message, DecodeError> {
    let request = r.u32()?;
    let outcome = match r.u8()? {
        0 => MenuOutcome::Done,
        1 => MenuOutcome::Changed,
        code => MenuOutcome::Refused(take_view_only(code - 1).ok_or(DecodeError::BadValue("menu outcome"))?),
    };
    Ok(Message::MenuPressed { request, outcome })
}

#[cfg(test)]
mod tests {
    use super::super::T_VIEW;
    use super::*;
    use crate::view::ViewKey;
    use crate::window::ViewOnly;

    const WINDOW: ViewKey = ViewKey { view: 1, generation: 2 };

    fn item(title: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuItem { title: Name::new(title), enabled: true, items, ..MenuItem::default() }
    }

    /// As it travels: in the window's envelope.
    fn payload(message: Message) -> Vec<u8> {
        message.in_view(WINDOW).encode()[4..].to_vec()
    }

    /// The same around bytes that no encoder would write.
    fn enveloped(inner: &[u8]) -> Vec<u8> {
        let mut out = vec![T_VIEW];
        out.extend(WINDOW.prefix());
        out.extend(inner);
        out
    }

    fn read_back(message: Message) -> Message {
        match Message::decode(&payload(message)) {
            Ok(Message::View { key: WINDOW, message }) => *message,
            other => panic!("{other:?}"),
        }
    }

    fn menus() -> Vec<MenuItem> {
        let line = MenuItem { separator: true, ..MenuItem::default() };
        let bold = MenuItem { checked: true, enabled: false, ..item("Đậm", vec![]) };
        vec![item("File", vec![item("Save", vec![]), line]), item("Format", vec![item("Font", vec![bold])])]
    }

    #[test]
    fn every_menu_message_reads_back() {
        for message in [
            Message::ListMenus { request: 7 },
            Message::Menus { request: 8, menus: menus() },
            Message::Menus { request: 9, menus: Vec::new() },
            Message::PressMenu { request: 10, path: vec![1, 0, 0], title: Name::new("Đậm") },
            Message::MenuPressed { request: 10, outcome: MenuOutcome::Done },
            Message::MenuPressed { request: 11, outcome: MenuOutcome::Changed },
            Message::MenuPressed { request: 12, outcome: MenuOutcome::Refused(ViewOnly::Dialog) },
            Message::MenuPressed { request: 13, outcome: MenuOutcome::Refused(ViewOnly::Busy) },
        ] {
            assert_eq!(read_back(message.clone()), message);
            let payload = payload(message.clone());
            for cut in 1..payload.len() {
                assert!(Message::decode(&payload[..cut]).is_err(), "{message:?} cut to {cut}");
            }
        }
    }

    #[test]
    fn what_is_too_deep_or_too_much_is_left_out() {
        let deep = vec![item("1", vec![item("2", vec![item("3", vec![item("4", vec![item("5", vec![])])])])])];
        let Message::Menus { menus, .. } = read_back(Message::Menus { request: 1, menus: deep }) else { panic!() };
        assert_eq!(MenuItem::count(&menus), MAX_MENU_DEPTH, "the fifth level is left out");
        let wide = vec![item("All", (0..MAX_MENU_ITEMS + 10).map(|_| item("x", vec![])).collect())];
        let Message::Menus { menus, .. } = read_back(Message::Menus { request: 2, menus: wide }) else { panic!() };
        assert_eq!(MenuItem::count(&menus), MAX_MENU_ITEMS);
    }

    #[test]
    fn what_no_encoder_writes_is_refused() {
        let mut many = vec![T_MENUS, 0, 0, 0, 3];
        many.extend(((MAX_MENU_ITEMS + 1) as u16).to_be_bytes());
        assert!(Message::decode(&enveloped(&many)).is_err(), "too many");
        let mut odd = payload(Message::Menus { request: 4, menus: vec![item("x", vec![])] });
        let flags = odd.len() - 3;
        odd[flags] |= 0x80;
        assert!(Message::decode(&odd).is_err(), "an unknown flag");
        for path in [vec![], vec![0u16; MAX_MENU_DEPTH + 1]] {
            let mut press = vec![T_PRESS_MENU, 0, 0, 0, 5, path.len() as u8];
            press.extend(path.iter().flat_map(|index| index.to_be_bytes()));
            press.extend([0, 0]);
            assert!(Message::decode(&enveloped(&press)).is_err(), "a path of {}", path.len());
        }
        assert!(Message::decode(&enveloped(&[T_MENU_PRESSED, 0, 0, 0, 1, 9])).is_err(), "an unknown outcome");
        // A good one, to show that the envelope is not what is refused.
        assert!(Message::decode(&enveloped(&[T_MENU_PRESSED, 0, 0, 0, 1, 4])).is_ok());
        assert!(Message::decode(&[T_LIST_MENUS, 0, 0, 0, 1]).is_err(), "outside a view");
    }
}
