//! Video as datagrams in a session with views: the counterpart of
//! `Link::read_datagrams`, with an assembler for each view.

use super::{Link, Receiving, Running};
use crate::net::receive::{POLL_EVERY, ROUND_TRIP_EVERY, TRACE_VARIABLE};
use macremote_proto::video::{self, Assembler, Event, Timing};
use macremote_proto::{Message, ViewKey};
use macremote_transport::Datagrams;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

struct Assembling {
    assembler: Assembler,
    to: Receiving,
    /// A datagram of it has come.
    heard: bool,
}

impl Assembling {
    fn new(to: &Receiving, round_trip_ms: Option<u64>) -> Assembling {
        let mut assembler = Assembler::new(Timing::default());
        if let Some(round_trip_ms) = round_trip_ms {
            assembler.set_round_trip(round_trip_ms);
        }
        Assembling { assembler, to: to.clone(), heard: false }
    }
}

impl Link {
    /// Puts frames back together from datagrams until the connection ends.
    pub(in crate::net) fn read_view_datagrams(&self, datagrams: Datagrams, epoch: Instant) {
        let mut running = Running::default();
        let mut views: BTreeMap<ViewKey, Assembling> = BTreeMap::new();
        let trace = std::env::var_os(TRACE_VARIABLE).is_some();
        let mut round_trip_read: Option<Instant> = None;
        let now = || epoch.elapsed().as_millis() as u64;
        loop {
            if round_trip_read.is_none_or(|at| at.elapsed() >= ROUND_TRIP_EVERY) {
                round_trip_read = Some(Instant::now());
                if let Some(round_trip_ms) = self.round_trip_ms() {
                    views.values_mut().for_each(|view| view.assembler.set_round_trip(round_trip_ms));
                }
            }
            let busy = views.values().any(|view| view.assembler.waiting());
            let Ok(received) = datagrams.receive(if busy { POLL_EVERY } else { ROUND_TRIP_EVERY }) else { return };
            // Before the datagram is used: it may be the first of a new view.
            if self.look_at_views(&mut running) {
                views.retain(|key, _| running.views.contains_key(key));
                // From when the host captures it, the first frame may be late.
                for (key, to) in running.views.iter().filter(|(_, to)| to.started) {
                    views.entry(*key).or_insert_with(|| Assembling::new(to, self.round_trip_ms()));
                }
            }
            if self.video_elsewhere.load(Relaxed) {
                // Asked here, the host would take it to be about that video.
                views.retain(|_, view| view.heard);
            }
            let datagram = received.as_deref().and_then(|datagram| ViewKey::split_prefix(datagram).ok());
            if let Some((key, Ok(fragment))) = datagram.map(|(key, rest)| (key, video::parse(rest))) {
                if let Some(to) = running.views.get(&key) {
                    let view = views.entry(key).or_insert_with(|| Assembling::new(to, self.round_trip_ms()));
                    view.heard = true;
                    view.assembler.on_fragment(now(), &fragment);
                }
            }
            for (key, view) in &mut views {
                view.poll(*key, now(), epoch, trace);
            }
        }
    }
}

impl Assembling {
    fn poll(&mut self, key: ViewKey, now_ms: u64, epoch: Instant, trace: bool) {
        for event in self.assembler.poll(now_ms) {
            match event {
                Event::Frame(frame) => self.to.view.pass_on(Some(key), frame, epoch),
                Event::Resend { frame, fragments } => self.to.line.send(&Message::Resend { frame, fragments }),
                Event::Recover { from } => {
                    if trace {
                        let state = self.assembler.describe(now_ms);
                        eprintln!("{now_ms} ms: view {key}: asking to recover from {from}; {state}");
                    }
                    self.to.line.send(&Message::Recover { from });
                }
            }
        }
        let (lost, repaired) = self.assembler.take_counts();
        if lost + repaired > 0 {
            self.to.view.figures.lock().unwrap().tracker.on_losses(lost, repaired);
        }
    }
}
