//! Capability contracts between the application and concrete adapters.

use std::path::PathBuf;
use std::time::Duration;

use fpga_core::{Board, Diagnostic, SourceFile, Timing, Utilization};

use crate::error::Result;

/// Version/availability of a tool.
#[derive(Debug, Clone)]
pub struct ToolInfo {
    pub name: String,
    pub version: Option<String>,
    pub detail: Option<String>,
    pub available: bool,
}

impl ToolInfo {
    pub fn available(name: impl Into<String>, version: impl Into<Option<String>>) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            detail: None,
            available: true,
        }
    }

    pub fn missing(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: None,
            detail: Some(detail.into()),
            available: false,
        }
    }
}

/// Files and options for a lint run.
#[derive(Debug, Clone)]
pub struct LintRequest {
    pub sources: Vec<SourceFile>,
    pub includes: Vec<PathBuf>,
    pub cwd: PathBuf,
    /// Verilator language standard, e.g. "2017" or "2005".
    pub standard: String,
    pub log_path: PathBuf,
    pub work_dir: PathBuf,
}

/// A single testbench build/run request.
#[derive(Debug, Clone)]
pub struct TestRequest {
    pub sources: Vec<SourceFile>,
    pub includes: Vec<PathBuf>,
    pub testbench: SourceFile,
    pub tb_top: String,
    pub work_dir: PathBuf,
    pub cwd: PathBuf,
    pub wave: bool,
    pub standard: String,
}

/// Vivado synthesis request.
#[derive(Debug, Clone)]
pub struct SynthRequest {
    pub sources: Vec<SourceFile>,
    pub constraints: Vec<PathBuf>,
    pub includes: Vec<PathBuf>,
    pub top: String,
    pub part: String,
    pub work_dir: PathBuf,
    pub tcl_path: PathBuf,
    pub log_path: PathBuf,
    pub checkpoint_path: PathBuf,
    pub report_path: PathBuf,
}

/// Vivado implementation request.
#[derive(Debug, Clone)]
pub struct ImplRequest {
    pub synth_checkpoint: PathBuf,
    pub routed_checkpoint: PathBuf,
    pub timing_report: PathBuf,
    pub utilization_report: PathBuf,
    pub work_dir: PathBuf,
    pub tcl_path: PathBuf,
    pub log_path: PathBuf,
}

/// Vivado bitstream request.
#[derive(Debug, Clone)]
pub struct BitstreamRequest {
    pub routed_checkpoint: PathBuf,
    pub bitstream_path: PathBuf,
    pub timing_report: PathBuf,
    pub work_dir: PathBuf,
    pub tcl_path: PathBuf,
    pub log_path: PathBuf,
}

/// Programming request.
#[derive(Debug, Clone)]
pub struct ProgramRequest {
    pub bitstream: PathBuf,
    pub board_id: String,
    pub programmer_board: String,
    pub log_path: PathBuf,
}

/// Lint results.
#[derive(Debug, Clone)]
pub struct LintReport {
    pub diagnostics: Vec<Diagnostic>,
    pub output: String,
    pub log_path: Option<PathBuf>,
}

impl LintReport {
    pub fn errors(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diag| diag.severity == fpga_core::Severity::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diag| diag.severity == fpga_core::Severity::Warning)
            .count()
    }
}

/// One testbench result.
#[derive(Debug, Clone)]
pub struct TestReport {
    pub name: String,
    pub passed: bool,
    pub duration: Duration,
    pub output: String,
    pub log_path: Option<PathBuf>,
    pub wave_path: Option<PathBuf>,
}

/// A build stage result.
#[derive(Debug, Clone)]
pub struct StageReport {
    pub diagnostics: Vec<Diagnostic>,
    pub timing: Option<Timing>,
    pub utilization: Option<Utilization>,
    pub artifacts: Vec<PathBuf>,
    pub output: String,
    pub log_path: Option<PathBuf>,
}

impl StageReport {
    pub fn empty() -> Self {
        Self {
            diagnostics: Vec::new(),
            timing: None,
            utilization: None,
            artifacts: Vec::new(),
            output: String::new(),
            log_path: None,
        }
    }
}

/// Programming result.
#[derive(Debug, Clone)]
pub struct ProgramReport {
    pub message: String,
    pub output: String,
    pub log_path: Option<PathBuf>,
}

/// Linter capability.
pub trait Linter {
    fn probe(&self) -> ToolInfo;
    fn lint(&self, request: &LintRequest) -> Result<LintReport>;
}

/// Simulator capability.
pub trait Simulator {
    fn probe(&self) -> ToolInfo;
    fn run(&self, request: &TestRequest) -> Result<TestReport>;
}

/// Synthesizer capability.
pub trait Synthesizer {
    fn probe(&self) -> ToolInfo;
    fn synth(&self, request: &SynthRequest) -> Result<StageReport>;
}

/// Place-and-route capability.
pub trait PlaceRouter {
    fn probe(&self) -> ToolInfo;
    fn place_route(&self, request: &ImplRequest) -> Result<StageReport>;
}

/// Bitstream generation capability.
pub trait BitstreamWriter {
    fn probe(&self) -> ToolInfo;
    fn bitstream(&self, request: &BitstreamRequest) -> Result<StageReport>;
}

/// A serial port discovered on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialPortInfo {
    pub device: String,
    pub description: String,
    pub vid: Option<u16>,
    pub pid: Option<u16>,
    pub interface: Option<u8>,
    pub serial_number: Option<String>,
}

/// Serial open configuration.
#[derive(Debug, Clone)]
pub struct SerialConfig {
    pub port: String,
    pub baud: u32,
    pub timeout_ms: u64,
}

/// Open serial connection.
pub trait SerialConnection: Send {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize>;
    fn write_all(&mut self, buffer: &[u8]) -> std::io::Result<()>;
    fn flush(&mut self) -> std::io::Result<()>;
}

/// Serial transport capability.
pub trait SerialTransport {
    fn probe(&self) -> ToolInfo;
    fn ports(&self) -> Result<Vec<SerialPortInfo>>;
    fn open(&self, config: &SerialConfig) -> Result<Box<dyn SerialConnection>>;
}

/// Programmer capability.
pub trait Programmer {
    fn probe(&self) -> ToolInfo;
    fn program(&self, request: &ProgramRequest) -> Result<ProgramReport>;
    /// Detect a connected board; returns a human-readable device string.
    fn detect(&self, board: &Board) -> Result<String>;
}

/// Concrete capabilities used by the application.
pub struct Services {
    pub linter: Box<dyn Linter>,
    pub simulator: Box<dyn Simulator>,
    pub synthesizer: Box<dyn Synthesizer>,
    pub place_router: Box<dyn PlaceRouter>,
    pub bitstream_writer: Box<dyn BitstreamWriter>,
    pub programmer: Box<dyn Programmer>,
    pub serial: Option<Box<dyn SerialTransport>>,
}

impl Services {
    pub fn new(
        linter: Box<dyn Linter>,
        simulator: Box<dyn Simulator>,
        synthesizer: Box<dyn Synthesizer>,
        place_router: Box<dyn PlaceRouter>,
        bitstream_writer: Box<dyn BitstreamWriter>,
        programmer: Box<dyn Programmer>,
    ) -> Self {
        Self {
            linter,
            simulator,
            synthesizer,
            place_router,
            bitstream_writer,
            programmer,
            serial: None,
        }
    }
}
