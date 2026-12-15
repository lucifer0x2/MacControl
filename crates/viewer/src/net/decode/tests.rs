use super::super::outbox::{Outbox, Way};
use super::super::tests::connect;
use super::super::Link;
use super::*;
use macremote_proto::{ViewKey, PROTOCOL_VERSION};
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
    std::thread::spawn(move || decoder.desktop.decode_forever(Some(Box::new(SlowSink { given, go_on }))));

    let _first = connect(&link, PROTOCOL_VERSION);
    link.desktop.decoding.push(None, picture(7));
    link.desktop.decoding.push(None, picture(8));
    assert_eq!(shown.recv(), Ok(7));
    // The next host is there before the decoder is done with the picture.
    let second = connect(&link, PROTOCOL_VERSION);
    link.desktop.decoding.push(None, picture(1));
    go.send(()).unwrap();
    assert_eq!(shown.recv(), Ok(1), "the eighth went with its connection");
    go.send(()).unwrap();
    assert_eq!(second.next_message(), Message::Confirm { frame: 1 });
    let figures = link.desktop.figures.lock().unwrap();
    assert_eq!((figures.size, figures.decoded), (Some((1, 1)), 1));
}

#[test]
fn a_pause_takes_the_picture_away_also_one_that_is_just_being_decoded() {
    let link = Link::new();
    let ((given, shown), (go, go_on)) = (mpsc::channel(), mpsc::channel());
    let decoder = link.clone();
    std::thread::spawn(move || decoder.desktop.decode_forever(Some(Box::new(SlowSink { given, go_on }))));

    let sent = connect(&link, PROTOCOL_VERSION);
    link.desktop.decoding.push(None, picture(0));
    link.desktop.decoding.push(None, picture(1));
    assert_eq!(shown.recv_timeout(SOON), Ok(0));
    link.desktop.decoding.pause();
    link.desktop.decoding.push(None, picture(2));
    go.send(()).unwrap();
    assert_eq!(shown.recv_timeout(SOON), Ok(CLEARED), "after the picture, so that it does not stay");
    let host = link.outbox.lock().unwrap().clone().unwrap();
    link.desktop.decoding.resume(&host, 3);
    link.desktop.decoding.push(None, picture(2));
    link.desktop.decoding.push(None, picture(3));
    assert_eq!(shown.recv_timeout(SOON), Ok(3), "neither the first two nor the one that came late");
    go.send(()).unwrap();
    drop(sent);
}

#[test]
fn a_picture_that_reaches_the_queue_after_its_view_has_started_anew_is_not_taken() {
    let way = || Way::new(mpsc::channel().0, std::io::sink());
    let key = |generation| ViewKey { view: 1, generation };
    let (first, second) = (Outbox::about(key(1), way()), Outbox::about(key(2), way()));
    let queue = DecodeQueue::default();
    queue.open(&first);
    queue.push(Some(key(1)), picture(0));
    queue.open(&second);
    queue.push(Some(key(1)), picture(1));
    queue.push(None, picture(2));
    queue.push(Some(key(2)), picture(3));
    let Work::Decode(next) = queue.next() else { panic!("there is a picture") };
    assert_eq!((next.view, next.picture.number), (Some(key(2)), 3));
    queue.end();
    assert!(matches!(queue.next(), Work::Clear), "what is shown goes first");
    assert!(matches!(queue.next(), Work::End));
}

/// Keeps what it was given, and fails where it is told to.
struct FailingSink {
    given: Sender<u64>,
    fails: fn(u64) -> Option<ShowError>,
    configures: bool,
}

impl FrameSink for FailingSink {
    fn clear(&mut self) {}
    fn configure(&mut self, _: &[Vec<u8>]) -> Result<(), ShowError> {
        if self.configures {
            Ok(())
        } else {
            Err(ShowError::NoAnswer)
        }
    }
    fn show(&mut self, _: &[u8], capture_us: u64) -> Result<(), ShowError> {
        self.given.send(capture_us).unwrap();
        (self.fails)(capture_us).map_or(Ok(()), Err)
    }
}

/// One that builds on the picture before it, or on one that was confirmed.
fn dependent(number: u32, restarts: bool) -> Picture {
    Picture { config: None, keyframe: false, restarts, ..picture(number) }
}

