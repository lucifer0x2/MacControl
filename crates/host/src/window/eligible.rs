//! Which windows are offered to the viewer: the ordinary windows of ordinary
//! apps that the user could see on the main display.

use super::excluded::is_excluded;
use super::process::App;
use super::server::{Displays, Shown};

/// App names and titles are cut to this many bytes.
pub const LONGEST_NAME: usize = 256;

/// Whether the window itself is one to offer, whoever it belongs to.
pub fn is_ordinary(window: &Shown, displays: &Displays) -> bool {
    window.layer == 0 && window.alpha > 0.0 && is_on_main(window, displays) && !is_full_screen(window, displays)
}

/// Less than the point by which the menu bar is higher than a camera housing.
const SAME_EDGE: f64 = 0.5;

/// A window in full screen has a Space of its own and covers all of the main
/// display, or all below the camera housing. One that is only as large as it can
/// be begins below the menu bar.
pub fn is_full_screen(window: &Shown, displays: &Displays) -> bool {
    let (window, main) = (window.bounds, displays.main);
    window.x <= main.x + SAME_EDGE
        && window.y <= main.y + displays.housing + SAME_EDGE
        && window.x + window.width >= main.x + main.width - SAME_EDGE
        && window.y + window.height >= main.y + main.height - SAME_EDGE
}

/// Whether the windows of this app may be offered at all.
pub fn may_be_offered(app: &App) -> bool {
    app.regular && !app.bundle_id.as_deref().is_some_and(is_excluded)
}

/// A title as it is sent; `None` for a window without one.
pub fn title(title: &str) -> Option<String> {
    let title = title.trim();
    (!title.is_empty()).then(|| shortened(title))
}

/// `name`, cut to `LONGEST_NAME` bytes between two characters.
pub fn shortened(name: &str) -> String {
    let mut end = name.len().min(LONGEST_NAME);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].to_string()
}

/// A window belongs to the display that shows most of it, as to AppKit.
fn is_on_main(window: &Shown, displays: &Displays) -> bool {
    let on_main = window.bounds.shared(displays.main);
    on_main > 0.0 && displays.others.iter().all(|other| window.bounds.shared(*other) <= on_main)
}

#[cfg(test)]
mod tests {
    use super::super::geometry::Rect;
    use super::*;

    fn displays() -> Displays {
        let others = vec![Rect::new(1500.0, 0.0, 1000.0, 900.0)];
        Displays { main: Rect::new(0.0, 0.0, 1500.0, 900.0), housing: 0.0, others }
    }

    fn window(bounds: Rect) -> Shown {
        Shown { id: 7, pid: 70, layer: 0, bounds, alpha: 1.0 }
    }

    fn app(bundle_id: Option<&str>, regular: bool) -> App {
        App { name: "Some App".into(), bundle_id: bundle_id.map(str::to_string), regular }
    }

    #[test]
    fn only_windows_one_can_see_on_the_main_display_count() {
        let offered = |window: Shown| is_ordinary(&window, &displays());
        let normal = window(Rect::new(100.0, 100.0, 400.0, 300.0));
        assert!(offered(normal));
        assert!(!offered(Shown { layer: 3, ..normal }), "a panel above");
        assert!(!offered(Shown { layer: -2147483603, ..normal }), "the desktop");
        assert!(!offered(Shown { alpha: 0.0, ..normal }), "see-through");
        assert!(!offered(window(Rect::new(1600.0, 100.0, 400.0, 300.0))), "on the other display");
        assert!(!offered(window(Rect::new(100.0, 100.0, 0.0, 300.0))), "without a surface");
        assert!(!offered(window(Rect::new(0.0, 2000.0, 400.0, 300.0))), "on no display");
    }

    #[test]
    fn a_window_in_full_screen_is_not_offered_and_one_as_large_as_can_be_is() {
        let offered = |housing, y, height| {
            let displays = Displays { housing, ..displays() };
            is_ordinary(&window(Rect::new(0.0, y, 1500.0, height)), &displays)
        };
        assert!(!offered(0.0, 0.0, 900.0));
        assert!(offered(0.0, 24.0, 876.0), "below the menu bar, with the Dock hidden");
        assert!(offered(0.0, 0.0, 830.0), "above the Dock, without a menu bar");
        // With a camera housing of 32 points the menu bar has 33.
        assert!(!offered(32.0, 32.0, 868.0));
        assert!(!offered(32.0, 0.0, 900.0), "an app that also uses the space beside it");
        assert!(offered(32.0, 33.0, 867.0));
        let half = window(Rect::new(0.0, 0.0, 750.0, 900.0));
        assert!(is_ordinary(&half, &displays()), "half of it is not all of it");
    }

    #[test]
    fn a_window_across_two_displays_is_on_the_one_with_more_of_it() {
        let at = |x| is_ordinary(&window(Rect::new(x, 100.0, 400.0, 300.0)), &displays());
        assert!(at(1250.0));
        assert!(at(1300.0), "half and half");
        assert!(!at(1350.0));
        let alone = Displays { others: vec![], ..displays() };
        assert!(is_ordinary(&window(Rect::new(1400.0, 100.0, 400.0, 300.0)), &alone), "partly off the only display");
    }

    #[test]
    fn only_regular_apps_that_are_not_excluded_are_offered() {
        assert!(may_be_offered(&app(Some("com.example.editor"), true)));
        assert!(may_be_offered(&app(None, true)), "a program started without a bundle");
        assert!(!may_be_offered(&app(Some("com.example.menu-bar-item"), false)));
        assert!(!may_be_offered(&app(Some("com.apple.Passwords"), true)));
        assert!(!may_be_offered(&app(Some("dev.macremote.viewer"), true)));
    }

    #[test]
    fn a_window_needs_a_title_to_be_found_by() {
        assert_eq!(title(" Letter "), Some("Letter".into()));
        assert_eq!(title(""), None);
        assert_eq!(title(" \n\t"), None);
    }

    #[test]
    fn long_names_are_cut_between_characters() {
        assert_eq!(shortened(&"a".repeat(300)).len(), 256);
        // Three bytes each: 85 fit into 255, the 86th would end at 258.
        assert_eq!(shortened(&"\u{1ec7}".repeat(100)), "\u{1ec7}".repeat(85));
        assert_eq!(shortened("Ti\u{1ebf}ng Vi\u{1ec7}t"), "Ti\u{1ebf}ng Vi\u{1ec7}t");
        assert_eq!(shortened(""), "");
    }
}
