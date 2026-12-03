//! Vivado adapter: build stages, xsim/xvlog, and Hardware Manager programming.
//!
//! The adapter owns Vivado discovery, environment capture, Tcl generation,
//! batch invocation, and report parsing. It does not decide stage order or
//! timing policy; those live in `fpga_app`.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Instant;

use fpga_app::{
    BitstreamRequest, BitstreamWriter, Error, ImplRequest, LintReport, LintRequest, Linter,
    PlaceRouter, ProgramReport, ProgramRequest, Programmer, Result, Simulator, StageReport,
    SynthRequest, Synthesizer, TestReport, TestRequest, ToolInfo,
};
use fpga_core::{Board, Diagnostic, Language, Timing, Utilization};
use fpga_platform::{find_program, tcl_path, ToolchainEnv};

#[derive(Debug, Clone)]
struct VivadoTool {
    env: Option<ToolchainEnv>,
    vivado: PathBuf,
}

/// Vivado adapter.
#[derive(Debug, Clone, Default)]
pub struct VivadoAdapter {
    tool: Option<VivadoTool>,
    detail: Option<String>,
}

impl VivadoAdapter {
    pub fn new() -> Self {
        match discover_tool() {
            Ok(tool) => Self {
                tool: Some(tool),
                detail: None,
            },
            Err(detail) => Self {
                tool: None,
                detail: Some(detail),
            },
        }
    }

    fn tool(&self) -> Result<&VivadoTool> {
        self.tool.as_ref().ok_or_else(|| {
            Error::Tool(
                self.detail
                    .clone()
                    .unwrap_or_else(|| "Vivado not found".to_string()),
            )
        })
    }

    fn base_command(&self, program: &Path) -> Command {
        let mut command = if is_windows_batch(program) {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(program);
            command
        } else {
            Command::new(program)
        };
        if let Some(tool) = &self.tool {
            if let Some(env) = &tool.env {
                env.apply(&mut command);
            }
        }
        command
    }

    fn tool_path(&self, name: &str) -> Result<PathBuf> {
        if let Some(tool) = &self.tool {
            if name == "vivado" {
                return Ok(tool.vivado.clone());
            }
            if let Some(env) = &tool.env {
                if let Some(path) = env.find(name) {
                    return Ok(path);
                }
            }
            if let Some(bin) = tool.vivado.parent() {
                for candidate in [
                    format!("{name}.bat"),
                    format!("{name}.exe"),
                    name.to_string(),
                ] {
                    let path = bin.join(candidate);
                    if path.is_file() {
                        return Ok(path);
                    }
                }
            }
        }
        find_program(name)
            .ok_or_else(|| Error::Tool(format!("{name} not found (Vivado environment missing?)")))
    }

    fn capture(&self, mut command: Command, log_path: &Path) -> Result<(bool, String)> {
        if let Some(parent) = log_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let output: Output = command
            .output()
            .map_err(|error| Error::Tool(format!("failed to spawn tool: {error}")))?;
        let text = combine_output(&output);
        let _ = fs::write(log_path, &text);
        Ok((output.status.success(), text))
    }

    fn run_tcl(&self, tcl: &Path, work_dir: &Path, log_path: &Path) -> Result<String> {
        let tool = self.tool()?;
        let mut command = self.base_command(&tool.vivado);
        command
            .args(["-mode", "batch", "-source"])
            .arg(tcl)
            .args(["-nojournal", "-nolog"])
            .current_dir(work_dir);
        let (success, text) = self.capture(command, log_path)?;
        if !success {
            return Err(Error::Tool(format!(
                "Vivado failed; see {}\n{}",
                log_path.display(),
                tail(&text, 20)
            )));
        }
        Ok(text)
    }
}

impl Synthesizer for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_vivado(self)
    }

    fn synth(&self, request: &SynthRequest) -> Result<StageReport> {
        fs::write(&request.tcl_path, synth_tcl(request))?;
        let output = self.run_tcl(&request.tcl_path, &request.work_dir, &request.log_path)?;
        Ok(StageReport {
            diagnostics: vivado_diagnostics(&output),
            timing: None,
            utilization: parse_utilization(&request.report_path),
            artifacts: vec![request.checkpoint_path.clone(), request.report_path.clone()],
            output,
            log_path: Some(request.log_path.clone()),
        })
    }
}

