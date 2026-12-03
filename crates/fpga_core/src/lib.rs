//! Core domain layer for the `fpga` tool.
//!
//! This crate owns the vendor-neutral rules:
//!
//! - manifest and project-layout rules
//! - board support packages
//! - language and standard classification
//! - build stages, diagnostics, and failure policy data
//!
//! It must stay pure: no process spawning, filesystem access, CLI parsing,
//! serial ports, or vendor-tool names.
#![forbid(unsafe_code)]

pub mod board;
pub mod dev;
pub mod diagnostic;
pub mod error;
pub mod language;
pub mod manifest;
pub mod stage;

pub use board::{Board, BASYS3};
pub use dev::{CountSpec, DevCommand, DevConfig, DevField, FieldCount, FieldType};
pub use diagnostic::{Diagnostic, Severity, Timing, Utilization};
pub use error::{Error, Result};
pub use language::{Language, LanguageConfig, SourceFile};
pub use manifest::{Manifest, ProjectSection};
pub use stage::Stage;
