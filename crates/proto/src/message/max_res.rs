//! How much resolution the viewer wants at most.

/// The viewer's choice in its top bar: a ceiling on the stream's resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaxRes {
    /// No more pixels than the viewer's window can show.
    #[default]
    Auto,
    /// Up to the host display's native resolution, whatever the window size.
    Native,
    P1440,
    P1080,
    P720,
}

impl MaxRes {
    /// In the order the viewer lists them.
    pub const ALL: [MaxRes; 5] = [MaxRes::Auto, MaxRes::Native, MaxRes::P1440, MaxRes::P1080, MaxRes::P720];

    pub fn label(self) -> &'static str {
        match self {
            MaxRes::Auto => "Auto",
            MaxRes::Native => "Native",
            MaxRes::P1440 => "1440p",
            MaxRes::P1080 => "1080p",
            MaxRes::P720 => "720p",
        }
    }

    /// The fixed height limit in pixels; `None` for `Auto` and `Native`.
    pub fn height_cap(self) -> Option<u32> {
        match self {
            MaxRes::Auto | MaxRes::Native => None,
            MaxRes::P1440 => Some(1440),
            MaxRes::P1080 => Some(1080),
            MaxRes::P720 => Some(720),
        }
    }

    pub(crate) fn to_wire(self) -> u8 {
        match self {
            MaxRes::Auto => 0,
            MaxRes::Native => 1,
            MaxRes::P1440 => 2,
            MaxRes::P1080 => 3,
            MaxRes::P720 => 4,
        }
    }

    pub(crate) fn from_wire(v: u8) -> Option<MaxRes> {
        MaxRes::ALL.get(v as usize).copied()
    }
}