impl PlaceRouter for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_vivado(self)
    }

    fn place_route(&self, request: &ImplRequest) -> Result<StageReport> {
        fs::write(&request.tcl_path, impl_tcl(request))?;
        let output = self.run_tcl(&request.tcl_path, &request.work_dir, &request.log_path)?;
        Ok(StageReport {
            diagnostics: vivado_diagnostics(&output),
            timing: parse_wns(&output),
            utilization: parse_utilization(&request.utilization_report),
            artifacts: vec![
                request.routed_checkpoint.clone(),
                request.timing_report.clone(),
                request.utilization_report.clone(),
            ],
            output,
            log_path: Some(request.log_path.clone()),
        })
    }
}

impl BitstreamWriter for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_vivado(self)
    }

    fn bitstream(&self, request: &BitstreamRequest) -> Result<StageReport> {
        fs::write(&request.tcl_path, bitstream_tcl(request))?;
        let output = self.run_tcl(&request.tcl_path, &request.work_dir, &request.log_path)?;
        Ok(StageReport {
            diagnostics: vivado_diagnostics(&output),
            timing: parse_wns(&output),
            utilization: None,
            artifacts: vec![request.bitstream_path.clone()],
            output,
            log_path: Some(request.log_path.clone()),
        })
    }
}

impl Linter for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_simulation(self)
    }

    fn lint(&self, request: &LintRequest) -> Result<LintReport> {
        fs::create_dir_all(&request.work_dir)?;
        let xvlog = self.tool_path("xvlog")?;
        let mut command = self.base_command(&xvlog);
        command.arg("-sv");
        for source in &request.sources {
            command.arg(&source.path);
        }
        command.current_dir(&request.work_dir);
        let (success, text) = self.capture(command, &request.log_path)?;
        let mut diagnostics = xsim_diagnostics(&text);
        if !success
            && diagnostics
                .iter()
                .all(|diag| diag.severity != fpga_core::Severity::Error)
        {
            diagnostics.push(Diagnostic::error("xvlog failed; see log"));
        }
        Ok(LintReport {
            diagnostics,
            output: text,
            log_path: Some(request.log_path.clone()),
        })
    }
}

impl Simulator for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_simulation(self)
    }

    fn run(&self, request: &TestRequest) -> Result<TestReport> {
        fs::create_dir_all(&request.work_dir)?;
        fs::create_dir_all(request.work_dir.join("build"))?;
        fs::create_dir_all(request.work_dir.join("target"))?;

        let xvlog = self.tool_path("xvlog")?;
        let xelab = self.tool_path("xelab")?;
        let xsim = self.tool_path("xsim")?;

        let compile_log = request.work_dir.join("compile.log");
        let mut compile = self.base_command(&xvlog);
        compile.arg("-sv");
        for source in &request.sources {
            compile.arg(&source.path);
        }
        compile
            .arg(&request.testbench.path)
            .current_dir(&request.work_dir);
        let (compile_ok, compile_text) = self.capture(compile, &compile_log)?;
        if !compile_ok {
            return Err(Error::Tool(format!(
                "xvlog failed for {} (see {})\n{}",
                request.tb_top,
                compile_log.display(),
                tail(&compile_text, 20)
            )));
        }

        let elab_log = request.work_dir.join("elab.log");
        let mut elab = self.base_command(&xelab);
        elab.args(["-debug", "typical", request.tb_top.as_str(), "-s", "sim"])
            .current_dir(&request.work_dir);
        let (elab_ok, elab_text) = self.capture(elab, &elab_log)?;
        if !elab_ok {
            return Err(Error::Tool(format!(
                "xelab failed for {} (see {})\n{}",
                request.tb_top,
                elab_log.display(),
                tail(&elab_text, 20)
            )));
        }

        let run_log = request.work_dir.join("run.log");
        let mut run = self.base_command(&xsim);
        run.args(["sim", "-runall"]).current_dir(&request.work_dir);
        let started = Instant::now();
        let (run_ok, run_text) = self.capture(run, &run_log)?;
        let duration = started.elapsed();
        let passed = run_ok && !simulation_failed(&run_text);
        let wave_path = if request.wave {
            [
                request.work_dir.join("target/wave.vcd"),
                request.work_dir.join("build/wave.vcd"),
                request.work_dir.join("wave.vcd"),
            ]
            .into_iter()
            .find(|path| path.is_file())
        } else {
            None
        };

        Ok(TestReport {
            name: request.tb_top.clone(),
            passed,
            duration,
            output: run_text,
            log_path: Some(run_log),
            wave_path,
        })
    }
}

