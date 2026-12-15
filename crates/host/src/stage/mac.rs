//! The Mac this runs on.

use super::{
    look, CurrentGeometry, DesktopHands, Found, Identity, Listed, Problem, Reports, Seen, Stage, StaysAwake, Subject,
    WindowHands,
};
use crate::capture::Source;
use crate::input::Injector;
use crate::power::{self, Awake};
use crate::session::window_input;
use crate::{display, lock, window};
use std::sync::Arc;

pub struct ThisMac;

impl Stage for ThisMac {
    fn display_size(&self) -> Option<(u32, u32)> {
        display::size()
    }
    fn display_id(&self) -> u32 {
        display::main_id()
    }
    fn display_awake(&self) -> bool {
        display::awake()
    }
    fn is_locked(&self) -> bool {
        lock::is_locked()
    }
    fn lock_screen(&self) -> bool {
        lock::lock_screen()
    }
    fn declare_activity(&self) {
        power::declare_user_activity();
    }
    fn keep_awake(&self, what: StaysAwake) -> Box<dyn Send> {
        Box::new(match what {
            StaysAwake::Display => Awake::display(),
            StaysAwake::System => Awake::system(),
        })
    }

    fn find(&self, subject: &Subject) -> Result<Box<dyn Found>, Problem> {
        Ok(Box::new(match subject {
            Subject::Display => Source::display()?,
            Subject::Window(window) => Source::window(window)?,
        }))
    }

    fn windows(&self) -> Vec<Listed> {
        window::windows()
    }
    fn look_at(&self, window: &Identity) -> Seen {
        look::at(window)
    }
    fn is_full_screen(&self, window: &Identity) -> bool {
        window::is_full_screen(window)
    }
    fn icon(&self, window: &Identity) -> Option<Vec<u8>> {
        window::icon_of(window.pid)
    }
    fn title(&self, window: &Identity) -> Option<String> {
        window::title_of(window)
    }

    fn desktop_hands(&self) -> Box<dyn DesktopHands> {
        Box::new(Injector::new())
    }
    fn window_hands(&self, window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> Box<dyn WindowHands> {
        Box::new(window_input::for_window(window, geometry, reports))
    }
}
