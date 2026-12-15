//! What a test starts with: how video travels, how the two ends are made, and
//! the made-up Mac of the host.

use super::decoder::{Decoder, Reader, VideoToolbox};
use macremote_host::session::VideoMode;
use macremote_host::synthetic::{self, SyntheticMac, DISPLAY};
use macremote_transport::Views;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Once;
use std::time::Duration;

pub const MODES: [VideoMode; 3] = [VideoMode::Stream, VideoMode::Datagrams, VideoMode::FrameStreams];
/// The numbers of two windows of the made-up Mac.
pub const LETTER: u32 = 11;
pub const PAGE: u32 = 12;
/// Long enough to see whether something goes on that should not.
pub const A_WHILE: Duration = Duration::from_millis(300);

/// What a test starts with.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub mode: VideoMode,
    /// The Mac's own HEVC encoder and decoder, and pictures of ordinary sizes.
    pub hardware: bool,
    /// `Off`: a host from before there were views.
    pub host: Views,
    /// A viewer from before there were views.
    pub old_viewer: bool,
    /// The hands for a window that a real Mac has, see `desk`.
    pub real_hands: bool,
    /// Nothing moves on the host's Mac: there is a picture when a capture
    /// begins or changes its size, and no other.
    pub still: bool,
    /// A path that carries only so much.
    pub path_bps: Option<u64>,
}

impl Setup {
    pub fn fake(mode: VideoMode) -> Setup {
        Setup {
            mode,
            hardware: false,
            host: Views::Offered,
            old_viewer: false,
            real_hands: false,
            still: false,
            path_bps: None,
        }
    }

    pub fn hardware(mode: VideoMode) -> Setup {
        Setup { hardware: true, ..Setup::fake(mode) }
    }

    pub fn decoder(&self) -> Box<dyn Decoder> {
        if self.hardware {
            Box::<VideoToolbox>::default()
        } else {
            Box::<Reader>::default()
        }
    }

    /// A display and two windows of other shapes.
    pub fn mac(&self) -> SyntheticMac {
        let mac = |display| SyntheticMac::new(display, &board());
        let window = synthetic::Window::new;
        let (mac, letter, page) = match self.hardware {
            true => (mac((1920, 1200)), window(800.0, 600.0), window(500.0, 400.0)),
            false => (mac((640, 400)).with_fake_encoder(), window(160.0, 120.0), window(200.0, 100.0)),
        };
        mac.with(|world| {
            world.rate = if self.hardware { 60 } else { 30 };
            world.windows.insert(LETTER, letter);
            world.windows.insert(PAGE, page);
            for source in [DISPLAY, LETTER, PAGE] {
                world.source(source).still = self.still;
            }
        });
        mac
    }
}

/// A pasteboard that nobody else uses.
fn board() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    format!("dev.macremote.test.e2e.{}.{}", std::process::id(), COUNT.fetch_add(1, Relaxed))
}

/// The user's clipboard is not for tests. Before any link is made.
pub fn own_clipboard() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| std::env::set_var("MACREMOTE_PASTEBOARD", board()));
}
