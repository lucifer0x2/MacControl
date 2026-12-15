//! The menus of an app's menu bar, read through Accessibility, and choosing an
//! item in them as the user would. The Apple menu and the app's own menu (About,
//! Hide, Quit and the Services) are left out: they belong to the other Mac.
//!
//! Indices count every part of a menu, separators too, so that a path into what
//! was read leads to the same part when it is chosen. Titles are never logged.

use super::ax::{Element, Trouble};
use macremote_proto::{MenuItem, Name, MAX_MENU_DEPTH, MAX_MENU_ITEMS};

/// The Apple menu and the app's own come first in every menu bar.
const LEFT_OUT: usize = 2;

/// The menus of the app's menu bar, as far as `MAX_MENU_ITEMS` and
/// `MAX_MENU_DEPTH` go.
pub fn read(app: &Element) -> Result<Vec<MenuItem>, Trouble> {
    let bar = app.element("AXMenuBar")?;
    let mut left = MAX_MENU_ITEMS;
    let mut menus = Vec::new();
    for title in bar.elements("AXChildren")?.iter().skip(LEFT_OUT) {
        if left == 0 {
            break;
        }
        left -= 1;
        let items = match submenu(title) {
            Some(menu) => parts(&menu, 2, &mut left)?,
            None => Vec::new(),
        };
        menus.push(MenuItem { title: name(title)?, enabled: true, items, ..MenuItem::default() });
    }
    Ok(menus)
}

/// Chooses the item at `path` if it still has this title. `Ok(false)` if it is
/// another one now, is gone, has a submenu or cannot be chosen.
pub fn press(app: &Element, path: &[u16], title: &str) -> Result<bool, Trouble> {
    let Some((first, rest)) = path.split_first().filter(|(_, rest)| !rest.is_empty()) else { return Ok(false) };
    let bar = app.element("AXMenuBar")?;
    let Some(mut part) = bar.elements("AXChildren")?.into_iter().nth(LEFT_OUT + usize::from(*first)) else {
        return Ok(false);
    };
    for index in rest {
        let Some(menu) = submenu(&part) else { return Ok(false) };
        let Some(next) = menu.elements("AXChildren")?.into_iter().nth(usize::from(*index)) else { return Ok(false) };
        part = next;
    }
    if name(&part)?.as_str() != Name::new(title).as_str() || submenu(&part).is_some() || !enabled(&part)? {
        return Ok(false);
    }
    part.perform("AXPress")?;
    Ok(true)
}

/// The parts of one menu. `depth` is that of the parts themselves.
fn parts(menu: &Element, depth: usize, left: &mut usize) -> Result<Vec<MenuItem>, Trouble> {
    let mut items = Vec::new();
    for part in menu.elements("AXChildren")? {
        if *left == 0 {
            break;
        }
        *left -= 1;
        let title = name(&part)?;
        let below = match submenu(&part).filter(|_| depth < MAX_MENU_DEPTH) {
            Some(menu) => parts(&menu, depth + 1, left)?,
            None => Vec::new(),
        };
        let checked = absent(part.text("AXMenuItemMarkChar"))?.is_some_and(|mark| !mark.is_empty());
        let enabled = enabled(&part)?;
        let separator = title.as_str().is_empty() && below.is_empty() && !enabled;
        items.push(MenuItem { title, enabled, checked, separator, items: below });
    }
    Ok(items)
}

/// The menu that opens from a menu bar title or an item, if any.
fn submenu(part: &Element) -> Option<Element> {
    part.elements("AXChildren").ok()?.into_iter().next()
}

fn name(part: &Element) -> Result<Name, Trouble> {
    Ok(Name::new(&absent(part.text("AXTitle"))?.unwrap_or_default()))
}

fn enabled(part: &Element) -> Result<bool, Trouble> {
    Ok(absent(part.flag("AXEnabled"))?.unwrap_or(false))
}

/// An attribute that a part does not have is no trouble.
fn absent<T>(answer: Result<T, Trouble>) -> Result<Option<T>, Trouble> {
    match answer {
        Ok(value) => Ok(Some(value)),
        Err(Trouble::Nothing) => Ok(None),
        Err(trouble) => Err(trouble),
    }
}
