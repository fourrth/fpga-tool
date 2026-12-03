//! `fpga.toml` manifest.

use serde::Deserialize;

use crate::board::Board;
use crate::dev::DevConfig;
use crate::error::{Error, Result};
use crate::language::LanguageConfig;

/// Parsed project manifest.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub project: ProjectSection,
    #[serde(default)]
    pub languages: LanguageConfig,
    #[serde(default)]
    pub dev: Option<DevConfig>,
}

/// The `[project]` table.
#[derive(Debug, Clone, Deserialize)]
pub struct ProjectSection {
    pub name: String,
    pub board: String,
    pub top: String,
}

impl Manifest {
    /// Parse and validate a manifest from TOML text.
    pub fn parse(text: &str) -> Result<Self> {
        let manifest: Self =
            toml::from_str(text).map_err(|err| Error::Manifest(err.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validate manifest invariants.
    pub fn validate(&self) -> Result<()> {
        if self.project.name.trim().is_empty() {
            return Err(Error::Manifest(
                "project.name must not be empty".to_string(),
            ));
        }
        if self.project.top.trim().is_empty() {
            return Err(Error::Manifest("project.top must not be empty".to_string()));
        }
        Board::by_name(&self.project.board).ok_or_else(|| {
            Error::UnknownBoard(self.project.board.clone(), Board::supported_names())
        })?;
        self.languages.validate()?;
        if let Some(dev) = &self.dev {
            dev.validate()?;
        }
        Ok(())
    }

    /// Render the minimal v0.1 manifest for a new/initialized project.
    pub fn render(name: &str, board: &str, top: &str) -> String {
        format!(
            "[project]\n\
             name = \"{name}\"\n\
             board = \"{board}\"\n\
             top = \"{top}\"\n\
             \n\
             [languages]\n\
             systemverilog = \"2017\"\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
[project]
name = "blink"
board = "basys3"
top = "top"

[languages]
systemverilog = "2017"
"#;

    #[test]
    fn parses_valid_manifest() {
        let manifest = Manifest::parse(VALID).expect("valid manifest");
        assert_eq!(manifest.project.name, "blink");
        assert_eq!(manifest.project.board, "basys3");
        assert_eq!(manifest.project.top, "top");
        assert_eq!(manifest.languages.systemverilog.as_deref(), Some("2017"));
    }

    #[test]
    fn rejects_unknown_board() {
        let text = VALID.replace("basys3", "unknown");
        let error = Manifest::parse(&text).expect_err("unknown board");
        assert!(matches!(error, Error::UnknownBoard(_, _)));
    }

    #[test]
    fn rejects_empty_top() {
        let text = VALID.replace("top = \"top\"", "top = \"\"");
        assert!(Manifest::parse(&text).is_err());
    }

    #[test]
    fn rejects_missing_project() {
        assert!(Manifest::parse("[languages]\n").is_err());
    }

    #[test]
    fn renders_a_round_trip_manifest() {
        let text = Manifest::render("demo", "basys3", "top");
        let manifest = Manifest::parse(&text).expect("rendered manifest");
        assert_eq!(manifest.project.name, "demo");
    }
}