impl Programmer for VivadoAdapter {
    fn probe(&self) -> ToolInfo {
        probe_vivado(self)
    }

    fn program(&self, request: &ProgramRequest) -> Result<ProgramReport> {
        let work_dir = request
            .log_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| {
                request
                    .bitstream
                    .parent()
                    .unwrap_or(Path::new("."))
                    .to_path_buf()
            });
        fs::create_dir_all(&work_dir)?;
        let tcl = work_dir.join("program.tcl");
        fs::write(&tcl, program_tcl(request))?;
        let output = self.run_tcl(&tcl, &work_dir, &request.log_path)?;
        if !output.contains("FPGA_PROGRAM_DONE") {
            return Err(Error::Tool(format!(
                "Vivado did not report programming completion; see {}",
                request.log_path.display()
            )));
        }
        Ok(ProgramReport {
            message: format!(
                "Programmed {} with {}",
                request.board_id,
                request.bitstream.display()
            ),
            output,
            log_path: Some(request.log_path.clone()),
        })
    }

    fn detect(&self, _board: &Board) -> Result<String> {
        let tcl = std::env::temp_dir().join(format!("fpga_detect_{}.tcl", std::process::id()));
        let log = std::env::temp_dir().join(format!("fpga_detect_{}.log", std::process::id()));
        fs::write(&tcl, detect_tcl())?;
        let output = self.run_tcl(&tcl, std::env::temp_dir().as_path(), &log)?;
        let _ = fs::remove_file(&tcl);
        let _ = fs::remove_file(&log);
        let devices = output
            .lines()
            .find_map(|line| line.strip_prefix("FPGA_DEVICES="))
            .unwrap_or("")
            .trim();
        if devices.is_empty() {
            return Err(Error::Tool("no JTAG device detected".to_string()));
        }
        Ok(devices.to_string())
    }
}

fn probe_vivado(adapter: &VivadoAdapter) -> ToolInfo {
    let Some(tool) = &adapter.tool else {
        return ToolInfo::missing(
            "vivado",
            adapter
                .detail
                .clone()
                .unwrap_or_else(|| "Vivado not found".to_string()),
        );
    };
    let mut command = adapter.base_command(&tool.vivado);
    command.arg("-version").current_dir(std::env::temp_dir());
    match command.output() {
        Ok(output) => {
            let text = combine_output(&output);
            let version = text
                .lines()
                .find(|line| line.contains("Vivado v"))
                .map(|line| line.trim().trim_start_matches('*').trim().to_string())
                .or_else(|| text.lines().next().map(|line| line.trim().to_string()));
            match version {
                Some(version) if !version.is_empty() => {
                    ToolInfo::available("vivado", Some(version))
                }
                _ => ToolInfo::missing("vivado", "could not determine Vivado version"),
            }
        }
        Err(error) => ToolInfo::missing("vivado", format!("not runnable: {error}")),
    }
}

fn probe_simulation(adapter: &VivadoAdapter) -> ToolInfo {
    let Ok(xsim) = adapter.tool_path("xsim") else {
        return ToolInfo::missing("xsim", "Vivado simulator not found");
    };
    let mut command = adapter.base_command(&xsim);
    command.arg("-version").current_dir(std::env::temp_dir());
    match command.output() {
        Ok(output) => {
            let text = combine_output(&output);
            let version = text
                .lines()
                .find(|line| line.contains("Vivado Simulator"))
                .map(|line| line.trim().to_string())
                .or_else(|| text.lines().next().map(|line| line.trim().to_string()));
            match version {
                Some(version) if !version.is_empty() => ToolInfo::available("xsim", Some(version)),
                _ => ToolInfo::missing("xsim", "could not determine xsim version"),
            }
        }
        Err(error) => ToolInfo::missing("xsim", format!("not runnable: {error}")),
    }
}

