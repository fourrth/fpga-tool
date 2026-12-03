//! Core errors.

use std::path::PathBuf;

/// Domain errors. Adapter/tool failures live in `fpga_app`.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("manifest error: {0}")]
    Manifest(String),
    #[error("unknown board '{0}' (supported: {1})")]
    UnknownBoard(String, String),
    #[error("invalid project: {0}")]
    Project(String),
    #[error("unsupported language/standard: {0}")]
    Language(String),
    #[error("VHDL is not supported in v0.1 (found {0})")]
    VhdlUnsupported(PathBuf),
}

pub type Result<T> = std::result::Result<T, Error>;
