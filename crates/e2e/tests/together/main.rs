//! MacControl's host and viewer together on one Mac: the real session of the
//! one and the real link of the other, over real QUIC on 127.0.0.1. Only the
//! host's Mac is made up, see `macremote_host::synthetic`, and draws pictures
//! that say where they come from. They are read off again where the viewer would
//! show them.
//!
//! Most tests run with an encoder that does not encode. Those that are called
//! `hw_` need the Mac's own for HEVC, and are left out by default:
//! `cargo test -p macremote-e2e -- --ignored --nocapture --test-threads=1 hw_`
//!
//! Loopback and drawn pictures say nothing about the real path, real windows,
//! or events that really arrive in one.

mod support;

mod clipboard;
mod desktop;
mod dialling;
mod ending;
mod failures;
mod hands;
mod locking;
mod measures;
mod peers;
mod program;
mod resizing;
mod side_by_side;
mod slow_app;
mod slow_path;
mod still;
mod storm;
mod toggling;
mod typing;
mod window_only;

/// A scenario as a test for each encoder, in all three ways that video can travel.
macro_rules! in_every_mode {
    ($scenario:path, $fast:ident, $hardware:ident) => {
        #[test]
        fn $fast() {
            std::thread::scope(|scope| {
                for mode in crate::support::MODES {
                    scope.spawn(move || $scenario(crate::support::Setup::fake(mode)));
                }
            });
        }

        #[test]
        #[ignore = "needs a hardware HEVC encoder and decoder"]
        fn $hardware() {
            crate::support::MODES.into_iter().for_each(|mode| $scenario(crate::support::Setup::hardware(mode)));
        }
    };
}
use in_every_mode;