/// Runs a view's decoder over these pictures. Returns which of them the sink was
/// given, and what the host was told.
fn decoded(
    view: Option<ViewKey>,
    sink: FailingSink,
    given: Receiver<u64>,
    pictures: Vec<Picture>,
) -> (Vec<u64>, Vec<Message>) {
    let (to_host, messages) = mpsc::channel();
    let way = Way::new(to_host, std::io::sink());
    let host = match view {
        Some(key) => Outbox::about(key, way),
        None => Outbox::new(way),
    };
    let this = std::sync::Arc::new(View::default());
    this.decoding.open(&host);
    pictures.into_iter().for_each(|picture| this.decoding.push(view, picture));
    let decoder = this.clone();
    let thread = std::thread::spawn(move || decoder.decode_forever(Some(Box::new(sink))));
    let started = Instant::now();
    while !this.decoding.is_empty() {
        assert!(started.elapsed() < SOON, "it does not go on");
        std::thread::yield_now();
    }
    // The last one may be in work still, and is finished first.
    this.decoding.end();
    thread.join().unwrap();
    let seen = given.try_iter().collect();
    host.close();
    let told = messages.try_iter().map(|bytes: Vec<u8>| Message::decode(&bytes[4..]).unwrap());
    let inner = |message| match message {
        Message::View { message, .. } => *message,
        message => message,
    };
    (seen, told.map(inner).collect())
}

/// The second picture fails, the third and fourth build on it, the fifth does
/// not, and the sixth builds on the fifth.
fn after_a_failure(view: Option<ViewKey>, fails: fn(u64) -> Option<ShowError>) -> (Vec<u64>, Vec<Message>) {
    let (send, given) = mpsc::channel();
    let pictures = (0..6).map(|number| if number == 0 { picture(0) } else { dependent(number, number == 4) }).collect();
    decoded(view, FailingSink { given: send, fails, configures: true }, given, pictures)
}

const WINDOW: ViewKey = ViewKey { view: 1, generation: 4 };
const DESKTOP: ViewKey = ViewKey { view: 0, generation: 4 };

fn confirm(frame: u32) -> Message {
    Message::Confirm { frame }
}

#[test]
fn what_builds_on_a_picture_that_failed_is_neither_shown_nor_confirmed() {
    let failures: [fn(u64) -> Option<ShowError>; 4] = [
        |at| (at == 1).then_some(ShowError::NoAnswer),
        |at| (at == 1).then_some(ShowError::NoFormat),
        |at| (at == 1).then_some(ShowError::RendererFailed),
        |at| (at == 1).then_some(ShowError::CoreMedia(-1)),
    ];
    for fails in failures {
        for view in [WINDOW, DESKTOP] {
            let (given, told) = after_a_failure(Some(view), fails);
            assert_eq!(given, [0, 1, 4, 5], "{:?}", fails(1));
            assert_eq!(told, [confirm(0), Message::RequestKeyframe, confirm(4), confirm(5)], "{:?}", fails(1));
        }
    }
}

#[test]
fn a_picture_to_start_from_that_fails_as_well_mends_nothing() {
    // As after the renderer gave up: it needs a key frame, and this is none.
    let (given, told) = after_a_failure(Some(WINDOW), |at| (at == 1 || at == 4).then_some(ShowError::NoFormat));
    assert_eq!(given, [0, 1, 4]);
    assert_eq!(told, [confirm(0), Message::RequestKeyframe]);
}

#[test]
fn a_session_without_views_goes_on_as_it_always_did() {
    let (given, told) = after_a_failure(None, |at| (at == 1).then_some(ShowError::RendererFailed));
    assert_eq!(given, [0, 1, 2, 3, 4, 5]);
    assert_eq!(told, [confirm(0), Message::RequestKeyframe, confirm(2), confirm(3), confirm(4), confirm(5)]);
}

#[test]
fn a_window_that_is_late_to_take_the_format_still_gets_the_picture() {
    let (send, given) = mpsc::channel();
    let sink = FailingSink { given: send, fails: |_| None, configures: false };
    let pictures = vec![picture(7), dependent(8, false)];
    let (given, told) = decoded(Some(WINDOW), sink, given, pictures);
    assert_eq!((given, told), (vec![7, 8], vec![confirm(7), confirm(8)]), "nothing is asked for anew");
}
