//! A signalling channel: messages out on a writer, messages in from a reader
//! thread, so that every wait can have a time limit.

use super::Signal;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often a wait looks at what may be holding it up.
const HOLD_POLL: Duration = Duration::from_millis(100);

/// Something other than the far end that keeps the first message from
/// arriving, such as a sign-in the user has to complete.
pub trait Hold: Send {
    /// While true the time limit does not run. An error ends the wait.
    fn holding(&self) -> io::Result<bool>;
}

pub struct Channel {
    writer: Box<dyn Write + Send>,
    incoming: Receiver<Signal>,
    /// Dropped with the first message: the way is free then.
    hold: Option<Box<dyn Hold>>,
}

impl Channel {
    /// Lines on `reader` that are not messages are skipped. The reader thread
    /// ends when `reader` does.
    pub fn new(reader: impl Read + Send + 'static, writer: impl Write + Send + 'static) -> Channel {
        let (sender, incoming) = mpsc::channel();
        std::thread::Builder::new()
            .name("signal".into())
            .spawn(move || {
                for line in BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if let Some(signal) = Signal::decode(&line) {
                        if sender.send(signal).is_err() {
                            break;
                        }
                    }
                }
            })
            .expect("spawn signal thread");
        Channel { writer: Box::new(writer), incoming, hold: None }
    }

    /// Lets `hold` stretch the wait for the first message.
    pub(crate) fn held_by(mut self, hold: impl Hold + 'static) -> Channel {
        self.hold = Some(Box::new(hold));
        self
    }

    pub fn send(&mut self, signal: &Signal) -> io::Result<()> {
        self.writer.write_all(format!("{}\n", signal.encode()).as_bytes())?;
        self.writer.flush()
    }

    /// The next message. A `Fail` from the other side, a closed channel and a
    /// timeout are all errors; `waiting_for` names the step in the message.
    pub fn receive(&mut self, timeout: Duration, waiting_for: &str) -> io::Result<Signal> {
        let arrived = self.wait(timeout)?;
        if arrived.is_ok() {
            self.hold = None;
        }
        match arrived {
            Ok(Signal::Fail(reason)) => Err(io::Error::other(format!("the other side gave up: {reason}"))),
            Ok(signal) => Ok(signal),
            Err(RecvTimeoutError::Timeout) => {
                Err(io::Error::new(io::ErrorKind::TimedOut, format!("no {waiting_for} from the other side")))
            }
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("the signalling channel closed while waiting for {waiting_for}"),
            )),
        }
    }

    fn wait(&self, timeout: Duration) -> io::Result<Result<Signal, RecvTimeoutError>> {
        let Some(hold) = &self.hold else { return Ok(self.incoming.recv_timeout(timeout)) };
        let mut deadline = Instant::now() + timeout;
        loop {
            match self.incoming.recv_timeout(HOLD_POLL.min(timeout)) {
                Err(RecvTimeoutError::Timeout) if hold.holding()? => deadline = Instant::now() + timeout,
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                arrived => return Ok(arrived),
            }
        }
    }

    /// Tells the other side why this one stops; best effort.
    pub fn fail(&mut self, error: &io::Error) {
        let _ = self.send(&Signal::Fail(error.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn messages_arrive_in_order_and_noise_is_skipped() {
        let input = "Welcome to studio-mac\nopened sockets=4\n\npath peer=1.2.3.4:5\n";
        let mut channel = Channel::new(Cursor::new(input.as_bytes().to_vec()), io::sink());
        let wait = Duration::from_secs(1);
        assert_eq!(channel.receive(wait, "x").unwrap(), Signal::Opened { sockets: 4 });
        assert_eq!(channel.receive(wait, "x").unwrap(), Signal::Path { peer: "1.2.3.4:5".parse().unwrap() });
        assert_eq!(channel.receive(wait, "x").unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_failure_from_the_other_side_is_an_error_with_its_reason() {
        let mut channel = Channel::new(Cursor::new(b"fail both NATs are hard\n".to_vec()), io::sink());
        let error = channel.receive(Duration::from_secs(1), "x").unwrap_err();
        assert!(error.to_string().contains("both NATs are hard"));
    }

    #[test]
    fn silence_times_out() {
        let (_keep_open, reader) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut channel = Channel::new(reader, io::sink());
        let error = channel.receive(Duration::from_millis(50), "nat report").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(error.to_string().contains("nat report"));
    }

    /// Holds for a while, then lets go.
    struct Until(Instant);

    impl Hold for Until {
        fn holding(&self) -> io::Result<bool> {
            Ok(Instant::now() < self.0)
        }
    }

    struct Refused;

    impl Hold for Refused {
        fn holding(&self) -> io::Result<bool> {
            Err(io::Error::other("nobody signed in"))
        }
    }

    #[test]
    fn a_held_wait_outlasts_its_time_limit_but_not_the_hold() {
        // Far longer than the test takes, also on a busy build machine.
        const HELD_FOR: Duration = Duration::from_secs(10);
        let (mut far, near) = std::os::unix::net::UnixStream::pair().unwrap();
        let started = Instant::now();
        let mut channel = Channel::new(near, io::sink()).held_by(Until(started + HELD_FOR));
        let answer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            far.write_all(b"opened sockets=4\n").unwrap();
            far
        });
        assert_eq!(channel.receive(Duration::from_millis(100), "x").unwrap(), Signal::Opened { sockets: 4 });
        // The first message has come, so the limit counts again.
        let _keep_open = answer.join().unwrap();
        assert_eq!(channel.receive(Duration::from_millis(20), "x").unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < HELD_FOR);
    }

    #[test]
    fn a_hold_that_ends_gives_the_other_side_its_time_again_and_one_that_fails_ends_the_wait() {
        let (_keep_open, near) = std::os::unix::net::UnixStream::pair().unwrap();
        let started = Instant::now();
        let mut channel = Channel::new(near, io::sink()).held_by(Until(started + Duration::from_millis(200)));
        assert_eq!(channel.receive(Duration::from_millis(100), "x").unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() >= Duration::from_millis(200));

        let (_keep_open, near) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut channel = Channel::new(near, io::sink()).held_by(Refused);
        let error = channel.receive(Duration::from_secs(5), "x").unwrap_err();
        assert!(error.to_string().contains("nobody signed in"));
    }
}
