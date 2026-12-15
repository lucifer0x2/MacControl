//! The decoder thread of a view: feeds the video sink in the order the receiving
//! threads hand pictures over, and tells the host what became of them. It
//! outlives the connections, and what it says about a picture goes to the host
//! that sent it or to nobody: the next host numbers its frames from 0 as well,
//! and so does the next generation of a view.

mod queue;

use super::outbox::Outbox;
use super::view::View;
use crate::display::{FrameSink, ShowError};
use macremote_proto::Message;
use queue::Next;
pub(super) use queue::Work;
pub(super) use queue::{Config, DecodeQueue, Picture};
use std::time::{Duration, Instant};

const KEYFRAME_REQUEST_GAP: Duration = Duration::from_millis(500);
/// Longer when the decoder is only behind: a key frame is work for it too.
const SKIP_REQUEST_GAP: Duration = Duration::from_secs(2);

/// When a key frame was asked for last.
#[derive(Default)]
struct Requests(Option<Instant>);

impl Requests {
    fn keyframe(&mut self, host: &Outbox, gap: Duration) {
        if self.0.is_none_or(|last| last.elapsed() >= gap) {
            self.0 = Some(Instant::now());
            host.send(&Message::RequestKeyframe);
        }
    }
}

impl View {
    /// Runs until the view is closed, which Desktop never is. Without a `sink`
    /// the video is received and measured but not shown.
    pub(super) fn decode_forever(&self, mut sink: Option<Box<dyn FrameSink>>) {
        let mut requests = Requests::default();
        // A picture of a view was not shown: up to the next that restarts, what
        // comes builds on it. A session without views never had this.
        let mut broken = false;
        loop {
            let Next { host, view, picture, skipped, behind } = match self.decoding.next() {
                Work::Decode(next) => next,
                Work::Clear => {
                    if let Some(sink) = &mut sink {
                        sink.clear();
                    }
                    continue;
                }
                Work::End => return,
            };
            if host.strong_count() == 0 {
                continue;
            }
            if broken && !picture.restarts {
                if let Some(host) = host.upgrade().filter(|host| host.is_open()) {
                    self.figures.lock().unwrap().tracker.on_losses(skipped + 1, 0);
                    requests.keyframe(&host, KEYFRAME_REQUEST_GAP);
                }
                continue;
            }
            let configured = match (&picture.config, &mut sink) {
                (Some(config), Some(sink)) => sink.configure(&config.parameter_sets).is_ok(),
                _ => true,
            };
            let shown = sink.as_mut().map_or(Ok(()), |sink| {
                if let Some(view) = view {
                    sink.announce(view, picture.number);
                }
                sink.show(&picture.data, picture.capture_us)
            });
            broken = view.is_some() && shown.is_err();
            // Only now: holding on to it while the sink works would hold up
            // the end of the connection.
            let Some(host) = host.upgrade().filter(|host| host.is_open()) else { continue };
            let Picture { config, capture_us, keyframe, confirm, .. } = picture;
            let mut figures = self.figures.lock().unwrap();
            // A window can be late to say that it took the format.
            if let Some(config) = config.filter(|_| configured || shown.is_ok()) {
                figures.size = Some((config.width, config.height));
            }
            if skipped > 0 {
                figures.tracker.on_losses(skipped, 0);
            }
            let failed = match shown {
                Ok(()) => {
                    figures.on_shown();
                    // Only now may the host build a recovery frame on this one.
                    if let Some(frame) = confirm {
                        host.send(&Message::Confirm { frame });
                    }
                    false
                }
                // A frame from before the first configuration; the host
                // sends a configuration with every keyframe.
                Err(ShowError::NoFormat) => !keyframe || !configured,
                Err(error) => {
                    eprintln!("frame captured at {capture_us} us could not be decoded: {error:?}");
                    figures.undecodable += 1;
                    true
                }
            };
            drop(figures);
            if failed || behind {
                requests.keyframe(&host, if failed { KEYFRAME_REQUEST_GAP } else { SKIP_REQUEST_GAP });
            }
        }
    }
}

#[cfg(test)]
mod tests;