fn discover_tool() -> std::result::Result<VivadoTool, String> {
    let settings = discover_settings();
    if let Some(settings) = &settings {
        if let Ok(env) = ToolchainEnv::capture(settings) {
            let vivado = env
                .find("vivado")
                .or_else(|| {
                    settings
                        .parent()
                        .map(|root| root.join("bin").join(vivado_binary()))
                        .filter(|path| path.is_file())
                })
                .or_else(|| find_program("vivado"));
            if let Some(vivado) = vivado {
                return Ok(VivadoTool {
                    env: Some(env),
                    vivado,
                });
            }
        }
    }
    if let Some(vivado) = find_program("vivado") {
        return Ok(VivadoTool { env: None, vivado });
    }
    Err(match settings {
        Some(settings) => format!(
            "Vivado settings found at {} but vivado was not runnable",
            settings.display()
        ),
        None => "Vivado not found; install Vivado or set VIVADO_SETTINGS".to_string(),
    })
}

fn discover_settings() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("VIVADO_SETTINGS").map(PathBuf::from) {
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(root) = std::env::var_os("XILINX_VIVADO").map(PathBuf::from) {
        let candidate = root.join(settings_file());
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let mut candidates = Vec::new();
    #[cfg(unix)]
    {
        collect_versioned(
            Path::new("/opt/amd"),
            "Vivado/settings64.sh",
            &mut candidates,
        );
        collect_versioned(
            Path::new("/opt/Xilinx/Vivado"),
            "settings64.sh",
            &mut candidates,
        );
        if let Some(home) = std::env::var_os("HOME") {
            collect_versioned(
                &PathBuf::from(home).join("Xilinx/Vivado"),
                "settings64.sh",
                &mut candidates,
            );
        }
    }
    #[cfg(windows)]
    {
        collect_versioned(
            Path::new(r"C:\AMDDesignTools"),
            "Vivado/settings64.bat",
            &mut candidates,
        );
        collect_versioned(
            Path::new(r"C:\Xilinx"),
            "Vivado/settings64.bat",
            &mut candidates,
        );
        collect_versioned(
            Path::new(r"C:\Xilinx\Vivado"),
            "settings64.bat",
            &mut candidates,
        );
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            collect_versioned(
                &PathBuf::from(program_files).join("Xilinx/Vivado"),
                "settings64.bat",
                &mut candidates,
            );
            collect_versioned(
                &PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join("AMD"),
                "Vivado/settings64.bat",
                &mut candidates,
            );
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            collect_versioned(
                &PathBuf::from(home).join("Xilinx/Vivado"),
                "settings64.bat",
                &mut candidates,
            );
        }
    }
    candidates.sort();
    candidates.pop()
}

fn collect_versioned(base: &Path, relative: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let candidate = path.join(relative);
        if candidate.is_file() {
            out.push(candidate);
        }
    }
}

#[cfg(windows)]
fn settings_file() -> &'static str {
    "settings64.bat"
}

#[cfg(not(windows))]
fn settings_file() -> &'static str {
    "settings64.sh"
}

fn vivado_binary() -> &'static str {
    #[cfg(windows)]
    {
        "vivado.bat"
    }
    #[cfg(not(windows))]
    {
        "vivado"
    }
}

fn is_windows_batch(path: &Path) -> bool {
    #[cfg(windows)]
    {
        matches!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase())
                .as_deref(),
            Some("bat" | "cmd")
        )
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

fn synth_tcl(request: &SynthRequest) -> String {
    let mut tcl = String::from("# Generated by fpga\n");
    for source in &request.sources {
        let command = if source.language == Language::SystemVerilog {
            "read_verilog -sv"
        } else {
            "read_verilog"
        };
        tcl.push_str(&tcl_file_op(command, &source.path));
    }
    for constraint in &request.constraints {
        tcl.push_str(&tcl_file_op("read_xdc", constraint));
    }
    tcl.push_str(&format!(
        "synth_design -top {} -part {}\n",
        tq_str(&request.top),
        tq_str(&request.part)
    ));
    tcl.push_str("set_property CFGBVS VCCO [current_design]\n");
    tcl.push_str("set_property CONFIG_VOLTAGE 3.3 [current_design]\n");
    tcl.push_str(&tcl_file_op(
        "write_checkpoint -force",
        &request.checkpoint_path,
    ));
    tcl.push_str(&tcl_file_op(
        "report_utilization -file",
        &request.report_path,
    ));
    tcl.push_str("puts \"FPGA_STAGE_DONE synth\"\n");
    tcl
}

