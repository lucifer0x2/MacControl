//! Windows to try targeting on: an app that opens two of them, on the same
//! spot with the same title or apart, and says what happens to them.
//!
//!     cargo run -p macremote-host --example test_windows -- same|apart
//!
//! It prints its pid and the windows' numbers, then every event that reaches
//! one of its windows (see `arrivals`). Commands come on standard input, one a
//! line (see `commands`); the app ends when that does. `window-check.sh` runs
//! it through all of them.

mod arrivals;
mod commands;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent, NSFloatingWindowLevel, NSPanel,
    NSView, NSWindow, NSWindowAnimationBehavior, NSWindowLevel, NSWindowStyleMask,
};
use objc2_core_foundation::{kCFRunLoopCommonModes, CFRunLoop};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use std::io::BufRead;

const TITLE: &str = "MacControl test window";

define_class!(
    // SAFETY: NSView has no subclassing requirements that this breaks.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MacRemoteTestView"]
    struct TestView;

    unsafe impl NSObjectProtocol for TestView {}

    impl TestView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }
        /// Takes it, or the Mac would beep.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, _event: &NSEvent) {}
    }
);

#[derive(Default)]
struct Shown {
    windows: Vec<Retained<NSWindow>>,
    sheet: Option<Retained<NSWindow>>,
    dialog: Option<Retained<NSWindow>>,
    panel: Option<Retained<NSWindow>>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

fn frame(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn window(mtm: MainThreadMarker, at: NSRect, title: &str, color: &NSColor) -> Retained<NSWindow> {
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: a plain window; it is kept by this program, not by its closing.
    unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            at,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        // The window server reports a window that zooms in as smaller, and with
        // the display asleep the zoom never ends.
        window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        window.setAcceptsMouseMovedEvents(true);
        window.setTitle(&NSString::from_str(title));
        window.setBackgroundColor(Some(color));
        let view: Retained<TestView> = msg_send![TestView::alloc(mtm), initWithFrame: at];
        window.setContentView(Some(&view));
        window.makeFirstResponder(Some(&view));
        window
    }
}

/// A window that takes no focus, on a level of its own.
fn panel(mtm: MainThreadMarker, at: NSRect, level: NSWindowLevel) -> Retained<NSWindow> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        at,
        NSWindowStyleMask::Titled | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setLevel(level);
    Retained::into_super(panel)
}

/// Not through the main dispatch queue: a dialog or a menu runs a loop of its
/// own inside one of these, and that queue would wait for its end.
fn on_main(work: impl Fn() + 'static) {
    let main = CFRunLoop::main().expect("there is a main run loop");
    // SAFETY: the modes are a string, and the block is copied.
    unsafe { main.perform_block(kCFRunLoopCommonModes.map(|modes| modes.as_ref()), Some(&RcBlock::new(work))) };
    main.wake_up();
}

fn main() {
    let mtm = MainThreadMarker::new().expect("main runs on the main thread");
    let same = match std::env::args().nth(1).as_deref() {
        Some("same") => true,
        Some("apart") => false,
        _ => {
            eprintln!("usage: test_windows same|apart (see the top of its source)");
            std::process::exit(2);
        }
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let first = window(mtm, frame(200.0, 300.0, 480.0, 320.0), TITLE, &NSColor::systemRedColor());
    let second = if same {
        window(mtm, frame(200.0, 300.0, 480.0, 320.0), TITLE, &NSColor::systemBlueColor())
    } else {
        window(mtm, frame(760.0, 240.0, 520.0, 360.0), &format!("{TITLE} two"), &NSColor::systemBlueColor())
    };
    first.orderFrontRegardless();
    second.orderFrontRegardless();
    println!("pid {} windows {} {}", std::process::id(), first.windowNumber(), second.windowNumber());
    SHOWN.with_borrow_mut(|shown| shown.windows = vec![first, second]);
    arrivals::print_them();
    std::thread::spawn(|| {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            on_main(move || commands::act(&line));
        }
        std::process::exit(0);
    });
    app.run();
}
