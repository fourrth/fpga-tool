//! Application layer for the `fpga` tool.
//!
//! Owns project discovery, use cases, and the capability contracts that
//! adapters implement. It does not construct adapters or render CLI output.
#![forbid(unsafe_code)]

pub mod app;
pub mod dev;
pub mod dev_codec;
pub mod devgen;
pub mod error;
pub mod project;
pub mod services;
pub(crate) mod templates;

pub use app::{
    App, BuildReport, CheckReport, CreatedProject, DoctorReport, RunReport, TestSummary, ToolStatus,
};
pub use dev::{command_list, invoke as dev_invoke, ports as dev_ports, DevReport};
pub use dev_codec::{
    build_request, decode_response, parse_field_args, DevResponse, FieldValue, FieldValues,
};
pub use error::{Error, Result};
pub use project::{ArtifactPaths, Project, Test};
pub use services::{
    BitstreamRequest, BitstreamWriter, ImplRequest, LintReport, LintRequest, Linter, PlaceRouter,
    ProgramReport, ProgramRequest, Programmer, SerialConfig, SerialConnection, SerialPortInfo,
    SerialTransport, Services, Simulator, StageReport, SynthRequest, Synthesizer, TestReport,
    TestRequest, ToolInfo,
};