fn impl_tcl(request: &ImplRequest) -> String {
    let mut tcl = String::from("# Generated by fpga\n");
    tcl.push_str(&tcl_file_op("open_checkpoint", &request.synth_checkpoint));
    tcl.push_str("opt_design\n");
    tcl.push_str("place_design\n");
    tcl.push_str("route_design\n");
    tcl.push_str(&tcl_file_op(
        "write_checkpoint -force",
        &request.routed_checkpoint,
    ));
    tcl.push_str(&tcl_file_op(
        "report_timing_summary -file",
        &request.timing_report,
    ));
    tcl.push_str(&tcl_file_op(
        "report_utilization -file",
        &request.utilization_report,
    ));
    tcl.push_str(timing_probe_tcl());
    tcl
}

fn bitstream_tcl(request: &BitstreamRequest) -> String {
    let mut tcl = String::from("# Generated by fpga\n");
    tcl.push_str(&tcl_file_op("open_checkpoint", &request.routed_checkpoint));
    tcl.push_str(&tcl_file_op(
        "report_timing_summary -file",
        &request.timing_report,
    ));
    tcl.push_str(timing_probe_tcl());
    tcl.push_str("set_property CFGBVS VCCO [current_design]\n");
    tcl.push_str("set_property CONFIG_VOLTAGE 3.3 [current_design]\n");
    tcl.push_str(&tcl_file_op(
        "write_bitstream -force",
        &request.bitstream_path,
    ));
    tcl
}

fn program_tcl(request: &ProgramRequest) -> String {
    let full = tcl_path(&request.bitstream);
    let set_file = if full.contains(' ') {
        let dir = request.bitstream.parent().unwrap_or(Path::new("."));
        let name = request
            .bitstream
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!(
            "set fpga_cwd [pwd]\ncd {}\nset_property PROGRAM.FILE {} $dev\ncd $fpga_cwd\n",
            tq(dir),
            tq_str(&name)
        )
    } else {
        format!("set_property PROGRAM.FILE {{{full}}} $dev\n")
    };
    format!(
        "# Generated by fpga\n\
         open_hw_manager\n\
         connect_hw_server -allow_non_jtag\n\
         open_hw_target\n\
         set dev [lindex [get_hw_devices] 0]\n\
         current_hw_device $dev\n\
         refresh_hw_device -update_hw_probes false $dev\n\
         {set_file}\
         program_hw_devices $dev\n\
         puts \"FPGA_PROGRAM_DONE\"\n\
         close_hw_manager\n"
    )
}

fn detect_tcl() -> &'static str {
    "open_hw_manager\n\
     connect_hw_server -allow_non_jtag\n\
     open_hw_target\n\
     set devices [get_hw_devices]\n\
     puts \"FPGA_DEVICES=$devices\"\n\
     close_hw_manager\n"
}

fn timing_probe_tcl() -> &'static str {
    "set wns \"nan\"\n\
     set paths [get_timing_paths -max_paths 1 -nworst 1]\n\
     if {[llength $paths] > 0} {\n\
       set wns [get_property SLACK [lindex $paths 0]]\n\
     }\n\
     puts \"FPGA_WNS $wns\"\n"
}

fn parse_wns(text: &str) -> Option<Timing> {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("FPGA_WNS ") else {
            continue;
        };
        let Ok(value) = rest.trim().parse::<f64>() else {
            continue;
        };
        if value.is_finite() {
            return Some(Timing { wns_ns: value });
        }
    }
    None
}

fn parse_utilization(path: &Path) -> Option<Utilization> {
    let text = fs::read_to_string(path).ok()?;
    parse_utilization_text(&text)
}

fn parse_utilization_text(text: &str) -> Option<Utilization> {
    let mut utilization = Utilization::default();
    let mut found = false;
    for line in text.lines() {
        let fields: Vec<&str> = line.split('|').map(str::trim).collect();
        if fields.len() < 3 {
            continue;
        }
        let name = fields[1];
        let value = fields[2].parse::<u32>().ok();
        if name.starts_with("Slice LUTs") {
            utilization.luts = value;
            found = true;
        } else if name.starts_with("Slice Registers") {
            utilization.registers = value;
            found = true;
        } else if name.starts_with("DSPs") {
            utilization.dsps = value;
            found = true;
        }
    }
    found.then_some(utilization)
}

