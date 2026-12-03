//! Verilator adapter: linting and simulation.
//!
//! It owns Verilator command construction, diagnostic parsing, and testbench
//! compilation/running. It does not decide test discovery or pass/fail policy.

#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use fpga_app::{
    Error, LintReport, LintRequest, Linter, Result, Simulator, TestReport, TestRequest, ToolInfo,
};
use fpga_core::{Diagnostic, SourceFile};
use fpga_platform::find_program;

/// Verilator adapter.
#[derive(Debug, Clone, Copy, Default)]
pub struct VerilatorAdapter;

impl VerilatorAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl Linter for VerilatorAdapter {
    fn probe(&self) -> ToolInfo {
        probe_verilator()
    }

    fn lint(&self, request: &LintRequest) -> Result<LintReport> {
        let args = lint_args(request);
        let verilator = find_program("verilator")
            .ok_or_else(|| Error::Tool("verilator not found on PATH".to_string()))?;
        let output = Command::new(&verilator)
            .args(&args)
            .current_dir(&request.cwd)
            .output()
            .map_err(|error| Error::Tool(format!("failed to run verilator: {error}")))?;
        let text = combine_output(&output);
        let _ = fs::write(&request.log_path, &text);

        let mut diagnostics = parse_diagnostics(&text);
        if !output.status.success()
            && diagnostics
                .iter()
                .all(|d| d.severity != fpga_core::Severity::Error)
        {
            diagnostics.push(Diagnostic::error(format!(
                "verilator failed (exit {})",
                output.status
            )));
        }
        Ok(LintReport {
            diagnostics,
            output: text,
            log_path: Some(request.log_path.clone()),
        })
    }
}

impl Simulator for VerilatorAdapter {
    fn probe(&self) -> ToolInfo {
        probe_verilator()
    }

    fn run(&self, request: &TestRequest) -> Result<TestReport> {
        fs::create_dir_all(&request.work_dir)?;
        let obj_dir = request.work_dir.join("obj");
        let compile_log = request.work_dir.join("compile.log");
        let run_log = request.work_dir.join("run.log");

        let args = compile_args(request, &obj_dir);
        let verilator = find_program("verilator")
            .ok_or_else(|| Error::Tool("verilator not found on PATH".to_string()))?;
        let compile = Command::new(&verilator)
            .args(&args)
            .current_dir(&request.cwd)
            .output()
            .map_err(|error| Error::Tool(format!("failed to run verilator: {error}")))?;
        let compile_text = combine_output(&compile);
        let _ = fs::write(&compile_log, &compile_text);
        if !compile.status.success() {
            return Err(Error::Tool(format!(
                "Verilator compile failed for {} (see {})\n{}",
                request.tb_top,
                compile_log.display(),
                tail(&compile_text, 20)
            )));
        }

        let binary = if cfg!(windows) {
            obj_dir.join("sim.exe")
        } else {
            obj_dir.join("sim")
        };
        let started = Instant::now();
        let run = Command::new(&binary)
            .current_dir(&request.cwd)
            .output()
            .map_err(|error| Error::Tool(format!("failed to run simulation binary: {error}")))?;
        let duration = started.elapsed();
        let run_text = combine_output(&run);
        let _ = fs::write(&run_log, &run_text);

        let wave_path = if request.wave {
            find_wave(&request.cwd, &request.work_dir)
        } else {
            None
        };

        Ok(TestReport {
            name: request.tb_top.clone(),
            passed: run.status.success(),
            duration,
            output: run_text,
            log_path: Some(run_log),
            wave_path,
        })
    }
}

fn probe_verilator() -> ToolInfo {
    let Some(verilator) = find_program("verilator") else {
        return ToolInfo::missing("verilator", "not found on PATH");
    };
    match Command::new(&verilator).arg("--version").output() {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            let version = text
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .strip_prefix("Verilator ")
                .unwrap_or("")
                .to_string();
            ToolInfo::available("verilator", Some(version))
        }
        Ok(output) => ToolInfo::missing(
            "verilator",
            format!("--version failed (exit {})", output.status),
        ),
        Err(error) => ToolInfo::missing("verilator", format!("not found: {error}")),
    }
}

fn lint_args(request: &LintRequest) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--lint-only".into(),
        "-Wall".into(),
        "-Wno-fatal".into(),
        "--language".into(),
        language_flag(&request.sources, None, &request.standard).into(),
    ];
    for include in &request.includes {
        args.push(OsString::from(format!("-I{}", include.display())));
    }
    for source in &request.sources {
        args.push(source.path.clone().into_os_string());
    }
    args
}

