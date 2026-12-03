//! Normalized diagnostics and report data.

use std::path::PathBuf;

/// Severity of a tool diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// A normalized diagnostic from a tool.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub file: Option<PathBuf>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
            file: None,
            line: None,
            column: None,
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
            file: None,
            line: None,
            column: None,
        }
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Info,
            message: message.into(),
            file: None,
            line: None,
            column: None,
        }
    }

    pub fn at(mut self, file: PathBuf, line: u32, column: Option<u32>) -> Self {
        self.file = Some(file);
        self.line = Some(line);
        self.column = column;
        self
    }
}

/// Timing summary for an implemented design.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    /// Worst negative slack in ns. Negative means timing failed.
    pub wns_ns: f64,
}

impl Timing {
    pub fn passed(self) -> bool {
        self.wns_ns >= 0.0
    }
}

/// Resource utilization summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Utilization {
    pub luts: Option<u32>,
    pub registers: Option<u32>,
    pub dsps: Option<u32>,
}
