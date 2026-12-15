//! What a user of the viewer sees in one place: a sink for a view that decodes
//! every frame and notes which picture it was. This is what most tests look at.

use super::decoder::Decoder;
use super::log::Log;
use super::machine::{Drawn, Machine};
use macremote_host::synthetic::pictures::Mark;
use macremote_proto::{ViewKey, WindowState};
use macremote_viewer::display::{FrameSink, ShowError};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct Picture {
    /// `None` in a session without views, which does not say.
    pub key: Option<ViewKey>,
    pub number: u32,
    pub mark: Mark,
    pub size: (u32, u32),
    /// It brought a format.
    pub keyframe: bool,
    pub at: Instant,
}

#[derive(Debug, Clone)]
pub enum Seen {
    Picture(Picture),
    /// The picture was taken away.
    Cleared,
    /// A frame that could not be decoded, and why.
    Failed(String),
}

/// Clones are the same screen.
#[derive(Clone, Default)]
pub struct Screen {
    pub seen: Log<Seen>,
    /// While this is locked no picture is shown, and whoever wants to show one
    /// waits.
    pub stuck: Arc<Mutex<()>>,
    /// The next picture cannot be shown, whatever is wrong.
    pub refuses_one: Arc<AtomicBool>,
    /// Every picture takes this long.
    pub slow: Arc<Mutex<Duration>>,
}

impl Screen {
    /// What the link is given to show a view on it.
    pub fn sink(&self, decoder: Box<dyn Decoder>) -> Box<dyn FrameSink> {
        Box::new(Sink { screen: self.clone(), decoder, label: None, keyframe: false, refusing: false })
    }

    pub fn pictures(&self) -> Vec<Picture> {
        self.seen.with(|seen| pictures(seen).copied().collect())
    }

    pub fn latest(&self) -> Option<Picture> {
        self.seen.with(|seen| if let Some(Seen::Picture(picture)) = last_change(seen) { Some(*picture) } else { None })
    }

    /// Waits for so many pictures from now on, and returns them.
    pub fn more(&self, count: usize) -> Vec<Picture> {
        let before = self.seen.len();
        self.since(before, count)
    }

    /// Waits for so many pictures after the first `before` entries.
    pub fn since(&self, before: usize, count: usize) -> Vec<Picture> {
        self.seen.wait(&format!("{count} more pictures"), |seen| {
            let new: Vec<Picture> = pictures(&seen[before..]).copied().collect();
            (new.len() >= count).then_some(new)
        })
    }

    /// Waits for the first picture of a later generation than `key`, or of any.
    pub fn first_after(&self, key: Option<ViewKey>) -> Picture {
        self.seen.wait(&format!("a picture after {key:?}"), |seen| {
            let later = |picture: &&Picture| picture.key.map(|key| key.generation) > key.map(|key| key.generation);
            pictures(seen).find(later).copied()
        })
    }

    /// Whether nothing is shown now.
    pub fn is_clear(&self) -> bool {
        self.latest().is_none()
    }

    /// Checks everything that was ever shown here: that it is of this source, in
    /// the size and shape it was drawn in, in order, with nothing late.
    pub fn audit(&self, source: u32, machine: &Machine, states: &[(ViewKey, WindowState)]) {
        let seen = self.seen.all();
        // Only of sessions with views: the others do not say whose a picture is.
        let mut before: Option<Picture> = None;
        let mut over: Option<ViewKey> = None;
        for entry in &seen {
            let picture = match entry {
                Seen::Picture(picture) => picture,
                Seen::Cleared => {
                    over = before.and_then(|before| before.key);
                    continue;
                }
                Seen::Failed(..) => continue,
            };
            let drawn = check_picture(picture, source, machine);
            check_geometry(picture, &drawn, states);
            if picture.key.is_none() {
                continue;
            }
            assert!(picture.key > over, "{picture:?} was shown although its view {over:?} was over");
            if let Some(before) = before.replace(*picture) {
                check_order(&before, picture);
            }
        }
        let failed = seen.iter().filter_map(|entry| if let Seen::Failed(why) = entry { Some(why) } else { None });
        let failed: Vec<&String> = failed.collect();
        assert!(failed.is_empty(), "frames that could not be decoded: {failed:?}");
    }
}

