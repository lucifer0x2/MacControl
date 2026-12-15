//! What ties the viewer to the program of one window, from starting the program
//! to its end.

use super::door::{readable, Door};
use super::questions::Questions;
use super::{Ending, Event, FromWindow, Outgoing, ToWindow, Wire};
use crate::launch::{end_all, Helper, Process, Start};
use std::io;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// From opening the program to its coming in. Starting it takes under a second;
/// a Mac that is busy or checks the app first takes longer.
const START_WITHIN: Duration = Duration::from_secs(15);

/// How long a window that is there may take.
#[derive(Clone, Copy)]
pub(super) struct Patience {
    /// Who hands it a frame waits no longer than this for the answer.
    pub answer: Duration,
    /// One that has not answered for so long is not coming back.
    pub stuck: Duration,
    /// How often that is looked at.
    pub look: Duration,
    /// From the end of the line to its own, or it is ended. Longer than what the
    /// program gives itself.
    pub leave: Duration,
}

impl Patience {
    pub const USUAL: Patience = Patience {
        answer: Duration::from_millis(500),
        stuck: Duration::from_secs(5),
        look: Duration::from_secs(1),
        leave: Duration::from_secs(4),
    };
}

pub(super) struct Line {
    pub out: Outgoing,
    pub questions: Questions,
    patience: Patience,
    ends: Mutex<Ends>,
}

#[derive(Default)]
struct Ends {
    /// Closing this calls off the wait for the program.
    waiting: Option<UnixStream>,
    stream: Option<UnixStream>,
    program: Option<Arc<Process>>,
    /// Nobody looks after the program any more, so one that starts only now has
    /// to be looked after by who started it.
    left: bool,
    /// Why the line was cut, if it was cut here.
    verdict: Option<Ending>,
}

impl Line {
    /// The line, and what tells that the wait for the program is called off.
    pub fn new(patience: Patience) -> (Arc<Line>, UnixStream) {
        let (waiting, called_off) = UnixStream::pair().expect("two connected sockets");
        let ends = Mutex::new(Ends { waiting: Some(waiting), ..Ends::default() });
        let questions = Questions::new(patience.answer);
        (Arc::new(Line { out: Outgoing::default(), questions, patience, ends }), called_off)
    }

    pub fn say(&self, message: ToWindow) {
        if !self.out.push(message.encode()) {
            self.hang_up(Ending::Stuck);
        }
    }

    /// Cuts the line. Only the first reason counts. The program ends with the
    /// socket; one that is stuck may not notice, and is ended.
    pub fn hang_up(&self, why: Ending) {
        let mut ends = self.ends.lock().unwrap();
        if ends.verdict.is_none() {
            if let (Ending::Stuck, Some(program)) = (&why, &ends.program) {
                program.end();
            }
            ends.verdict = Some(why);
        }
        ends.waiting = None;
        if let Some(stream) = ends.stream.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        drop(ends);
        self.out.end();
        self.questions.end();
    }

    fn look_after(self: &Arc<Self>, program: Process) {
        let mut ends = self.ends.lock().unwrap();
        ends.program = Some(Arc::new(program));
        if ends.left {
            let line = self.clone();
            std::thread::spawn(move || line.see_out());
        }
    }

    pub fn program(&self) -> Option<Arc<Process>> {
        self.ends.lock().unwrap().program.clone()
    }

    /// After the line is cut: waits for the program to end, which it does by
    /// itself, and ends one that does not. Nobody waits for this.
    pub fn see_out(&self) {
        let mut ends = self.ends.lock().unwrap();
        ends.left = true;
        let program = ends.program.clone();
        drop(ends);
        if let Some(program) = program {
            end_all(&[program], self.patience.leave);
        }
    }

