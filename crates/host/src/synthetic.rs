//! A Mac that is made up: a display and windows whose pictures are drawn here,
//! a lock screen that is a switch, and hands that only note what they are told.
//! With it `session::run_on` runs for real, over real QUIC (see the feature
//! `loopback` of `macremote-transport`) and with the real encoder if wanted.
//!
//! Nothing here touches this Mac's screen, its windows, its input or its
//! clipboard, as long as the pasteboard is given a name.

mod capture;
pub mod encoder;
pub mod pictures;
mod world;

use crate::stage::{
    CurrentGeometry, DesktopHands, Encode, EncodedSink, Encoder, EncoderSettings, Found, Identity, Listed, Points,
    Problem, Report, Reports, Seen, Stage, StaysAwake, Subject, WindowHands,
};
use crate::window::{Desktop as _, Mac};
use capture::Capturing;
use encoder::FakeEncoder;
use macremote_proto::{Control, InputEvent, MenuItem, MenuOutcome, Size, WindowInput};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
pub use world::{Window, World};

/// The source number of the display, in `World` and in the pictures' marks.
/// Windows have the numbers they were added with.
pub const DISPLAY: u32 = 0;

/// What the session had done on this Mac.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Did {
    Desktop(InputEvent),
    DesktopLetGo,
    Window(u32, WindowInput),
    WindowLetGo(u32),
    FocusGained(u32),
    Resize(u32, Size),
}

/// Clones are the same Mac.
#[derive(Clone)]
pub struct SyntheticMac {
    world: Arc<Mutex<World>>,
    pasteboard: String,
    /// Frames hold a mark instead of a picture, see `encoder`.
    fake_encoder: bool,
    did: Arc<Mutex<Vec<Did>>>,
    tell: Option<Sender<Did>>,
}

impl SyntheticMac {
    /// With the Mac's own encoder. `pasteboard` is the name of one that nobody
    /// else uses.
    pub fn new(display: (u32, u32), pasteboard: &str) -> SyntheticMac {
        SyntheticMac {
            world: Arc::new(Mutex::new(World::new(display))),
            pasteboard: pasteboard.into(),
            fake_encoder: false,
            did: Arc::default(),
            tell: None,
        }
    }

    pub fn with_fake_encoder(self) -> SyntheticMac {
        SyntheticMac { fake_encoder: true, ..self }
    }

    /// Everything that is done is also sent here.
    pub fn telling(self, tell: Sender<Did>) -> SyntheticMac {
        SyntheticMac { tell: Some(tell), ..self }
    }

    /// Looks at this Mac or changes something about it.
    pub fn with<T>(&self, what: impl FnOnce(&mut World) -> T) -> T {
        what(&mut self.world.lock().unwrap())
    }

    /// What was done so far, in order.
    pub fn did(&self) -> Vec<Did> {
        self.did.lock().unwrap().clone()
    }

    fn note(&self, did: Did) {
        self.did.lock().unwrap().push(did);
        if let Some(tell) = &self.tell {
            let _ = tell.send(did);
        }
    }

    fn identity(window: u32) -> Identity {
        let pid = std::process::id() as i32;
        let started = Mac::new().started(pid).expect("this process runs");
        Identity { window, pid, started }
    }
}

impl Stage for SyntheticMac {
    fn display_size(&self) -> Option<(u32, u32)> {
        self.with(|world| world.display_awake.then_some(world.display))
    }
    fn display_id(&self) -> u32 {
        self.with(|world| world.display_id)
    }
    fn display_awake(&self) -> bool {
        self.with(|world| world.display_awake)
    }
    fn is_locked(&self) -> bool {
        self.with(|world| world.locked)
    }
    fn lock_screen(&self) -> bool {
        self.with(|world| {
            world.locked |= world.can_lock;
            world.locked
        })
    }
    fn declare_activity(&self) {
        self.with(|world| world.woken += 1);
    }
    fn keep_awake(&self, _what: StaysAwake) -> Box<dyn Send> {
        Box::new(())
    }

    fn find(&self, subject: &Subject) -> Result<Box<dyn Found>, Problem> {
        let source = match subject {
            Subject::Display => DISPLAY,
            Subject::Window(window) => window.window,
        };
        let takes = self.with(|world| {
            world.finding += 1;
            world.most_finding = world.most_finding.max(world.finding);
            world.finding_takes
        });
        std::thread::sleep(takes);
        let surface = self.with(|world| {
            world.finding -= 1;
            world.surface(source)
        })?;
        Ok(Box::new(Capturing { world: self.world.clone(), source, surface }))
    }

