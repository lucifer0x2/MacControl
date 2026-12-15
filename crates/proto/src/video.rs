//! Video frames as datagrams.
//!
//! A frame is cut into fragments that each fit one datagram. Datagrams can be
//! lost. The viewer asks for missing fragments again (`Message::Resend`), and
//! when a frame cannot be completed in time it gives that frame up and asks
//! for one that does not build on it (`Message::Recover`); the host answers
//! with a frame made from a long-term reference the viewer confirmed earlier
//! (`Message::Confirm`), or with a key frame.
//!
//! `Assembler` is the viewer's side of this, `SentFrames` the host's.
//!
//! A frame can also travel on a stream of its own (`StreamHeader`). The
//! transport then repairs what is lost, and the viewer's `Sequencer` only
//! orders the frames and asks for a recovery frame when it has to.
//!
//! With views (`crate::ViewKey`), `split_in_view` puts the view in front of
//! each datagram, `ViewKey::prefix` goes in front of each `StreamHeader`, and
//! `ViewFrames` is what the viewer has in place of the one `Sequencer`.

mod assembler;
mod fragment;
mod header;
mod sent;
mod sequencer;
#[cfg(test)]
mod sim_tests;
mod views;

pub use assembler::{Assembler, Event, Frame, Timing};
pub use fragment::{
    key_body, parse, split, split_in_view, split_key_body, Fragment, FrameInfo, FrameKind, FRAGMENT_HEADER_LEN,
};
pub use header::{StreamHeader, STREAM_HEADER_LEN};
pub use sent::SentFrames;
pub use sequencer::{Sequencer, Step};
pub use views::{ViewFrames, ViewStep};
