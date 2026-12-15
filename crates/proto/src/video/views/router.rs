//! Whose stream is it? Every stream starts with the prefix of the view it
//! belongs to, which may arrive in pieces, late or never.

use crate::view::VIEW_PREFIX_LEN;
use crate::ViewKey;
use std::collections::BTreeMap;

/// What became of some bytes of a stream.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Routed<'a> {
    /// The stream belongs to this view: these are its first bytes after the
    /// prefix, and there may be none yet.
    Claimed(ViewKey, &'a [u8]),
    /// The next bytes of a stream that was claimed before.
    More(ViewKey, &'a [u8]),
    /// Not known yet, or a stream that was let go.
    Nobody,
}

#[derive(Default)]
pub(super) struct Router {
    /// Streams without their whole prefix, and what there is of it. The
    /// transport bounds how many streams there can be.
    unclaimed: BTreeMap<u64, Vec<u8>>,
    claimed: BTreeMap<u64, ViewKey>,
}

impl Router {
    pub fn on_stream(&mut self, stream: u64) {
        if !self.claimed.contains_key(&stream) {
            self.unclaimed.entry(stream).or_default();
        }
    }

    pub fn on_data<'a>(&mut self, stream: u64, bytes: &'a [u8]) -> Routed<'a> {
        if let Some(key) = self.claimed.get(&stream) {
            return Routed::More(*key, bytes);
        }
        let Some(prefix) = self.unclaimed.get_mut(&stream) else { return Routed::Nobody };
        let (missing, rest) = bytes.split_at(bytes.len().min(VIEW_PREFIX_LEN - prefix.len()));
        prefix.extend(missing);
        let Ok((key, _)) = ViewKey::split_prefix(prefix) else { return Routed::Nobody };
        self.unclaimed.remove(&stream);
        self.claimed.insert(stream, key);
        Routed::Claimed(key, rest)
    }

    /// Nothing more of this stream matters. Returns whose it was, if that had
    /// become known.
    pub fn forget(&mut self, stream: u64) -> Option<ViewKey> {
        self.unclaimed.remove(&stream);
        self.claimed.remove(&stream)
    }

    /// Forgets the streams of a view and returns them.
    pub fn forget_view(&mut self, key: ViewKey) -> Vec<u64> {
        let streams = self.claimed.iter().filter(|(_, whose)| **whose == key).map(|(stream, _)| *stream).collect();
        self.claimed.retain(|_, whose| *whose != key);
        streams
    }

    /// The oldest stream that may be anyone's.
    pub fn oldest_unclaimed(&self) -> Option<u64> {
        self.unclaimed.first_key_value().map(|(stream, _)| *stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: ViewKey = ViewKey { view: 1, generation: 7 };

    #[test]
    fn a_prefix_is_put_together_from_any_pieces() {
        let wire = [&KEY.prefix()[..], b"frame"].concat();
        for first in 0..=wire.len() {
            for second in first..=wire.len() {
                let mut router = Router::default();
                router.on_stream(3);
                let mut rest: Vec<u8> = Vec::new();
                let mut claims = 0;
                for piece in [&wire[..first], &wire[first..second], &wire[second..]] {
                    match router.on_data(3, piece) {
                        Routed::Claimed(key, bytes) => {
                            assert_eq!(key, KEY);
                            claims += 1;
                            rest.extend(bytes);
                        }
                        Routed::More(key, bytes) => {
                            assert_eq!((key, claims), (KEY, 1));
                            rest.extend(bytes);
                        }
                        Routed::Nobody => assert_eq!(claims, 0),
                    }
                }
                assert_eq!((claims, &rest[..]), (1, &b"frame"[..]), "cut at {first} and {second}");
                assert_eq!(router.oldest_unclaimed(), None);
            }
        }
    }

    #[test]
    fn a_stream_that_ends_inside_its_prefix_was_nobodys() {
        let mut router = Router::default();
        router.on_stream(3);
        router.on_stream(4);
        assert_eq!(router.on_data(3, &KEY.prefix()[..5]), Routed::Nobody);
        assert_eq!(router.oldest_unclaimed(), Some(3));
        assert_eq!(router.forget(3), None);
        assert_eq!(router.oldest_unclaimed(), Some(4));
        assert_eq!(router.on_data(3, &KEY.prefix()[5..]), Routed::Nobody, "what still comes means nothing");
    }

    #[test]
    fn the_streams_of_a_view_are_forgotten_together() {
        let other = ViewKey { generation: 8, ..KEY };
        let mut router = Router::default();
        for (stream, key) in [(0, KEY), (1, other), (2, KEY)] {
            router.on_stream(stream);
            assert_eq!(router.on_data(stream, &key.prefix()), Routed::Claimed(key, &[]));
        }
        assert_eq!(router.forget_view(KEY), [0, 2]);
        assert_eq!(router.on_data(2, b"late"), Routed::Nobody);
        assert_eq!(router.on_data(1, b"more"), Routed::More(other, b"more"));
        assert_eq!(router.forget(1), Some(other));
    }
}