    fn encoder(&self, settings: EncoderSettings, sink: EncodedSink) -> Arc<dyn Encode> {
        let fails = self.with(|world| world.encoders_fail);
        if self.fake_encoder || fails {
            return Arc::new(FakeEncoder::new(settings, fails, self.world.clone(), sink));
        }
        Arc::new(Encoder::new(settings.bitrate, settings.fps, settings.chroma_444, sink))
    }

    fn windows(&self) -> Vec<Listed> {
        self.with(|world| {
            world.lists += 1;
            let listed = world.windows.iter().filter(|(_, window)| window.on_screen && !window.full_screen);
            let listed = listed.map(|(number, window)| Listed {
                identity: SyntheticMac::identity(*number),
                app: "Synthetic".into(),
                title: window.title.clone().unwrap_or_else(|| format!("Window {number}")),
                size: window.points,
            });
            listed.collect()
        })
    }
    fn look_at(&self, window: &Identity) -> Seen {
        self.with(|world| match world.windows.get(&window.window) {
            None => Seen::Gone,
            Some(window) if window.on_screen => Seen::OnScreen(window.animated.unwrap_or(window.points)),
            Some(_) => Seen::OffScreen,
        })
    }
    fn is_full_screen(&self, window: &Identity) -> bool {
        self.with(|world| world.windows.get(&window.window).is_some_and(|window| window.full_screen))
    }
    fn icon(&self, window: &Identity) -> Option<Vec<u8>> {
        self.with(|world| world.windows.get(&window.window)?.icon.clone())
    }
    fn title(&self, window: &Identity) -> Option<String> {
        let number = window.window;
        self.with(|world| Some(world.windows.get(&number)?.title.clone().unwrap_or_else(|| format!("Window {number}"))))
    }

    fn desktop_hands(&self) -> Box<dyn DesktopHands> {
        Box::new(NotingDesktop(self.clone()))
    }
    fn window_hands(&self, window: Identity, geometry: Arc<CurrentGeometry>, reports: Reports) -> Box<dyn WindowHands> {
        reports(Report::Control(Control::Allowed));
        Box::new(NotingWindow { mac: self.clone(), window: window.window, _geometry: geometry, reports })
    }

    fn pasteboard(&self) -> Option<String> {
        Some(self.pasteboard.clone())
    }
}

struct NotingDesktop(SyntheticMac);

impl DesktopHands for NotingDesktop {
    fn act(&mut self, event: InputEvent) {
        self.0.note(Did::Desktop(event));
    }
    fn let_go(&mut self) {
        self.0.note(Did::DesktopLetGo);
    }
}

struct NotingWindow {
    mac: SyntheticMac,
    window: u32,
    _geometry: Arc<CurrentGeometry>,
    reports: Reports,
}

impl WindowHands for NotingWindow {
    fn act(&mut self, input: WindowInput) {
        self.mac.note(Did::Window(self.window, input));
    }
    fn let_go(&mut self) {
        self.mac.note(Did::WindowLetGo(self.window));
    }
    fn focus_gained(&mut self) {
        self.mac.note(Did::FocusGained(self.window));
    }
    /// The window takes the size that is asked for, unless it is `rigid`.
    fn resize(&mut self, request: u32, points: Size) {
        let takes = self.mac.with(|world| {
            if let Some(window) = world.windows.get_mut(&self.window).filter(|window| !window.rigid) {
                window.points = Points { width: points.width().into(), height: points.height().into() };
            }
            world.resizing_takes
        });
        std::thread::sleep(takes);
        self.mac.note(Did::Resize(self.window, points));
        (self.reports)(Report::Resized { request });
    }
    fn menus(&mut self, request: u32) {
        let menus = self.mac.with(|world| world.menus.clone());
        (self.reports)(Report::Menus { request, menus });
    }
    /// What is enabled and has the title can be chosen.
    fn press_menu(&mut self, request: u32, path: &[u16], title: &str) {
        let outcome = self.mac.with(|world| {
            let item = MenuItem::at(&world.menus, path).filter(|item| item.items.is_empty() && item.enabled);
            if !item.is_some_and(|item| item.title.as_str() == title) {
                return MenuOutcome::Changed;
            }
            world.chosen.push((self.window, path.to_vec()));
            MenuOutcome::Done
        });
        (self.reports)(Report::MenuPressed { request, outcome });
    }
}
