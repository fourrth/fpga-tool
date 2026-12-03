//! openFPGALoader adapter: JTAG programming.
//!
//! It owns the programmer command and device detection. It does not build and
//! does not choose which programmer the user should use.

#![forbid(unsafe_code)]

use std::fs;
use std::process::Command;

use fpga_app::{Error, ProgramReport, ProgramRequest, Programmer, Result, ToolInfo};
use fpga_core::Board;
use fpga_platform::find_program;

/// openFPGALoader adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct OpenFpgaLoaderAdapter;

impl OpenFpgaLoaderAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl Programmer for OpenFpgaLoaderAdapter {
    fn probe(&self) -> ToolInfo {
        let Some(loader) = find_program("openFPGALoader") else {
            return ToolInfo::missing("openFPGALoader", "not found on PATH");
        };
        match Command::new(&loader).arg("--version").output() {
            Ok(output) if output.status.success() => {
                let text = String::from_utf8_lossy(&output.stdout);
                let version = text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_start_matches("openFPGALoader ")
                    .to_string();
                ToolInfo::available("openFPGALoader", Some(version))
            }
            Ok(output) => ToolInfo::missing(
                "openFPGALoader",
                format!("--version failed (exit {})", output.status),
            ),
            Err(error) => ToolInfo::missing("openFPGALoader", format!("not found: {error}")),
        }
    }

    fn program(&self, request: &ProgramRequest) -> Result<ProgramReport> {
        if let Some(parent) = request.log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let loader = find_program("openFPGALoader")
            .ok_or_else(|| Error::Tool("openFPGALoader not found on PATH".to_string()))?;
        let output = Command::new(&loader)
            .args(["-b", &request.programmer_board])
            .arg(&request.bitstream)
            .output()
            .map_err(|error| Error::Tool(format!("failed to run openFPGALoader: {error}")))?;
        let text = combine_output(&output);
        let _ = fs::write(&request.log_path, &text);

        if !output.status.success() {
            let hint = if text.contains("unable to open ftdi device")
                || text.contains("device not found")
            {
                "\nno board detected: check the USB cable, board power, and udev permissions (`fpga doctor`)"
            } else {
                ""
            };
            let code = output
                .status
                .code()
                .map(|code| code.to_string())
                .unwrap_or_else(|| "terminated".to_string());
            return Err(Error::Tool(format!(
                "openFPGALoader failed (exit {code}){hint}; see {}\n{}",
                request.log_path.display(),
                tail(&text, 20)
            )));
        }

        Ok(ProgramReport {
            message: format!(
                "Programmed {} with {}",
                request.board_id,
                request.bitstream.display()
            ),
            output: text,
            log_path: Some(request.log_path.clone()),
        })
    }

    fn detect(&self, board: &Board) -> Result<String> {
        let loader = find_program("openFPGALoader")
            .ok_or_else(|| Error::Tool("openFPGALoader not found on PATH".to_string()))?;
        let output = Command::new(&loader)
            .args(["-b", board.programmer_board, "--detect"])
            .output()
            .map_err(|error| Error::Tool(format!("failed to run openFPGALoader: {error}")))?;
        let text = combine_output(&output);
        if !output.status.success() {
            return Err(Error::Tool(format!(
                "no board detected: {}",
                tail(&text, 5)
            )));
        }
        Ok(text)
    }
}

fn combine_output(output: &std::process::Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    text
}

fn tail(text: &str, lines: usize) -> String {
    let collected: Vec<&str> = text.lines().collect();
    let start = collected.len().saturating_sub(lines);
    collected[start..].join("\n")
}
