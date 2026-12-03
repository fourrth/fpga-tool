//! Application errors.

use std::path::PathBuf;

use fpga_core::{Diagnostic, Error as CoreError};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Usage(String),
    #[error("dev: {0}")]
    Dev(String),
    #[error("{0}")]
    Tool(String),
    #[error(
        "timing not met: WNS {wns_ns:.3} ns; use --allow-timing-fail to write the bitstream anyway"
    )]
    TimingFailure { wns_ns: f64 },
    #[error("missing {0}; run `{1}` first")]
    MissingPrerequisite(String, &'static str),
    #[error("timing report has no WNS; check the clock constraints")]
    TimingUnavailable,
    #[error("no testbenches found in {0} (expected *_tb.sv)")]
    NoTests(String),
    #[error("no testbench matched '{0}'")]
    NoMatchingTest(String),
    #[error("not an fpga project: no fpga.toml found; run `fpga init` or `fpga new`")]
    NotAProject,
    #[error("project already exists: {0}")]
    AlreadyExists(PathBuf),
    #[error("lint failed with {0} error(s)")]
    LintFailed(usize),
    #[error("lint failed")]
    LintFailedWith(Vec<Diagnostic>),
}

pub type Result<T> = std::result::Result<T, Error>;
