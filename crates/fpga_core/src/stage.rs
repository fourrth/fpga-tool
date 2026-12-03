//! Build stages.

/// A stage in the v0.1 build flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Check,
    Synth,
    Impl,
    Bitstream,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Synth => "synth",
            Self::Impl => "impl",
            Self::Bitstream => "bitstream",
        }
    }
}
