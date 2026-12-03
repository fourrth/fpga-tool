//! One-time capture of a vendor toolchain environment.
//!
//! `settings64.sh` / `settings64.bat` mutate the shell environment. A child
//! process cannot mutate the Rust process, so we ask the vendor shell to
//! evaluate the script once and print the resulting environment. All actual
//! tool invocations are then direct `std::process::Command` calls with that
//! environment.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::fs;

use crate::program::find_in_path;

/// Captured environment variables from a vendor setup script.
#[derive(Debug, Clone, Default)]
pub struct ToolchainEnv {
    vars: Vec<(String, String)>,
}

impl ToolchainEnv {
    /// Evaluate a vendor setup script once and capture its environment.
    pub fn capture(settings: &Path) -> io::Result<Self> {
        capture_impl(settings)
    }

    /// Apply the captured environment to a child process.
    pub fn apply(&self, command: &mut Command) {
        for (key, value) in &self.vars {
            command.env(key, value);
        }
    }

    /// Case-insensitive lookup (Windows environment names are case-insensitive).
    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.as_str())
    }

    /// Captured `PATH`.
    pub fn path(&self) -> Option<&str> {
        self.get("PATH")
    }

    /// Find an executable using the captured `PATH`.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let path = self.path()?;
        find_in_path(name, std::ffi::OsStr::new(path))
    }
}

#[cfg(unix)]
fn capture_impl(settings: &Path) -> io::Result<ToolchainEnv> {
    let output = Command::new("bash")
        .args(["-c", "source \"$1\" >/dev/null 2>&1; env -0", "bash"])
        .arg(settings)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "failed to source {} (exit {})",
            settings.display(),
            output.status
        )));
    }
    Ok(ToolchainEnv {
        vars: parse_env0(&output.stdout),
    })
}

#[cfg(windows)]
fn capture_impl(settings: &Path) -> io::Result<ToolchainEnv> {
    // A temporary batch file avoids nested-quote problems in `cmd /C`.
    let batch = std::env::temp_dir().join(format!("fpga_env_{}.bat", std::process::id()));
    let body = format!(
        "@echo off\r\ncall \"{}\" >nul\r\nset\r\n",
        settings.display()
    );
    fs::write(&batch, body)?;
    let output = Command::new("cmd").args(["/C"]).arg(&batch).output()?;
    let _ = fs::remove_file(&batch);
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "failed to call {} (exit {})",
            settings.display(),
            output.status
        )));
    }
    Ok(ToolchainEnv {
        vars: parse_set(&output.stdout),
    })
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_env0(bytes: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(bytes)
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| entry.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_set(bytes: &[u8]) -> Vec<(String, String)> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.is_empty() && !line.starts_with('='))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nul_delimited_environment() {
        let vars = parse_env0(b"PATH=/usr/bin\0FOO=bar=baz\0");
        assert_eq!(vars.len(), 2);
        assert_eq!(vars[0].0, "PATH");
        assert_eq!(vars[1].1, "bar=baz");
    }

    #[test]
    fn parses_windows_set_output() {
        let vars = parse_set(b"Path=C:\\Windows\r\nFOO=bar\r\n=C:=C:\\\r\n");
        assert_eq!(vars.len(), 2);
        assert_eq!(vars[0].0, "Path");
        assert_eq!(vars[1].1, "bar");
    }

    #[cfg(unix)]
    #[test]
    fn captures_a_sourced_environment() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.sh");
        let mut file = std::fs::File::create(&settings).unwrap();
        writeln!(file, "export FPGA_TEST_VAR=hello").unwrap();

        let env = ToolchainEnv::capture(&settings).unwrap();
        assert_eq!(env.get("FPGA_TEST_VAR"), Some("hello"));
    }
}
