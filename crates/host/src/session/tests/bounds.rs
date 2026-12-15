//! What a viewer can ask for again and again costs the host no more than once.

use super::viewer::Got;
use super::*;
use crate::session::outgoing::{Outgoing, Queue, Shipping};
use crate::session::video::Video;
use crate::stage::EncodedFrame;
use macremote_proto::NoClipboard;

#[test]
fn one_lookup_at_a_time_and_the_newest_start_wins() {
    let mac = mac();
    mac.with(|world| world.finding_takes = Duration::from_millis(200));
    let mut session = Session::with_views(mac, VideoMode::FrameStreams);
    for generation in 1..=100 {
        session.ask(desktop(generation), Source::Desktop);
    }
    session.started(desktop(100));
    session.viewer.frames(desktop(100), 2);
    let (most, begun) = session.mac.with(|world| (world.most_finding, world.source(DISPLAY).begun));
    assert_eq!((most, begun), (1, 1));
    session.end();
}

#[test]
fn views_that_come_and_go_leave_few_lookups_behind() {
    let mut session = Session::with_views(mac(), VideoMode::Stream);
    let handle = session.handle(LETTER);
    session.mac.with(|world| world.finding_takes = Duration::from_millis(300));
    for number in 1..=200 {
        session.ask(view(number, 1), Source::Window(handle));
        session.viewer.stop(view(number, 1));
    }
    session.ask(view(300, 1), Source::Window(handle));
    session.started(view(300, 1));
    assert!(session.mac.with(|world| world.most_finding) <= 16);
    session.end();
}

#[test]
fn only_the_newest_list_is_sent_to_a_viewer_that_is_behind() {
    const REQUESTS: u32 = 400;
    let eager = Options { fixed_bitrate: Some(40_000_000), ..options(VideoMode::Stream) };
    let mut session = Session::begin(mac(), Views::Required, eager);
    let desktop = session.start_desktop(1);
    session.viewer.frames(desktop, 3);
    session.viewer.stall(true);
    session.until("the path is full", |session| session.report(0).pictures > session.report(0).encoded + 10);
    for request in 1..=REQUESTS {
        session.viewer.send(Message::ListWindows { request });
    }
    std::thread::sleep(A_WHILE);
    session.viewer.stall(false);
    let newest = |message: &Message| matches!(message, Message::Windows { request: REQUESTS, .. });
    session.viewer.message("the newest list", |_, message| newest(message).then_some(()));
    let lists = session.viewer.log.iter().filter(|got| matches!(got, Got::Message(_, Message::Windows { .. }))).count();
    assert!(lists <= 3, "{lists} lists");
    let made = session.mac.with(|world| world.lists);
    assert!(made <= 10, "made {made} times");
    session.end();
}

#[test]
fn refusals_are_counted_and_need_no_thread_each() {
    const REQUESTS: usize = 2_000;
    let mac = mac();
    mac.with(|world| world.locked = true);
    let mut session = Session::with_views(mac, VideoMode::Stream);
    let before = threads();
    for _ in 0..REQUESTS {
        session.viewer.send(Message::RequestClipboard);
    }
    let mut most = 0;
    let refused = Message::NoClipboard(NoClipboard::Denied);
    for _ in 0..REQUESTS {
        session.viewer.message("a refusal", |_, message| (*message == refused).then_some(()));
        most = most.max(threads());
    }
    assert!(most < before + 300, "{before} threads became {most}");
    session.end();
}

/// Threads of this process, those of other tests included.
fn threads() -> i32 {
    // SAFETY: a struct of numbers, for which all zeroes is a value, and a buffer
    // as large as the call is told.
    unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_taskinfo>() as i32;
        libc::proc_pidinfo(std::process::id() as i32, libc::PROC_PIDTASKINFO, 0, (&raw mut info).cast(), size);
        info.pti_threadnum
    }
}

#[test]
fn fragments_asked_for_over_and_over_do_not_pile_up() {
    let (_viewer, host) = connect(Views::Required);
    let queue = Arc::new(Queue::default());
    let counts = Monitor::default().start(0, 1);
    let shipping = Arc::new(Shipping::new(Some(desktop(1)), host.frames.lane(), counts, Instant::now()));
    let video =
        Video::new(queue.clone(), VideoMode::Datagrams, shipping.clone(), Arc::new(AtomicU32::new(60)), Instant::now());
    video.open();
    let frame = EncodedFrame {
        width: 64,
        height: 64,
        capture_us: 0,
        keyframe: true,
        refreshed: false,
        ltr_token: None,
        parameter_sets: vec![vec![1]],
        data: vec![7; 100_000],
    };
    (video.sink())(frame);
    let Some(Outgoing::Frame { info, body, .. }) = queue.pop() else { panic!("a frame") };
    let fragments = Arc::new(macremote_proto::video::split(&info, &body, 1_200));
    shipping.sent.lock().unwrap().insert(0, info, None, fragments.clone());
    shipping.sent.lock().unwrap().progress(0, fragments.len());
    for _ in 0..10_000 {
        video.resend(0, &[]);
    }
    let mut waiting = 0;
    while let Some(Outgoing::Fragments { fragments, .. }) = queue.take_urgent() {
        waiting += fragments.len();
    }
    assert!(waiting >= fragments.len() && waiting <= 5_000, "{waiting} fragments");
}

#[test]
fn a_maximum_asked_for_with_a_view_holds_however_long_its_source_takes_to_find() {
    let mac = mac();
    mac.with(|world| {
        world.display = (1600, 1000);
        world.finding_takes = Duration::from_millis(300);
    });
    let mut session = Session::with_views(mac, VideoMode::Stream);
    let key = desktop(1);
    session.viewer.start(StartView { key, source: Source::Desktop, cap: MaxRes::P720, view_width: 0, view_height: 0 });
    session.started(key);
    assert_eq!(session.viewer.frame(key).size, (1152, 720));
    session.end();
}
