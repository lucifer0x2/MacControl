//! The decoder thread: feeds the video sink in the order the receiving
//! threads hand pictures over, and tells the host what became of them. It
//! outlives the connections, and what it says about a picture goes to the host
//! that sent it or to nobody: the next host numbers its frames from 0 as well.

mod queue;

use super::Link;
use crate::display::{FrameSink, ShowError};
use macremote_proto::Message;
use queue::Next;
pub(super) use queue::Work;
pub(super) use queue::{Config, DecodeQueue, Picture};
use std::time::{Duration, Instant};

const KEYFRAME_REQUEST_GAP: Duration = Duration::from_millis(500);
/// Longer when the decoder is only behind: a key frame is work for it too.
const SKIP_REQUEST_GAP: Duration = Duration::from_secs(2);

impl Link {
    /// Without a `sink` the video is received and measured but not shown.
    pub(super) fn decode_forever(&self, mut sink: Option<Box<dyn FrameSink>>) {
        let mut last_request: Option<Instant> = None;
        loop {
            let Next { host, picture, skipped, behind } = match self.decoding.next() {
                Work::Decode(next) => next,
                Work::Clear => {
                    if let Some(sink) = &mut sink {
                        sink.clear();
                    }
                    continue;
                }
            };
            if host.strong_count() == 0 {
                continue;
            }
            let Picture { config, capture_us, keyframe, data, confirm, .. } = picture;
            let configured = match (&config, &mut sink) {
                (Some(config), Some(sink)) => sink.configure(&config.parameter_sets).is_ok(),
                _ => true,
            };
            let shown = sink.as_mut().map_or(Ok(()), |sink| sink.show(&data, capture_us));
            // Only now: holding on to it while the sink works would hold up
            // the end of the connection.
            let Some(host) = host.upgrade().filter(|host| host.is_open()) else { continue };
            let mut live = self.live.lock().unwrap();
            if let Some(config) = config.filter(|_| configured) {
                live.size = Some((config.width, config.height));
            }
            if skipped > 0 {
                live.tracker.on_losses(skipped, 0);
            }
            let failed = match shown {
                Ok(()) => {
                    live.on_shown();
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
                    live.undecodable += 1;
                    true
                }
            };
            drop(live);
            let gap = if failed { KEYFRAME_REQUEST_GAP } else { SKIP_REQUEST_GAP };
            if (failed || behind) && last_request.is_none_or(|t| t.elapsed() >= gap) {
                last_request = Some(Instant::now());
                host.send(&Message::RequestKeyframe);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::connect;
    use super::*;
    use macremote_proto::PROTOCOL_VERSION;
    use std::sync::mpsc::{self, Receiver, Sender};

    const CLEARED: u64 = u64::MAX;
    const SOON: Duration = Duration::from_secs(5);

    /// Says when it is given a picture and takes as long as it is told to.
    struct SlowSink {
        given: Sender<u64>,
        go_on: Receiver<()>,
    }

    impl FrameSink for SlowSink {
        fn clear(&mut self) {
            self.given.send(CLEARED).unwrap();
        }
        fn configure(&mut self, _: &[Vec<u8>]) -> Result<(), ShowError> {
            Ok(())
        }
        fn show(&mut self, _: &[u8], capture_us: u64) -> Result<(), ShowError> {
            self.given.send(capture_us).unwrap();
            self.go_on.recv().unwrap();
            Ok(())
        }
    }

    fn picture(number: u32) -> Picture {
        let config = Some(Config { width: number, height: 1, parameter_sets: vec![] });
        let (capture_us, confirm) = (number as u64, Some(number));
        Picture { number, config, capture_us, keyframe: true, restarts: true, data: vec![], confirm }
    }

    #[test]
    fn what_one_host_sent_is_neither_shown_nor_confirmed_to_the_next() {
        let link = Link::new();
        let ((given, shown), (go, go_on)) = (mpsc::channel(), mpsc::channel());
        let decoder = link.clone();
        std::thread::spawn(move || decoder.decode_forever(Some(Box::new(SlowSink { given, go_on }))));

        let _first = connect(&link, PROTOCOL_VERSION);
        link.decoding.push(picture(7));
        link.decoding.push(picture(8));
        assert_eq!(shown.recv(), Ok(7));
        // The next host is there before the decoder is done with the picture.
        let second = connect(&link, PROTOCOL_VERSION);
        link.decoding.push(picture(1));
        go.send(()).unwrap();
        assert_eq!(shown.recv(), Ok(1), "the eighth went with its connection");
        go.send(()).unwrap();
        assert_eq!(second.next_message(), Message::Confirm { frame: 1 });
        let live = link.live.lock().unwrap();
        assert_eq!((live.size, live.decoded), (Some((1, 1)), 1));
    }

    #[test]
    fn a_pause_takes_the_picture_away_also_one_that_is_just_being_decoded() {
        let link = Link::new();
        let ((given, shown), (go, go_on)) = (mpsc::channel(), mpsc::channel());
        let decoder = link.clone();
        std::thread::spawn(move || decoder.decode_forever(Some(Box::new(SlowSink { given, go_on }))));

        let sent = connect(&link, PROTOCOL_VERSION);
        link.decoding.push(picture(0));
        link.decoding.push(picture(1));
        assert_eq!(shown.recv_timeout(SOON), Ok(0));
        link.decoding.pause();
        link.decoding.push(picture(2));
        go.send(()).unwrap();
        assert_eq!(shown.recv_timeout(SOON), Ok(CLEARED), "after the picture, so that it does not stay");
        let host = link.outbox.lock().unwrap().clone().unwrap();
        link.decoding.resume(&host, 3);
        link.decoding.push(picture(2));
        link.decoding.push(picture(3));
        assert_eq!(shown.recv_timeout(SOON), Ok(3), "neither the first two nor the one that came late");
        go.send(()).unwrap();
        drop(sent);
    }
}