fn compile_args(request: &TestRequest, obj_dir: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--binary".into(),
        "--trace".into(),
        "-Wall".into(),
        "-Wno-fatal".into(),
        "--language".into(),
        language_flag(
            &request.sources,
            Some(&request.testbench),
            &request.standard,
        )
        .into(),
        "--Mdir".into(),
        obj_dir.as_os_str().to_owned(),
        "-o".into(),
        "sim".into(),
    ];
    for include in &request.includes {
        args.push(OsString::from(format!("-I{}", include.display())));
    }
    for source in &request.sources {
        args.push(source.path.clone().into_os_string());
    }
    args.push(request.testbench.path.clone().into_os_string());
    args.push("--top-module".into());
    args.push(request.tb_top.clone().into());
    args
}

fn language_flag(sources: &[SourceFile], testbench: Option<&SourceFile>, standard: &str) -> String {
    let has_systemverilog = sources
        .iter()
        .any(|source| source.language == fpga_core::Language::SystemVerilog)
        || testbench
            .map(|test| test.language == fpga_core::Language::SystemVerilog)
            .unwrap_or(false);
    if has_systemverilog {
        format!("1800-{standard}")
    } else {
        format!("1364-{standard}")
    }
}

fn parse_diagnostics(text: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix('%') else {
            continue;
        };
        let Some((kind, payload)) = rest.split_once(':') else {
            continue;
        };
        let severity = if kind.starts_with("Error") {
            fpga_core::Severity::Error
        } else if kind.starts_with("Warning") {
            fpga_core::Severity::Warning
        } else if kind.starts_with("Info") || kind.starts_with("Note") {
            fpga_core::Severity::Info
        } else {
            continue;
        };
        let payload = payload.trim();
        if payload.starts_with("Exiting due to") {
            continue;
        }
        let mut parts = payload.splitn(4, ':');
        let file = parts.next().unwrap_or("").trim();
        let line_no = parts
            .next()
            .and_then(|part| part.trim().parse::<u32>().ok());
        let mut column = None;
        let mut message = payload.to_string();
        if let Some(line_no) = line_no {
            if let Some(next) = parts.next() {
                if let Ok(column_no) = next.trim().parse::<u32>() {
                    column = Some(column_no);
                    message = parts.next().unwrap_or("").trim().to_string();
                } else {
                    message = next.trim().to_string();
                }
            }
            let mut diagnostic = Diagnostic {
                severity,
                message,
                file: Some(PathBuf::from(file)),
                line: Some(line_no),
                column,
            };
            if file.is_empty() {
                diagnostic.file = None;
                diagnostic.line = None;
                diagnostic.column = None;
            }
            diagnostics.push(diagnostic);
        } else {
            diagnostics.push(Diagnostic {
                severity,
                message,
                file: None,
                line: None,
                column: None,
            });
        }
    }
    diagnostics
}

fn find_wave(cwd: &Path, work_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        cwd.join("target/wave.vcd"),
        cwd.join("build/wave.vcd"),
        cwd.join("wave.vcd"),
        work_dir.join("wave.vcd"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

fn combine_output(output: &std::process::Output) -> String {
    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    if !output.stderr.is_empty() {
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    text
}

fn tail(text: &str, lines: usize) -> String {
    let collected: Vec<&str> = text.lines().collect();
    let start = collected.len().saturating_sub(lines);
    collected[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use fpga_core::{Language, SourceFile};

    fn source(path: &str, language: Language) -> SourceFile {
        SourceFile {
            path: PathBuf::from(path),
            language,
        }
    }

    #[test]
    fn maps_systemverilog_language() {
        let sources = vec![source("rtl/top.sv", Language::SystemVerilog)];
        assert_eq!(language_flag(&sources, None, "2017"), "1800-2017");
    }

    #[test]
    fn maps_verilog_language() {
        let sources = vec![source("rtl/top.v", Language::Verilog)];
        assert_eq!(language_flag(&sources, None, "2005"), "1364-2005");
    }

    #[test]
    fn parses_verilator_diagnostics() {
        let text = "\
%Error: rtl/top.sv:12:5: syntax error
%Warning-WIDTH: rtl/top.sv:3:1: width mismatch
";
        let diagnostics = parse_diagnostics(text);
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].severity, fpga_core::Severity::Error);
        assert_eq!(diagnostics[0].file, Some(PathBuf::from("rtl/top.sv")));
        assert_eq!(diagnostics[0].line, Some(12));
        assert_eq!(diagnostics[0].column, Some(5));
        assert_eq!(diagnostics[1].severity, fpga_core::Severity::Warning);
    }

    #[test]
    fn lint_args_include_nonfatal_flags_and_sources() {
        let request = LintRequest {
            sources: vec![source("rtl/top.sv", Language::SystemVerilog)],
            includes: vec![PathBuf::from("rtl")],
            cwd: PathBuf::from("."),
            standard: "2017".to_string(),
            log_path: PathBuf::from("target/logs/check.log"),
            work_dir: PathBuf::from("target/lint"),
        };
        let args: Vec<String> = lint_args(&request)
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"--lint-only".to_string()));
        assert!(args.contains(&"-Wno-fatal".to_string()));
        assert!(args.contains(&"1800-2017".to_string()));
        assert!(args.contains(&"rtl/top.sv".to_string()));
    }
}
