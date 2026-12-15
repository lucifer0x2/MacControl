//! What can be captured: the main display, or one window and nothing else.

use super::{access_granted, content, Capture, CaptureConfig, Kind};
use crate::display;
use crate::stage::{Captured, Found, Identity, PictureSink, Points, Problem, Surface};
use objc2::rc::Retained;
use objc2::AnyThread;
use objc2_core_graphics::CGMainDisplayID;
use objc2_foundation::NSArray;
use objc2_screen_capture_kit::SCContentFilter;

pub struct Source {
    filter: Retained<SCContentFilter>,
    kind: Kind,
    surface: Surface,
}

// SAFETY: the filter is not changed after it was made, and it goes to one
// thread at a time.
unsafe impl Send for Source {}

impl Source {
    /// Tried also without the grant, which the host has asked for at its start:
    /// the user may have given it since.
    pub fn display() -> Result<Source, Problem> {
        let content = content::with_a_display()?;
        // SAFETY: plain property reads and initialisers on objects we own.
        let filter = unsafe {
            let main = CGMainDisplayID();
            let displays = content.displays();
            let display = displays
                .iter()
                .find(|d| d.displayID() == main)
                .or_else(|| displays.firstObject())
                .ok_or_else(|| Problem::Failed("ScreenCaptureKit reports no display".into()))?;
            SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &NSArray::new())
        };
        // SAFETY: plain property reads.
        let (shown, scale) = unsafe { (filter.contentRect().size, f64::from(filter.pointPixelScale())) };
        let pixels = display::size().unwrap_or(((shown.width * scale) as u32, (shown.height * scale) as u32));
        let points = Points { width: pixels.0.into(), height: pixels.1.into() };
        Ok(Source { filter, kind: Kind::Display, surface: Surface { points, pixels } })
    }

    /// The filter is for this window alone. Sheets, menus and other windows of
    /// the app are windows of their own and not in the picture; the header
    /// speaks of child windows only for filters of a display or an app.
    pub fn window(window: &Identity) -> Result<Source, Problem> {
        // Without the grant the question would put a prompt on this Mac's screen.
        if !access_granted(false) {
            return Err(Problem::NoPermission);
        }
        let content = content::shareable()?;
        // SAFETY: plain property reads and initialisers on objects we own.
        unsafe {
            let windows = content.windows();
            let is_it = |pid: Option<i32>, number: u32| number == window.window && pid == Some(window.pid);
            let found = windows
                .iter()
                .find(|w| is_it(w.owningApplication().map(|app| app.processID()), w.windowID()))
                .ok_or(Problem::NoSource)?;
            let filter = SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &found);
            let (size, scale) = (found.frame().size, f64::from(filter.pointPixelScale()).max(1.0));
            let points = Points { width: size.width, height: size.height };
            let pixels = ((size.width * scale).round() as u32, (size.height * scale).round() as u32);
            Ok(Source { filter, kind: Kind::Window, surface: Surface { points, pixels } })
        }
    }
}

impl Found for Source {
    fn surface(&self) -> Surface {
        self.surface
    }

    fn start(self: Box<Self>, config: CaptureConfig, sink: PictureSink) -> Result<Box<dyn Captured>, Problem> {
        Ok(Box::new(Capture::start(&self.filter, self.kind, config, sink)?))
    }
}
