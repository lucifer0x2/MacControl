//! One picture on its way from the network to the screen, with what belongs to
//! it alone: what waits for its decoder, its figures and the resolution it may
//! have. Desktop is one for as long as the link exists, a window for as long as
//! it is open. Each has a decoder thread, so that a slow one holds up no other.

use super::decode::{Config, DecodeQueue, Picture};
use super::figures::Figures;
use super::outbox::Outbox;
use macremote_proto::video::{self, Frame, FrameKind};
use macremote_proto::{MaxRes, Message, ViewKey};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// `Message::MaxResolution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Ceiling {
    pub cap: MaxRes,
    pub view_width: u16,
    pub view_height: u16,
}

impl Ceiling {
    pub fn message(self) -> Message {
        let Ceiling { cap, view_width, view_height } = self;
        Message::MaxResolution { cap, view_width, view_height }
    }
}

#[derive(Default)]
pub(super) struct View {
    pub decoding: DecodeQueue,
    pub figures: Mutex<Figures>,
    /// Said again at every start.
    ceiling: Mutex<Ceiling>,
}

impl View {
    /// Takes the pictures of the view that `line` is for.
    pub fn start(&self, line: &Arc<Outbox>, what: &'static str) {
        self.figures.lock().unwrap().start_afresh(what);
        self.decoding.open(line);
    }

    /// The picture goes at once, and nothing that comes late is shown.
    pub fn stop(&self) {
        self.decoding.pause();
        self.figures.lock().unwrap().stop();
    }

    pub fn ceiling(&self) -> Ceiling {
        *self.ceiling.lock().unwrap()
    }

    /// Returns whether it was another one before.
    pub fn set_ceiling(&self, ceiling: Ceiling) -> bool {
        std::mem::replace(&mut *self.ceiling.lock().unwrap(), ceiling) != ceiling
    }

    /// A frame that came as datagrams or on a stream of its own. `key` is whose
    /// it is, in a session with views.
    pub fn pass_on(&self, key: Option<ViewKey>, frame: Frame, epoch: Instant) {
        let Frame { info, body, .. } = frame;
        self.arrived(info.capture_us, epoch, body.len());
        let keyframe = info.kind == FrameKind::Key;
        let (config, data) = if keyframe {
            // A key frame that does not read as one is dropped; the decoder
            // then asks for another when the next frame fails.
            let Ok((Message::VideoConfig { width, height, parameter_sets, .. }, access_unit)) =
                video::split_key_body(&body)
            else {
                return;
            };
            (Some(Config { width, height, parameter_sets }), access_unit.to_vec())
        } else {
            (None, body)
        };
        let picture = Picture {
            number: info.number,
            config,
            capture_us: info.capture_us,
            keyframe,
            restarts: info.kind != FrameKind::Delta,
            data,
            confirm: info.confirm.then_some(info.number),
        };
        self.decoding.push(key, picture);
    }

    pub fn arrived(&self, capture_us: u64, epoch: Instant, bytes: usize) {
        let arrival_us = epoch.elapsed().as_micros() as u64;
        self.figures.lock().unwrap().tracker.on_frame(capture_us, arrival_us, bytes);
    }
}