    /// From starting the program to its end.
    pub fn serve(
        self: &Arc<Self>,
        program: Option<Helper>,
        called_off: &UnixStream,
        on_event: &impl Fn(Event),
    ) -> Ending {
        let Some(program) = program else {
            return Ending::NotStarted("the program for remote windows is missing".into());
        };
        match self.meet(&program, called_off) {
            Ok(stream) => self.talk(stream, on_event),
            Err(error) => self.verdict().unwrap_or(Ending::NotStarted(error.to_string())),
        }
    }

    fn meet(self: &Arc<Self>, program: &Helper, called_off: &UnixStream) -> io::Result<UnixStream> {
        let door = Door::new()?;
        let start = Start { arguments: Vec::new(), environment: door.environment(), activate: true };
        let line = self.clone();
        program.start(&start, move |outcome| match outcome {
            Ok(started) => line.look_after(Process::new(started.pid)),
            Err(problem) => line.hang_up(Ending::NotStarted(problem)),
        });
        door.wait(START_WITHIN, called_off).map_err(|error| match error.kind() {
            io::ErrorKind::TimedOut => io::Error::other("the window's program did not answer"),
            _ => error,
        })
    }

    /// The program is there: everything from now to its end.
    pub fn talk(self: &Arc<Self>, mut stream: UnixStream, on_event: &impl Fn(Event)) -> Ending {
        if let Err(error) = self.connect(&stream) {
            return self.verdict().unwrap_or(Ending::NotStarted(error.to_string()));
        }
        let closed_by_user = self.listen(&mut stream, on_event);
        self.verdict().unwrap_or(if closed_by_user { Ending::ByUser } else { Ending::Died })
    }

    fn connect(self: &Arc<Self>, stream: &UnixStream) -> io::Result<()> {
        let mut writer = stream.try_clone()?;
        let mut ends = self.ends.lock().unwrap();
        if ends.verdict.is_some() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        ends.stream = Some(stream.try_clone()?);
        drop(ends);
        let line = self.clone();
        std::thread::Builder::new().name("window writer".into()).spawn(move || {
            // When it fails, the reader finds the socket closed as well.
            let _ = line.out.write_to(&mut writer);
        })?;
        self.questions.begin();
        Ok(())
    }

    /// Passes on what the window says until the line is cut. Returns whether the
    /// last it said was that the user closed it.
    fn listen(&self, stream: &mut UnixStream, on_event: &impl Fn(Event)) -> bool {
        // Once a message has begun, the rest of it is there.
        let _ = stream.set_read_timeout(Some(self.patience.stuck));
        loop {
            match readable([stream.as_raw_fd()], self.patience.look) {
                Ok([true]) => {}
                Ok([false]) => {
                    if self.questions.open_for() >= self.patience.stuck {
                        self.hang_up(Ending::Stuck);
                    }
                    continue;
                }
                Err(_) => return false,
            }
            match FromWindow::read(stream) {
                Ok(FromWindow::Opened) => on_event(Event::Opened),
                Ok(FromWindow::Answer { question, outcome }) => {
                    // To something that was not asked: not our program then.
                    if !self.questions.answer(question, outcome) {
                        return false;
                    }
                }
                Ok(FromWindow::Covers { width, height }) => on_event(Event::Covers { width, height }),
                Ok(FromWindow::Focus(on)) => on_event(Event::Focus(on)),
                Ok(FromWindow::Input(key, input)) => on_event(Event::Input(key, input)),
                Ok(FromWindow::Resize { key, request, points }) => on_event(Event::Resize { key, request, points }),
                Ok(FromWindow::ListMenus { key, request }) => on_event(Event::ListMenus { key, request }),
                Ok(FromWindow::PressMenu { key, request, path, title }) => {
                    on_event(Event::PressMenu { key, request, path, title });
                }
                Ok(FromWindow::Closed) => return true,
                Err(_) => return false,
            }
        }
    }

    fn verdict(&self) -> Option<Ending> {
        self.ends.lock().unwrap().verdict.clone()
    }
}
