//! One frame stream on its way in.

use crate::video::header::{StreamHeader, STREAM_HEADER_LEN};
use crate::video::FrameKind;

/// No frame is this large; a header that says so is not one of ours.
const MAX_BODY_LEN: u32 = 64 * 1024 * 1024;

pub(super) struct Slot {
    /// When the viewer learned that this stream exists.
    pub opened_ms: u64,
    /// Header and frame bytes, as far as they have arrived.
    bytes: Vec<u8>,
    pub header: Option<StreamHeader>,
    /// Nothing more comes on the stream: it ended or the host abandoned it.
    over: bool,
    /// The frame will never be whole: the host abandoned its stream, or what
    /// arrived does not read as a frame.
    pub dead: bool,
}

impl Slot {
    pub fn new(now_ms: u64) -> Slot {
        Slot { opened_ms: now_ms, bytes: Vec::new(), header: None, over: false, dead: false }
    }

    /// More of the stream. Returns the header when this made it known.
    pub fn add(&mut self, data: &[u8]) -> Option<StreamHeader> {
        if self.dead || self.over {
            return None;
        }
        self.bytes.extend_from_slice(data);
        let known_before = self.header.is_some();
        if !known_before && self.bytes.len() >= STREAM_HEADER_LEN {
            match StreamHeader::parse(&self.bytes) {
                Ok(header) if header.body_len <= MAX_BODY_LEN => self.header = Some(header),
                _ => self.dead = true,
            }
        }
        if self.header.is_some_and(|header| self.received() > header.body_len as usize) {
            self.dead = true;
        }
        self.header.filter(|_| !known_before && !self.dead)
    }

    /// The stream ended. A frame that is not all there by then never will be.
    pub fn end(&mut self) {
        self.over = true;
        if self.header.is_none_or(|header| self.received() != header.body_len as usize) {
            self.dead = true;
        }
    }

    /// The host abandoned the stream.
    pub fn reset(&mut self) {
        self.dead |= !self.over;
        self.over = true;
    }

    /// Bytes of the frame itself that have arrived.
    pub fn received(&self) -> usize {
        self.bytes.len().saturating_sub(STREAM_HEADER_LEN)
    }

    pub fn complete(&self) -> bool {
        self.over && !self.dead
    }

    /// The stream may still bring data, which nobody wants.
    pub fn worth_stopping(&self) -> bool {
        !self.over
    }

    /// A key or recovery frame that can still become whole.
    pub fn restarts(&self) -> bool {
        !self.dead && self.header.is_some_and(|header| header.info.kind != FrameKind::Delta)
    }

    pub fn bytes(&self) -> usize {
        self.bytes.len()
    }

    /// The frame's bytes. Only for a complete frame.
    pub fn into_body(mut self) -> Vec<u8> {
        self.bytes.split_off(STREAM_HEADER_LEN.min(self.bytes.len()))
    }

    /// For traces.
    pub fn describe(&self, now_ms: u64) -> String {
        let age = now_ms.saturating_sub(self.opened_ms);
        let state = if self.dead { " dead" } else { "" };
        match &self.header {
            Some(h) => format!(
                "frame {} {:?} {}/{} bytes age {age} ms{state}",
                h.info.number,
                h.info.kind,
                self.received(),
                h.body_len
            ),
            None => format!("no header yet, age {age} ms{state}"),
        }
    }
}
