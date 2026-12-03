//! Language and standard classification.
//!
//! The tool never parses HDL. It classifies files by extension and passes the
//! language/standard to adapters, which translate them to native tool flags.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{Error, Result};

/// HDL language of a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Verilog,
    SystemVerilog,
    Vhdl,
}

impl Language {
    /// Classify a path by extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "v" => Some(Self::Verilog),
            "sv" => Some(Self::SystemVerilog),
            "vhd" | "vhdl" => Some(Self::Vhdl),
            _ => None,
        }
    }

    /// Include/header files are not compilation units.
    pub fn is_include(path: &Path) -> bool {
        matches!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase())
                .as_deref(),
            Some("vh" | "svh")
        )
    }

    /// True for languages v0.1 can process end to end.
    pub fn is_supported(self) -> bool {
        matches!(self, Self::Verilog | Self::SystemVerilog)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Verilog => "Verilog",
            Self::SystemVerilog => "SystemVerilog",
            Self::Vhdl => "VHDL",
        }
    }
}

/// A compilation-unit source file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    pub path: PathBuf,
    pub language: Language,
}

impl SourceFile {
    /// Build a source file from a path, or `None` if the extension is not HDL.
    pub fn new(path: PathBuf) -> Option<Self> {
        let language = Language::from_path(&path)?;
        Some(Self { path, language })
    }
}

/// Per-language standard configuration from `fpga.toml`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LanguageConfig {
    pub verilog: Option<String>,
    pub systemverilog: Option<String>,
    pub vhdl: Option<String>,
}

impl LanguageConfig {
    /// Validate configured standards and return a human-readable summary.
    pub fn validate(&self) -> Result<()> {
        if let Some(standard) = &self.verilog {
            if !matches!(standard.as_str(), "1995" | "2001" | "2005") {
                return Err(Error::Language(format!(
                    "unsupported Verilog standard '{standard}' (expected 1995, 2001, or 2005)"
                )));
            }
        }
        if let Some(standard) = &self.systemverilog {
            if !matches!(
                standard.as_str(),
                "2005" | "2009" | "2012" | "2017" | "2023"
            ) {
                return Err(Error::Language(format!(
                    "unsupported SystemVerilog standard '{standard}' \
                     (expected 2005, 2009, 2012, 2017, or 2023)"
                )));
            }
        }
        if let Some(standard) = &self.vhdl {
            if !matches!(standard.as_str(), "87" | "93" | "2002" | "2008" | "2019") {
                return Err(Error::Language(format!(
                    "unsupported VHDL standard '{standard}' \
                     (expected 87, 93, 2002, 2008, or 2019)"
                )));
            }
        }
        Ok(())
    }

    /// Standard for a language, falling back to a v0.1 default.
    pub fn standard_for(&self, language: Language) -> String {
        match language {
            Language::Verilog => self.verilog.clone().unwrap_or_else(|| "2005".to_string()),
            Language::SystemVerilog => self
                .systemverilog
                .clone()
                .unwrap_or_else(|| "2017".to_string()),
            Language::Vhdl => self.vhdl.clone().unwrap_or_else(|| "2008".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_extensions() {
        assert_eq!(
            Language::from_path(Path::new("rtl/top.sv")),
            Some(Language::SystemVerilog)
        );
        assert_eq!(
            Language::from_path(Path::new("rtl/top.v")),
            Some(Language::Verilog)
        );
        assert_eq!(
            Language::from_path(Path::new("rtl/top.vhd")),
            Some(Language::Vhdl)
        );
        assert_eq!(Language::from_path(Path::new("rtl/readme.md")), None);
    }

    #[test]
    fn detects_include_files() {
        assert!(Language::is_include(Path::new("rtl/defs.svh")));
        assert!(Language::is_include(Path::new("rtl/defs.vh")));
        assert!(!Language::is_include(Path::new("rtl/top.sv")));
    }

    #[test]
    fn defaults_standards() {
        let config = LanguageConfig::default();
        assert_eq!(config.standard_for(Language::Verilog), "2005");
        assert_eq!(config.standard_for(Language::SystemVerilog), "2017");
        assert_eq!(config.standard_for(Language::Vhdl), "2008");
    }

    #[test]
    fn rejects_bad_standard() {
        let config = LanguageConfig {
            systemverilog: Some("1999".to_string()),
            ..LanguageConfig::default()
        };
        assert!(config.validate().is_err());
    }
}
