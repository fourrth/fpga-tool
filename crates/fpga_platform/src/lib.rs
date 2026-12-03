//! Portable host-process and path helpers for the `fpga` tool.
//!
//! The vendor setup scripts must be evaluated by a shell once; this crate
//! captures the resulting environment, finds executables on the captured
//! `PATH`, and runs tools directly with `std::process::Command`.

#![forbid(unsafe_code)]

pub mod env;
pub mod paths;
pub mod program;

pub use env::ToolchainEnv;
pub use paths::{absolute_path, tcl_path};
pub use program::{find_in_path, find_program};
