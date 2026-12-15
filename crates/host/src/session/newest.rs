//! A message of which only the newest version is worth sending. However often
//! it is said anew, at most one waits in the queue, in the place of the first.

use super::outgoing::{Outgoing, Queue};
use macremote_proto::Message;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Newest(Mutex<Option<Vec<u8>>>);

impl Newest {
    pub fn say(self: &Arc<Self>, queue: &Queue, message: &Message) {
        let mut waiting = self.0.lock().unwrap();
        if waiting.replace(message.encode()).is_none() {
            queue.push(Outgoing::Newest(self.clone()));
        }
    }

    pub fn waits(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    /// For the thread that sends it.
    pub fn take(&self) -> Option<Vec<u8>> {
        self.0.lock().unwrap().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_waits_in_the_first_ones_place_and_it_is_the_newest() {
        let (queue, newest) = (Queue::default(), Arc::new(Newest::default()));
        let state = |bitrate_bps| Message::State { locked: false, bitrate_bps };
        let next = |queue: &Queue| match queue.pop() {
            Some(Outgoing::Newest(newest)) => newest.take(),
            Some(Outgoing::Message(bytes)) => Some(bytes),
            _ => None,
        };
        newest.say(&queue, &state(1));
        queue.push(Outgoing::Message(vec![9]));
        newest.say(&queue, &state(2));
        assert!(newest.waits());
        assert_eq!(next(&queue), Some(state(2).encode()));
        assert!(!newest.waits());
        newest.say(&queue, &state(3));
        assert_eq!((next(&queue), next(&queue)), (Some(vec![9]), Some(state(3).encode())));
    }
}
