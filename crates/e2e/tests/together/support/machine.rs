//! The host's Mac: the made-up one of the host's crate, with a note of every
//! picture it draws, apps that do not take every size, and, if wanted, the hands
//! that a real Mac has for windows.

use super::desk::Desk;
use super::log::Log;
use macremote_host::session::hands::WindowHands;
use macremote_host::stage::{
    CaptureConfig, Captured, Content, CurrentGeometry, DesktopHands, Encode, EncodedSink, EncoderSettings, Found,
    Identity, Listed, PictureSink, Problem, Reports, Seen, Shot, Stage, StaysAwake, Subject, Surface,
};
use macremote_host::synthetic::pictures::{self, Mark};
use macremote_host::synthetic::{Did, SyntheticMac};
use macremote_proto::{Size, WindowInput};
use objc2_core_video::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a real Mac waits for a display, and how often it looks.
const DISPLAY_WAIT: Duration = Duration::from_secs(5);
const DISPLAY_LOOK: Duration = Duration::from_millis(250);

/// What a picture was when it was drawn.
#[derive(Debug, Clone, Copy)]
pub struct Drawn {
    pub at: Instant,
    pub pixels: (u32, u32),
    /// `None` for the display.
    pub content: Option<Content>,
}

impl Drawn {
    /// The size that the window had, in points.
    pub fn points(&self) -> Option<(f64, f64)> {
        self.content.map(|content| (content.size.width / content.scale, content.size.height / content.scale))
    }

    /// Whether the window reaches all edges of the picture, in its own shape.
    /// Pictures have even sides, so a pixel or two may be missing.
    pub fn is_filled(&self) -> bool {
        self.content.is_none_or(|Content { size, pixels_per_point, .. }| {
            let is = |points: f64, pixels: u32| (points * pixels_per_point - f64::from(pixels)).abs() <= 2.0;
            is(size.width, self.pixels.0) && is(size.height, self.pixels.1)
        })
    }
}

/// Something the session had done, and how many pictures of that source had been
/// drawn by then: the next one can show it.
#[derive(Debug, Clone, Copy)]
pub struct Done {
    pub did: Did,
    pub pictures: u32,
}

/// By their marks: the source, which of its captures, and the count.
type Drawings = Arc<Mutex<HashMap<(u16, u8, u32), Drawn>>>;

/// What an app makes of a size it is asked for.
type Fit = fn(Size) -> Size;

/// Clones are the same Mac.
#[derive(Clone)]
pub struct Machine {
    pub mac: SyntheticMac,
    pub done: Log<Done>,
    drawn: Drawings,
    pub fits: Arc<Mutex<Fit>>,
    /// So many bytes more in every frame, which say nothing.
    pub padding: Arc<AtomicUsize>,
    /// With the hands of a real Mac.
    pub desk: Option<Desk>,
}

impl Machine {
    /// `mac` must not tell anybody else what it does.
    pub fn new(mac: SyntheticMac, desk: bool) -> Machine {
        let (tell, told) = std::sync::mpsc::channel();
        // Tells nobody, so that the thread ends with those that do.
        let source = mac.clone();
        let (mac, done) = (mac.telling(tell), Log::default());
        let noting = done.clone();
        std::thread::spawn(move || {
            for did in told {
                let number = window_of(&did).unwrap_or(macremote_host::synthetic::DISPLAY);
                let pictures = source.with(|world| world.source(number).pictures);
                noting.note(Done { did, pictures });
            }
        });
        let desk = desk.then(|| Desk::new(mac.clone()));
        Machine {
            mac,
            done,
            drawn: Arc::default(),
            fits: Arc::new(Mutex::new(|size| size)),
            padding: Arc::default(),
            desk,
        }
    }

    /// As `capture::content::with_a_display` does: a display that was asked to
    /// wake takes a moment.
    fn wait_for_the_display(&self) {
        let deadline = Instant::now() + DISPLAY_WAIT;
        while !self.mac.display_awake() && Instant::now() < deadline {
            std::thread::sleep(DISPLAY_LOOK);
        }
    }

    /// The picture with this mark; `None` if nobody here drew it.
    pub fn drawn(&self, mark: Mark) -> Option<Drawn> {
        self.drawn.lock().unwrap().get(&(mark.source, mark.run, mark.count)).copied()
    }
}

pub fn window_of(did: &Did) -> Option<u32> {
    match did {
        Did::Desktop(_) | Did::DesktopLetGo => None,
        Did::Window(window, _) | Did::WindowLetGo(window) | Did::FocusGained(window) | Did::Resize(window, _) => {
            Some(*window)
        }
    }
}

