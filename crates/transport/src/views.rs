//! Whether a connection carries several views, which the two sides agree on
//! while signalling. What a view is does not matter here.

use std::fmt;
use std::io;

/// What this side makes of a connection with several views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Views {
    /// Not offered: the connection is as it was before there were views.
    #[default]
    Off,
    /// The connection has views if the other side knows them too, see
    /// `Connection::has_views`.
    Offered,
    /// No connection without them: it fails with `ViewsMissing`, before
    /// anything is sent to find a direct path.
    Required,
}

impl Views {
    pub(crate) fn offered(self) -> bool {
        self != Views::Off
    }

    /// Whether the connection has views, given whether the other side offered.
    pub(crate) fn agreed(self, theirs: bool) -> io::Result<bool> {
        if self == Views::Required && !theirs {
            return Err(io::Error::new(io::ErrorKind::Unsupported, ViewsMissing));
        }
        Ok(self.offered() && theirs)
    }
}

/// Views were required and the other side does not have them. It can still be
/// connected to without `Views::Required`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewsMissing;

impl ViewsMissing {
    /// Whether this is why `offer` or `answer` failed.
    pub fn caused(error: &io::Error) -> bool {
        error.get_ref().is_some_and(|inner| inner.is::<ViewsMissing>())
    }
}

impl fmt::Display for ViewsMissing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("remote windows need a newer MacControl on the other Mac")
    }
}

impl std::error::Error for ViewsMissing {}

#[cfg(test)]
mod tests;