fn vivado_diagnostics(text: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("ERROR:") {
            diagnostics.push(Diagnostic::error(trimmed));
        } else if trimmed.starts_with("CRITICAL WARNING:") || trimmed.starts_with("WARNING:") {
            diagnostics.push(Diagnostic::warning(trimmed));
        }
    }
    diagnostics
}

fn xsim_diagnostics(text: &str) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("ERROR:") {
            diagnostics.push(Diagnostic::error(trimmed));
        } else if trimmed.starts_with("WARNING:") || trimmed.starts_with("CRITICAL WARNING:") {
            diagnostics.push(Diagnostic::warning(trimmed));
        }
    }
    diagnostics
}

fn simulation_failed(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("Fatal:")
            || trimmed.starts_with("FATAL_ERROR")
            || trimmed.starts_with("ERROR:")
    })
}

fn tcl_file_op(command: &str, path: &Path) -> String {
    let full = tcl_path(path);
    if !full.contains(' ') {
        return format!("{command} {{{full}}}\n");
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!(
        "set fpga_cwd [pwd]\ncd {}\n{command} {}\ncd $fpga_cwd\n",
        tq(dir),
        tq_str(&name)
    )
}

fn tq(path: &Path) -> String {
    format!("{{{}}}", tcl_path(path))
}

fn tq_str(value: &str) -> String {
    format!("{{{value}}}")
}

fn combine_output(output: &Output) -> String {
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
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
    use fpga_core::SourceFile;

    fn synth_request() -> SynthRequest {
        SynthRequest {
            sources: vec![SourceFile {
                path: PathBuf::from("/proj/rtl/top.sv"),
                language: Language::SystemVerilog,
            }],
            constraints: vec![PathBuf::from("/proj/constraints/basys3.xdc")],
            includes: Vec::new(),
            top: "top".to_string(),
            part: "xc7a35tcpg236-1".to_string(),
            work_dir: PathBuf::from("/proj/target/basys3"),
            tcl_path: PathBuf::from("/proj/target/basys3/tcl/synth.tcl"),
            log_path: PathBuf::from("/proj/target/basys3/logs/synth.log"),
            checkpoint_path: PathBuf::from("/proj/target/basys3/synth.dcp"),
            report_path: PathBuf::from("/proj/target/basys3/synth_utilization.rpt"),
        }
    }

    #[test]
    fn synth_tcl_reads_sv_and_writes_checkpoint() {
        let tcl = synth_tcl(&synth_request());
        assert!(tcl.contains("read_verilog -sv {/proj/rtl/top.sv}"));
        assert!(tcl.contains("read_xdc {/proj/constraints/basys3.xdc}"));
        assert!(tcl.contains("synth_design -top {top} -part {xc7a35tcpg236-1}"));
        assert!(tcl.contains("write_checkpoint -force {/proj/target/basys3/synth.dcp}"));
    }

    #[test]
    fn parses_wns_marker() {
        let timing = parse_wns("noise\nFPGA_WNS 2.707\n").unwrap();
        assert!((timing.wns_ns - 2.707).abs() < 1e-6);
        assert!(parse_wns("FPGA_WNS nan").is_none());
    }

    #[test]
    fn parses_utilization_table() {
        let text = "\
| Slice LUTs              |    8 |     0 |          0 |     20800 |  0.04 |
| Slice Registers         |   29 |     0 |          0 |     41600 |  0.07 |
| DSPs                    |    4 |     0 |          0 |        90 |  4.44 |
";
        let utilization = parse_utilization_text(text).unwrap();
        assert_eq!(utilization.luts, Some(8));
        assert_eq!(utilization.registers, Some(29));
        assert_eq!(utilization.dsps, Some(4));
    }

    #[test]
    fn simulation_failure_detection() {
        assert!(simulation_failed("Fatal: bad\n"));
        assert!(!simulation_failed("PASS: top_tb\n$finish called\n"));
    }
}