fn pictures(seen: &[Seen]) -> impl Iterator<Item = &Picture> {
    seen.iter().filter_map(|entry| if let Seen::Picture(picture) = entry { Some(picture) } else { None })
}

fn last_change(seen: &[Seen]) -> Option<&Seen> {
    seen.iter().rev().find(|entry| !matches!(entry, Seen::Failed(..)))
}

fn check_picture(picture: &Picture, source: u32, machine: &Machine) -> Drawn {
    assert_eq!(u32::from(picture.mark.source), source, "a picture of something else: {picture:?}");
    let drawn = machine.drawn(picture.mark).unwrap_or_else(|| panic!("nobody drew {picture:?}"));
    assert_eq!(picture.size, drawn.pixels, "{picture:?} is not as it was drawn: {drawn:?}");
    assert!(drawn.is_filled(), "{picture:?} is stretched or padded: {drawn:?}");
    drawn
}

/// The picture shows the window in the size that the host has reported for it.
fn check_geometry(picture: &Picture, drawn: &Drawn, states: &[(ViewKey, WindowState)]) {
    let of_it =
        |(key, state): &&(ViewKey, WindowState)| Some(*key) == picture.key && state.first_frame <= picture.number;
    let (Some((_, state)), Some((width, height))) = (states.iter().rev().find(of_it), drawn.points()) else { return };
    let is = |drawn: f64, told: u32| (drawn - f64::from(told)).abs() <= 1.0;
    assert!(is(width, state.points.width()) && is(height, state.points.height()), "{picture:?} is not {state:?}");
}

fn check_order(before: &Picture, picture: &Picture) {
    assert!(before.key <= picture.key, "an older generation after a newer one: {before:?}, {picture:?}");
    if before.key == picture.key {
        assert!(before.number < picture.number, "out of order: {before:?}, {picture:?}");
        // The same picture may be encoded once more, when a key frame is wanted.
        assert!(before.mark.count <= picture.mark.count, "back in time: {before:?}, {picture:?}");
    } else {
        assert!(picture.keyframe, "a generation does not begin with a key frame: {picture:?}");
        assert!(before.mark.count < picture.mark.count, "an old picture in a new generation: {picture:?}");
    }
}

struct Sink {
    screen: Screen,
    decoder: Box<dyn Decoder>,
    label: Option<(ViewKey, u32)>,
    keyframe: bool,
    /// Since a picture was refused: nothing decodes before the next key frame.
    refusing: bool,
}

impl FrameSink for Sink {
    fn configure(&mut self, parameter_sets: &[Vec<u8>]) -> Result<(), ShowError> {
        (self.keyframe, self.refusing) = (true, false);
        self.decoder.configure(parameter_sets)
    }

    fn announce(&mut self, key: ViewKey, number: u32) {
        self.label = Some((key, number));
    }

    fn show(&mut self, data: &[u8], _capture_us: u64) -> Result<(), ShowError> {
        drop(self.screen.stuck.lock().unwrap());
        let slow = *self.screen.slow.lock().unwrap();
        if !slow.is_zero() {
            std::thread::sleep(slow);
        }
        let (key, number) = self.label.take().map_or((None, 0), |(key, number)| (Some(key), number));
        let keyframe = std::mem::take(&mut self.keyframe);
        if self.screen.refuses_one.swap(false, SeqCst) {
            self.refusing = true;
            return Err(ShowError::RendererFailed);
        }
        if self.refusing {
            return Err(ShowError::NoFormat);
        }
        let decoded = self.decoder.decode(data);
        self.screen.seen.note(match decoded {
            Ok((mark, size)) => {
                let at = Instant::now();
                Seen::Picture(Picture { key, number, mark, size, keyframe, at })
            }
            Err(error) => Seen::Failed(format!("frame {number} of {key:?}: {error:?}")),
        });
        decoded.map(|_| ())
    }

    fn clear(&mut self) {
        self.decoder.forget();
        self.screen.seen.note(Seen::Cleared);
    }
}
