use super::super::*;
use super::host::{size, started, Host, Shown, Sink, Told, SOON};
use macremote_proto::{
    AppIcon, Control, MaxRes, Name, StopReason, ViewKey, ViewOnly, WindowEvent, WindowHandle, WindowInput,
};
use macremote_proto::{WindowState, MAX_ICON_SIDE};
use std::sync::mpsc::{self, Receiver};

pub const HANDLE: WindowHandle = WindowHandle(77);
pub const KEY_DOWN: WindowEvent = WindowEvent::Key { code: 5, down: true, flags: 0 };
const KEY_UP: WindowEvent = WindowEvent::Key { code: 5, down: false, flags: 0 };

fn state(control: Control) -> WindowState {
    let (points, pixels) = (size(400, 300), size(800, 600));
    WindowState { geometry: 4, points, pixels, first_frame: 0, control, resize: None }
}

pub fn input(event: WindowEvent) -> WindowInput {
    WindowInput { geometry: 4, event }
}

pub struct Opened {
    pub window: RemoteWindow,
    pub news: Receiver<WindowNews>,
    pub shown: Receiver<Shown>,
}

impl Opened {
    pub fn hears(&self) -> WindowNews {
        self.news.recv_timeout(SOON).expect("news in time")
    }
}

fn open_with(link: &Arc<Link>, sink: Box<Sink>, shown: Receiver<Shown>) -> Result<Opened, NotOpened> {
    let (tell, news) = mpsc::channel();
    let news_of_window = Box::new(move |told| tell.send(told).unwrap());
    let window = link.open_window(OpenWindow { handle: HANDLE, sink, news: news_of_window })?;
    Ok(Opened { window, news, shown })
}

pub fn open(link: &Arc<Link>) -> Result<Opened, NotOpened> {
    let (sink, shown) = Sink::new();
    open_with(link, sink, shown)
}

/// A host with Desktop off and one window open and started.
pub fn with_window(control: Control) -> (Host, Opened, ViewKey) {
    let link = Link::new();
    link.set_desktop(false);
    let mut host = Host::connected_to(&link);
    host.is_heard();
    let opened = open(&link).unwrap();
    let key = started(&host.sent.messages());
    assert_eq!(opened.hears(), WindowNews::Starting(key));
    host.says(Message::ViewStarted { key, pixels: size(800, 600) });
    host.says(Message::WindowState(state(control)).in_view(key));
    assert_eq!(opened.hears(), WindowNews::Started(key, size(800, 600)));
    assert_eq!(opened.hears(), WindowNews::State(key, state(control)));
    (host, opened, key)
}

#[test]
fn a_window_opens_by_its_handle_beside_desktop_and_hears_what_the_host_says() {
    let mut host = Host::new();
    let link = host.link.clone();
    link.live.lock().unwrap().connected = false;
    assert_eq!(open(&link).err(), Some(NotOpened::NotConnected), "the host has not said hello");
    host.is_heard();
    let desktop = started(&host.sent.messages());
    let opened = open(&link).unwrap();
    let messages = host.sent.messages();
    let key = started(&messages);
    let ceiling = (MaxRes::Auto, 0, 0);
    let (cap, view_width, view_height) = ceiling;
    let source = Source::Window(HANDLE);
    assert_eq!(messages, [Message::StartView(StartView { key, source, cap, view_width, view_height })]);
    assert_eq!(key.view, 1);
    assert_eq!(opened.hears(), WindowNews::Starting(key), "before the host is asked");

    let icon = AppIcon::new(icon()).unwrap();
    host.says(Message::AppIcon(icon.clone()).in_view(key));
    assert_eq!(opened.hears(), WindowNews::Icon(icon));
    host.says(Message::WindowTitle(Name::new("Renamed.txt")).in_view(key));
    assert_eq!(opened.hears(), WindowNews::Title(Name::new("Renamed.txt")));
    let other = ViewKey { generation: key.generation + 1, ..key };
    host.says(Message::WindowTitle(Name::new("Of another generation")).in_view(other));
    assert!(opened.news.try_recv().is_err(), "nothing of a generation that is not the window's");
    host.shows(key, 0);
    host.shows(desktop, 0);
    assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Frame(Some(key), 0)));
    opened.window.set_covered(640, 480);
    opened.window.set_covered(640, 480);
    let covered = Message::MaxResolution { cap: MaxRes::Auto, view_width: 640, view_height: 480 };
    assert_eq!(host.sent.messages(), [covered.in_view(key)]);
    opened.window.resize(key, 9, size(500, 400));
    assert_eq!(host.sent.messages(), [Message::ResizeWindow { request: 9, points: size(500, 400) }.in_view(key)]);
    assert_eq!(open(&link).err(), Some(NotOpened::TooMany));
    assert_eq!(link.desktop(), Desktop::Starting, "the window has not disturbed it");
}

/// A PNG as far as anybody looks before decoding it.
fn icon() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(MAX_ICON_SIDE.to_be_bytes());
    png.extend(MAX_ICON_SIDE.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 1, 2, 3, 4]);
    png
}

