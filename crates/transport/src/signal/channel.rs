//! A signalling channel: messages out on a writer, messages in from a reader
//! thread, so that every wait can have a time limit.

use super::Signal;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

pub struct Channel {
    writer: Box<dyn Write + Send>,
    incoming: Receiver<Signal>,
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
        Channel { writer: Box::new(writer), incoming }
    }

    pub fn send(&mut self, signal: &Signal) -> io::Result<()> {
        self.writer.write_all(format!("{}\n", signal.encode()).as_bytes())?;
        self.writer.flush()
    }

    /// The next message. A `Fail` from the other side, a closed channel and a
    /// timeout are all errors; `waiting_for` names the step in the message.
    pub fn receive(&mut self, timeout: Duration, waiting_for: &str) -> io::Result<Signal> {
        match self.incoming.recv_timeout(timeout) {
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
}
