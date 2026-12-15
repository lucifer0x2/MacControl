//! The menus of a window's app, as its menu bar has them, so that the viewer can
//! offer them beside the window: `Message::Menus`, and `Message::PressMenu` to
//! choose an item, which the host answers with `Message::MenuPressed`.
//!
//! Titles may name documents, as in the Window menu, so they are `Name`s and
//! never printed.

use crate::window::{Name, ViewOnly};
use std::fmt;

/// More items than this in all are not sent.
pub const MAX_MENU_ITEMS: usize = 1500;
/// A menu of the menu bar, an item in it, and two levels of submenus below.
pub const MAX_MENU_DEPTH: usize = 4;

#[derive(Clone, PartialEq, Eq, Default)]
pub struct MenuItem {
    pub title: Name,
    /// As the app last said; it may decide anew when the item is chosen.
    pub enabled: bool,
    /// It has a check mark, as a setting that is on.
    pub checked: bool,
    /// A line between groups of items, nothing to choose.
    pub separator: bool,
    /// What its submenu has; empty for an item that does something itself.
    pub items: Vec<MenuItem>,
}

impl MenuItem {
    /// Of these and all below them.
    pub fn count(items: &[MenuItem]) -> usize {
        items.iter().map(|item| 1 + MenuItem::count(&item.items)).sum()
    }

    /// The item that `path` leads to, one index for each level.
    pub fn at<'a>(items: &'a [MenuItem], path: &[u16]) -> Option<&'a MenuItem> {
        let (first, rest) = path.split_first()?;
        let item = items.get(usize::from(*first))?;
        if rest.is_empty() {
            Some(item)
        } else {
            MenuItem::at(&item.items, rest)
        }
    }
}

/// Only the shape: titles are never printed.
impl fmt::Debug for MenuItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.separator { "separator" } else { "item" };
        write!(f, "MenuItem({kind}, {} bytes, {} below)", self.title.as_str().len(), MenuItem::count(&self.items))
    }
}

/// What became of a `PressMenu`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOutcome {
    Done,
    /// Not done, as the window takes no input now, for this reason.
    Refused(ViewOnly),
    /// The menus are not what the viewer was shown any more, or the item can
    /// not be chosen: nothing was done. Worth asking for the menus again.
    Changed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuItem { title: Name::new(title), enabled: true, items, ..MenuItem::default() }
    }

    #[test]
    fn a_path_leads_through_the_submenus() {
        let menus = vec![
            item("File", vec![item("Save", vec![])]),
            item("Format", vec![item("Font", vec![item("Bold", vec![])])]),
        ];
        assert_eq!(MenuItem::count(&menus), 5);
        assert_eq!(MenuItem::at(&menus, &[1, 0, 0]).map(|item| item.title.as_str()), Some("Bold"));
        assert_eq!(MenuItem::at(&menus, &[0, 0]).map(|item| item.title.as_str()), Some("Save"));
        for wrong in [&[][..], &[2], &[0, 1], &[0, 0, 0]] {
            assert!(MenuItem::at(&menus, wrong).is_none(), "{wrong:?}");
        }
    }

    #[test]
    fn a_title_is_not_printed() {
        let printed = format!("{:?}", item("Bản nháp.rtf", vec![item("x", vec![])]));
        assert!(!printed.contains("nháp") && printed.contains("1 below"), "{printed}");
    }
}