#[test]
fn a_window_gets_input_only_with_the_focus_and_the_host_judges_the_rest() {
    let (mut host, opened, key) = with_window(Control::Allowed);
    let window = &opened.window;
    window.input(key, input(KEY_DOWN));
    assert_eq!(host.sent.messages(), [], "no focus");
    window.set_focused(true);
    window.input(key, input(KEY_DOWN));
    window.input(ViewKey { generation: key.generation - 1, ..key }, input(KEY_UP));
    let sent = |event| Message::WindowInput(input(event)).in_view(key);
    assert_eq!(host.sent.messages(), [Message::FocusView(Some(key)), sent(KEY_DOWN)]);

    let dialog = state(Control::ViewOnly(ViewOnly::Dialog));
    host.says(Message::WindowState(dialog).in_view(key));
    assert_eq!(opened.hears(), WindowNews::State(key, dialog));
    window.input(key, input(KEY_UP));
    // Pressed before the local window had heard of the dialog. Nobody else would
    // know of it if it were dropped here.
    window.input(key, input(KEY_DOWN));
    assert_eq!(host.sent.messages(), [sent(KEY_UP), sent(KEY_DOWN)]);
}

#[test]
fn the_focus_moves_between_desktop_and_a_window_in_the_order_it_is_gained() {
    let (mut host, opened, key) = with_window(Control::Allowed);
    let link = host.link.clone();
    link.set_desktop(true);
    let desktop = started(&host.sent.messages());
    let press = InputEvent::Key { code: 3, down: true, flags: 0 };
    link.set_desktop_focused(true);
    opened.window.set_focused(true);
    link.desktop_input(press);
    opened.window.input(key, input(KEY_DOWN));
    link.set_desktop_focused(false);
    opened.window.input(key, input(KEY_UP));
    let to_window = |event| Message::WindowInput(input(event)).in_view(key);
    let focus = |key| Message::FocusView(Some(key));
    assert_eq!(host.sent.messages(), [focus(desktop), focus(key), to_window(KEY_DOWN), to_window(KEY_UP)]);

    // What was held when the focus went is forgotten: the host let go of it.
    opened.window.input(key, input(KEY_DOWN));
    link.set_desktop_focused(true);
    link.desktop_input(press);
    opened.window.input(key, input(KEY_UP));
    opened.window.set_focused(true);
    opened.window.input(key, input(KEY_UP));
    let to_desktop = Message::Input(press).in_view(desktop);
    assert_eq!(host.sent.messages(), [to_window(KEY_DOWN), focus(desktop), to_desktop, focus(key)]);

    // Desktop goes and comes; the window notices nothing and keeps the focus.
    link.set_desktop(false);
    link.set_desktop(true);
    let messages = host.sent.messages();
    assert_eq!(messages[0], Message::StopView(desktop));
    assert!(messages.len() == 2 && started(&messages).is_desktop(), "{messages:?}");
    host.shows(key, 5);
    assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Frame(Some(key), 5)));
    assert!(opened.news.try_recv().is_err());
}

#[test]
fn a_window_that_ends_without_a_word_of_the_focus_gives_it_back() {
    let (mut host, opened, key) = with_window(Control::Allowed);
    let link = host.link.clone();
    link.set_desktop(true);
    link.set_desktop_focused(true);
    opened.window.set_focused(true);
    let desktop = started(&host.sent.messages());
    host.says(Message::ViewStopped { key, reason: StopReason::SourceClosed });
    host.waits_for(Told::Ended(WindowEnd::Stopped(StopReason::SourceClosed)));
    assert_eq!(host.sent.messages(), [Message::FocusView(Some(desktop))]);
}

#[test]
fn a_slow_window_holds_up_neither_desktop_nor_its_own_end() {
    let mut host = Host::new();
    let link = host.link.clone();
    host.is_heard();
    let (desktop_sink, desktop_shown) = Sink::new();
    let desktop = link.desktop.clone();
    std::thread::spawn(move || desktop.decode_forever(Some(desktop_sink)));
    let desktop = started(&host.sent.messages());
    let (sink, shown, go) = Sink::slow();
    let opened = open_with(&link, sink, shown).unwrap();
    let key = started(&host.sent.messages());
    host.shows(key, 0);
    assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Frame(Some(key), 0)));
    for number in 0..20 {
        host.shows(key, number + 1);
        host.shows(desktop, number);
        assert_eq!(desktop_shown.recv_timeout(SOON), Ok(Shown::Frame(Some(desktop), number.into())));
    }
    opened.window.close();
    assert_eq!(host.sent.messages(), [Message::StopView(key)]);
    go.send(()).unwrap();
    assert_eq!(opened.shown.recv_timeout(SOON), Ok(Shown::Cleared));
    assert!(opened.shown.recv_timeout(SOON).is_err(), "the thread ended and let go of the sink");
}

#[test]
fn closing_stops_the_view_and_leaves_the_session_as_it_was() {
    let (mut host, opened, key) = with_window(Control::Allowed);
    let link = host.link.clone();
    opened.window.set_focused(true);
    host.sent.messages();
    opened.window.close();
    opened.window.close();
    opened.window.input(key, input(KEY_DOWN));
    opened.window.resize(key, 1, size(5, 5));
    assert_eq!(host.sent.messages(), [Message::StopView(key), Message::FocusView(None)]);
    assert_eq!(opened.hears(), WindowNews::Ended(WindowEnd::Closed));
    assert!(opened.news.recv_timeout(SOON).is_err(), "nothing follows");
    assert_eq!((link.open_windows(), link.session(), link.desktop()), (0, Session::Views, Desktop::Off));
    // Its number is not used again.
    host.shows(key, 1);
    let next = open(&link).unwrap();
    assert_eq!(started(&host.sent.messages()).view, key.view + 1);
    assert!(next.shown.try_recv().is_err());
}
