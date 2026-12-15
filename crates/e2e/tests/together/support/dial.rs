//! The way from the viewer to the host: real signalling and QUIC on 127.0.0.1,
//! with a real session at the far end. Counts what was dialled.

use super::log::Log;
use super::machine::Machine;
use super::setup::Setup;
use macremote_host::session::{self, Monitor, Options, ViewReport};
use macremote_transport::{loopback, ssh, Connection, Handle, Options as Transport, Views};
use macremote_viewer::net::Dial;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// One session of the host.
pub struct Host {
    pub monitor: Arc<Monitor>,
    /// Of the host's end.
    pub handle: Handle,
    session: Mutex<Option<JoinHandle<Result<(), String>>>>,
}

impl Host {
    pub fn view(&self, view: u16) -> ViewReport {
        self.monitor.view(view).unwrap_or_else(|| panic!("view {view} never started"))
    }

    /// Waits for the session's end and for what it says about it.
    pub fn ended(&self) -> Result<(), String> {
        let session = self.session.lock().unwrap().take();
        session.map_or(Ok(()), |session| session.join().unwrap_or_else(|_| Err("the host panicked".into())))
    }
}

/// Clones lead to the same Mac.
#[derive(Clone)]
pub struct Route {
    machine: Machine,
    options: Options,
    /// What the host makes of views; `Off` is one from before there were any.
    pub host_views: Arc<Mutex<Views>>,
    /// A viewer from before there were any asks for none, whatever it is told.
    old_viewer: bool,
    /// What the link wanted, once for each time it dialled.
    pub dialled: Log<Views>,
    pub hosts: Log<Arc<Host>>,
    /// The most the host's end sends, in bits per second.
    path_bps: Option<u64>,
    /// While this is locked no connection gets to the viewer, though the host
    /// has it already.
    pub held: Arc<Mutex<()>>,
    /// So many of the next attempts fail.
    pub refuse: Arc<Mutex<u32>>,
}

impl Route {
    pub fn new(machine: Machine, setup: &Setup) -> Route {
        Route {
            machine,
            options: Options { chroma_444: false, fixed_bitrate: None, verbose: false, video: setup.mode },
            host_views: Arc::new(Mutex::new(setup.host)),
            old_viewer: setup.old_viewer,
            path_bps: setup.path_bps,
            dialled: Log::default(),
            hosts: Log::default(),
            held: Arc::default(),
            refuse: Arc::default(),
        }
    }

    /// The newest session.
    pub fn host(&self) -> Arc<Host> {
        self.hosts.wait("a session", |hosts| hosts.last().cloned())
    }
}

impl Dial for Route {
    fn host(&self) -> &str {
        "this machine"
    }

    fn dial(&self, views: Views, _: &dyn Fn(&str), _: Arc<dyn ssh::Attendant>) -> io::Result<Connection> {
        self.dialled.note(views);
        {
            let mut refuse = self.refuse.lock().unwrap();
            if *refuse > 0 {
                *refuse -= 1;
                return Err(io::Error::other("refused by the test"));
            }
        }
        let viewer = Transport { views: if self.old_viewer { Views::Off } else { views }, ..Transport::default() };
        let mut host = Transport { views: *self.host_views.lock().unwrap(), ..Transport::default() };
        host.tuning.max_pacing_bps = self.path_bps.unwrap_or(host.tuning.max_pacing_bps);
        let (viewer, host) = loopback::connect(&viewer, &host);
        if let Ok(connection) = host {
            let (monitor, handle) = (Arc::new(Monitor::default()), connection.handle.clone());
            let (stage, options, reading) = (Arc::new(self.machine.clone()), self.options, monitor.clone());
            let session = std::thread::spawn(move || session::run_on(stage, connection, options, reading));
            self.hosts.note(Arc::new(Host { monitor, handle, session: Mutex::new(Some(session)) }));
        }
        drop(self.held.lock().unwrap());
        viewer
    }

    fn pause(&self) -> Duration {
        Duration::from_millis(20)
    }
}