/// Everything but the pictures and a window's hands is as the made-up Mac has it.
impl Stage for Machine {
    fn display_size(&self) -> Option<(u32, u32)> {
        self.mac.display_size()
    }
    fn display_id(&self) -> u32 {
        self.mac.display_id()
    }
    fn display_awake(&self) -> bool {
        self.mac.display_awake()
    }
    fn is_locked(&self) -> bool {
        self.mac.is_locked()
    }
    fn lock_screen(&self) -> bool {
        self.mac.lock_screen()
    }
    fn declare_activity(&self) {
        self.mac.declare_activity();
    }
    fn keep_awake(&self, what: StaysAwake) -> Box<dyn Send> {
        self.mac.keep_awake(what)
    }
    fn find(&self, subject: &Subject) -> Result<Box<dyn Found>, Problem> {
        if *subject == Subject::Display {
            self.wait_for_the_display();
        }
        let found = self.mac.find(subject)?;
        Ok(Box::new(Noting { found, drawn: self.drawn.clone() }))
    }
    fn encoder(&self, settings: EncoderSettings, sink: EncodedSink) -> Arc<dyn Encode> {
        let padding = self.padding.clone();
        let padded: EncodedSink = Arc::new(move |mut frame| {
            pad(&mut frame.data, padding.load(SeqCst));
            sink(frame);
        });
        self.mac.encoder(settings, padded)
    }
    fn windows(&self) -> Vec<Listed> {
        self.mac.windows()
    }
    fn look_at(&self, window: &Identity) -> Seen {
        self.mac.look_at(window)
    }
    fn icon(&self, window: &Identity) -> Option<Vec<u8>> {
        self.mac.icon(window)
    }
    fn desktop_hands(&self) -> Box<dyn DesktopHands> {
        self.mac.desktop_hands()
    }
    fn window_hands(&self, window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> Box<dyn WindowHands> {
        match &self.desk {
            Some(desk) => desk.hands(window, geometry, reports),
            None => Box::new(Fitting(self.mac.window_hands(window, geometry, reports), self.fits.clone())),
        }
    }
    fn pasteboard(&self) -> Option<String> {
        self.mac.pasteboard()
    }
}

/// Adds a unit of filler data, which every decoder passes over.
fn pad(frame: &mut Vec<u8>, bytes: usize) {
    const FILLER: [u8; 2] = [38 << 1, 1];
    if bytes > 0 {
        frame.extend((bytes as u32 + 3).to_be_bytes());
        frame.extend(FILLER);
        frame.resize(frame.len() + bytes, 0xFF);
        frame.push(0x80);
    }
}

struct Noting {
    found: Box<dyn Found>,
    drawn: Drawings,
}

impl Found for Noting {
    fn surface(&self) -> Surface {
        self.found.surface()
    }
    fn start(self: Box<Self>, config: CaptureConfig, sink: PictureSink) -> Result<Box<dyn Captured>, Problem> {
        let drawn = self.drawn;
        let noting: PictureSink = Box::new(move |shot: &Shot| {
            let at = Instant::now();
            let mark = pictures::read(shot.image).expect("every picture here has a mark");
            let pixels = (CVPixelBufferGetWidth(shot.image) as u32, CVPixelBufferGetHeight(shot.image) as u32);
            let picture = Drawn { at, pixels, content: shot.content };
            drawn.lock().unwrap().insert((mark.source, mark.run, mark.count), picture);
            sink(shot);
        });
        self.found.start(config, noting)
    }
}

/// An app that makes something of its own of the size it is asked for.
struct Fitting(Box<dyn WindowHands>, Arc<Mutex<Fit>>);

impl WindowHands for Fitting {
    fn act(&mut self, input: WindowInput) {
        self.0.act(input);
    }
    fn let_go(&mut self) {
        self.0.let_go();
    }
    fn focus_gained(&mut self) {
        self.0.focus_gained();
    }
    fn resize(&mut self, request: u32, points: Size) {
        let fit = *self.1.lock().unwrap();
        self.0.resize(request, fit(points));
    }
    fn look(&mut self) {
        self.0.look();
    }
    fn menus(&mut self, request: u32) {
        self.0.menus(request);
    }
    fn press_menu(&mut self, request: u32, path: &[u16], title: &str) {
        self.0.press_menu(request, path, title);
    }
}
