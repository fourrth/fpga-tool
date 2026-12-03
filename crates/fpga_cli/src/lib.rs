//! CLI frontend for the `fpga` tool.
//!
//! Parses commands and renders reports/errors. It does not construct adapters
//! or own domain rules.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fpga_app::{App, Error, StageReport, TestReport};
use fpga_core::Severity;

/// Cargo-like build tool for small FPGA projects.
#[derive(Debug, Parser)]
#[command(
    name = "fpga",
    version,
    about = "Build, test, and program small FPGA projects",
    long_about = None
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

/// v0.1 commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a project from the built-in template.
    New {
        /// Project directory name.
        name: String,
        /// Board id.
        #[arg(long, default_value = "basys3")]
        board: String,
        /// Create a serial-command project with a generated dev shell.
        #[arg(long)]
        dev: bool,
        /// Generate a VCS ignore file (git; none).
        #[arg(long)]
        vcs: Option<String>,
    },
    /// Adopt an existing rtl/ tb/ constraints/ folder.
    Init {
        /// Board id.
        #[arg(long, default_value = "basys3")]
        board: String,
        /// Top-level synthesis module.
        #[arg(long)]
        top: String,
        /// Generate a VCS ignore file (git; none).
        #[arg(long)]
        vcs: Option<String>,
    },
    /// Lint all RTL with Verilator.
    Check,
    /// Simulate testbenches.
    Test {
        /// Run only the test with this exact name.
        filter: Option<String>,
        /// Keep and report the VCD waveform.
        #[arg(long)]
        wave: bool,
    },
    /// Synthesize only.
    Synth,
    /// Place and route only.
    Impl {
        /// Write the routed design even if timing is negative.
        #[arg(long)]
        allow_timing_fail: bool,
    },
    /// Write the bitstream only.
    Bitstream {
        /// Write the bitstream even if timing is negative.
        #[arg(long)]
        allow_timing_fail: bool,
    },
    /// Full pipeline: check, synth, impl, bitstream.
    Build {
        /// Write the bitstream even if timing is negative.
        #[arg(long)]
        allow_timing_fail: bool,
    },
    /// Program the existing bitstream.
    Program,
    /// Build and program.
    Run {
        /// Write the bitstream even if timing is negative.
        #[arg(long)]
        allow_timing_fail: bool,
    },
    /// Serial commands defined by the project [dev] section.
    Dev {
        /// Raw dev arguments, interpreted against fpga.toml.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Check tools and board.
    Doctor,
    /// Remove target/.
    Clean,
}

/// Parse the command line.
pub fn parse() -> Cli {
    Cli::parse()
}

/// Execute a parsed command and return the process exit code.
pub fn run(cli: Cli, app: &App) -> fpga_app::Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    match cli.command {
        Command::New {
            name,
            board,
            dev,
            vcs,
        } => {
            let created = if dev {
                app.new_dev_project(&cwd, &name, &board, vcs.as_deref())?
            } else {
                app.new_project(&cwd, &name, &board, vcs.as_deref())?
            };
            println!("Created {}", created.root.display());
            println!("  fpga.toml");
            if dev {
                println!("  rtl/dev_top.sv");
                println!("  rtl/dev/cmd_*.sv");
                println!("  tb/dev_top_tb.sv");
            } else {
                println!("  rtl/top.sv");
                println!("  tb/top_tb.sv");
            }
            println!("  constraints/basys3.xdc");
            println!();
            println!("Next:");
            println!("  cd {}", name);
            println!("  fpga test");
            println!("  fpga build");
            if dev {
                println!("  fpga program");
                println!("  fpga dev ping");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Init { board, top, vcs } => {
            let created = app.init_project(&cwd, &board, &top, vcs.as_deref())?;
            println!("Adopted {}", created.root.display());
            println!(
                "Detected {} source(s), {} testbench(es), {} constraint file(s)",
                created.sources, created.tests, created.constraints
            );
            println!("Next: fpga test && fpga build");
            Ok(ExitCode::SUCCESS)
        }
        Command::Check => {
            println!("Checking RTL...");
            let report = app.check(&cwd)?;
            print_diagnostics(&report.diagnostics);
            println!(
                "{} error(s), {} warning(s)",
                report.errors(),
                report.warnings()
            );
            if report.errors() > 0 {
                Ok(ExitCode::FAILURE)
            } else {
                Ok(ExitCode::SUCCESS)
            }
        }
        Command::Test { filter, wave } => {
            println!("Running testbenches...");
            let summary = app.test(&cwd, filter.as_deref(), wave)?;
            for report in &summary.reports {
                print_test(report);
            }
            println!("{} passed, {} failed", summary.passed(), summary.failed());
            if summary.all_passed() {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::FAILURE)
            }
        }
        Command::Synth => {
            println!("Synthesizing...");
            let report = app.synth(&cwd)?;
            print_stage("synth", &report);
            Ok(ExitCode::SUCCESS)
        }
        Command::Impl { allow_timing_fail } => {
            println!("Placing and routing...");
            let report = app.implementation(&cwd, allow_timing_fail)?;
            print_stage("impl", &report);
            Ok(ExitCode::SUCCESS)
        }
        Command::Bitstream { allow_timing_fail } => {
            println!("Writing bitstream...");
            let report = app.bitstream(&cwd, allow_timing_fail)?;
            print_stage("bitstream", &report);
            Ok(ExitCode::SUCCESS)
        }
        Command::Build { allow_timing_fail } => {
            println!("Building (check -> synth -> impl -> bitstream)...");
            let report = app.build(&cwd, allow_timing_fail)?;
            print_check_summary(&report.check);
            print_stage("impl", &report.implementation);
            for artifact in &report.bitstream.artifacts {
                println!("Bitstream: {}", artifact.display());
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Program => {
            println!("Programming...");
            let report = app.program(&cwd)?;
            println!("{}", report.message);
            Ok(ExitCode::SUCCESS)
        }
        Command::Run { allow_timing_fail } => {
            println!("Building...");
            let report = app.run(&cwd, allow_timing_fail)?;
            print_check_summary(&report.build.check);
            print_stage("impl", &report.build.implementation);
            println!("Programming...");
            println!("{}", report.program.message);
            Ok(ExitCode::SUCCESS)
        }
        Command::Dev { args } => run_dev(app, &cwd, &args),
        Command::Doctor => {
            let report = app.doctor(&cwd)?;
            println!(
                "project     {}",
                if report.project_loaded {
                    "loaded"
                } else {
                    "none (run this inside a project for board details)"
                }
            );
            println!("board       {} ({})", report.board.id, report.board.part);
            for tool in &report.tools {
                let status = if tool.info.available {
                    tool.info
                        .version
                        .clone()
                        .unwrap_or_else(|| "available".to_string())
                } else {
                    tool.info
                        .detail
                        .clone()
                        .unwrap_or_else(|| "missing".to_string())
                };
                println!("{:<16}{}", tool.info.name, status);
            }
            match &report.board_detect {
                Ok(message) => println!("board conn  {}", message.trim()),
                Err(message) => println!(
                    "board conn  not detected ({})",
                    message.split_whitespace().collect::<Vec<_>>().join(" ")
                ),
            }
            let healthy = report
                .tools
                .iter()
                .all(|tool| !tool.required || tool.info.available);
            if healthy {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::FAILURE)
            }
        }
        Command::Clean => {
            app.clean(&cwd)?;
            println!("Removed target/");
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Print diagnostics with file:line:col when available.
pub fn run_dev(app: &App, cwd: &std::path::Path, args: &[String]) -> fpga_app::Result<ExitCode> {
    let mut port = None;
    let mut baud = None;
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        if !positional.is_empty() {
            positional.push(args[index].clone());
            index += 1;
            continue;
        }
        match args[index].as_str() {
            "--port" => {
                port = Some(
                    args.get(index + 1)
                        .ok_or_else(|| Error::Dev("--port needs a value".into()))?
                        .clone(),
                );
                index += 2;
            }
            "--baud" => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| Error::Dev("--baud needs a value".into()))?;
                baud = Some(
                    value
                        .parse::<u32>()
                        .map_err(|_| Error::Dev(format!("invalid baud '{value}'")))?,
                );
                index += 2;
            }
            "--list" | "ports" => {
                let ports = app.dev_ports(cwd)?;
                for port in ports {
                    let usb = match (port.vid, port.pid) {
                        (Some(vid), Some(pid)) => format!(" {vid:04x}:{pid:04x}"),
                        _ => String::new(),
                    };
                    let interface = port
                        .interface
                        .map(|number| format!(" interface={number}"))
                        .unwrap_or_default();
                    println!(
                        "{}\t{}{}{}\t{}",
                        port.device,
                        port.description,
                        usb,
                        interface,
                        port.serial_number.unwrap_or_default()
                    );
                }
                return Ok(ExitCode::SUCCESS);
            }
            "commands" => {
                for command in app.dev_commands(cwd)? {
                    println!("{command}");
                }
                return Ok(ExitCode::SUCCESS);
            }
            "sync" => {
                let files = app.sync_dev(cwd)?;
                println!("generated {} file(s) under target/", files.len());
                return Ok(ExitCode::SUCCESS);
            }
            "new-command" => {
                let mut name = None;
                let mut request = Vec::new();
                let mut response = Vec::new();
                let mut opcode = None;
                let mut index = 1;
                while index < args.len() {
                    match args[index].as_str() {
                        "--request" => {
                            request.push(
                                args.get(index + 1)
                                    .ok_or_else(|| {
                                        Error::Dev("--request needs a field spec".into())
                                    })?
                                    .clone(),
                            );
                            index += 2;
                        }
                        "--response" => {
                            response.push(
                                args.get(index + 1)
                                    .ok_or_else(|| {
                                        Error::Dev("--response needs a field spec".into())
                                    })?
                                    .clone(),
                            );
                            index += 2;
                        }
                        "--opcode" => {
                            let value = args
                                .get(index + 1)
                                .ok_or_else(|| Error::Dev("--opcode needs a value".into()))?;
                            let value = value
                                .strip_prefix("0x")
                                .map(|hex| u8::from_str_radix(hex, 16))
                                .unwrap_or_else(|| value.parse::<u8>())
                                .map_err(|_| Error::Dev(format!("invalid opcode '{value}'")))?;
                            opcode = Some(value);
                            index += 2;
                        }
                        value if name.is_none() => {
                            name = Some(value.to_string());
                            index += 1;
                        }
                        value => {
                            return Err(Error::Dev(format!(
                                "unexpected new-command argument '{value}'"
                            )))
                        }
                    }
                }
                let name = name.ok_or_else(|| Error::Dev("new-command needs a name".into()))?;
                let report = app.new_dev_command(cwd, &name, &request, &response, opcode)?;
                println!(
                    "Added {} (opcode 0x{:02x}); generated {} file(s)",
                    report.name,
                    report.opcode,
                    report.generated.len()
                );
                if let Some(stub) = report.stub {
                    println!("stub: {}", stub.display());
                    println!("edit the stub and run fpga build");
                } else {
                    println!("this command has no payload and is handled by the shell");
                }
                return Ok(ExitCode::SUCCESS);
            }
            other if other.starts_with('-') => {
                return Err(Error::Dev(format!("unknown dev option '{other}'")));
            }
            other => {
                positional.push(other.to_string());
                index += 1;
            }
        }
    }

    if positional.is_empty() {
        println!("Commands:");
        for command in app.dev_commands(cwd)? {
            println!("  {command}");
        }
        return Ok(ExitCode::SUCCESS);
    }

    let command = positional.remove(0);
    let report = app.dev_invoke(cwd, &command, &positional, port.as_deref(), baud)?;
    println!("{} @ {} baud", report.port, report.baud);
    println!(
        "status: {}",
        fpga_app::dev_codec::status_name(report.response.status)
    );
    for (name, value) in &report.response.values.fields {
        match value {
            fpga_app::FieldValue::Bits(values) => {
                let values = values
                    .iter()
                    .map(|value| format!("{value} (0x{value:x})"))
                    .collect::<Vec<_>>()
                    .join(", ");
                println!("{name}: {values}");
            }
            fpga_app::FieldValue::Bytes(bytes) => {
                println!(
                    "{name}: {} byte(s) {}",
                    bytes.len(),
                    String::from_utf8_lossy(bytes)
                );
            }
        }
    }
    if report.response.status == 0 {
        Ok(ExitCode::SUCCESS)
    } else {
        Ok(ExitCode::FAILURE)
    }
}

fn print_diagnostics(diagnostics: &[fpga_core::Diagnostic]) {
    for diagnostic in diagnostics {
        let location = match (&diagnostic.file, diagnostic.line) {
            (Some(file), Some(line)) => match diagnostic.column {
                Some(column) => format!("{}:{}:{}: ", file.display(), line, column),
                None => format!("{}:{}: ", file.display(), line),
            },
            (Some(file), None) => format!("{}: ", file.display()),
            _ => String::new(),
        };
        let message = format!(
            "{}{}: {}",
            location,
            diagnostic.severity.label(),
            diagnostic.message
        );
        if diagnostic.severity == Severity::Error {
            eprintln!("{message}");
        } else {
            println!("{message}");
        }
    }
}

fn print_check_summary(report: &fpga_app::CheckReport) {
    print_diagnostics(&report.diagnostics);
    println!(
        "{} error(s), {} warning(s)",
        report.errors(),
        report.warnings()
    );
}

fn print_test(report: &TestReport) {
    let status = if report.passed { "PASS" } else { "FAIL" };
    println!(
        "{status} {} ({:.2}s)",
        report.name,
        report.duration.as_secs_f64()
    );
    if !report.passed && !report.output.trim().is_empty() {
        for line in report
            .output
            .lines()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .iter()
            .rev()
        {
            eprintln!("  {line}");
        }
    }
    if let Some(path) = &report.log_path {
        if !report.passed {
            eprintln!("  log: {}", path.display());
        }
    }
    if let Some(path) = &report.wave_path {
        println!("  wave: {}", path.display());
    }
}

fn print_stage(label: &str, report: &StageReport) {
    print_diagnostics(&report.diagnostics);
    if let Some(timing) = report.timing {
        print_timing(timing);
    }
    if let Some(utilization) = report.utilization {
        let mut parts = Vec::new();
        if let Some(luts) = utilization.luts {
            parts.push(format!("{luts} LUTs"));
        }
        if let Some(registers) = utilization.registers {
            parts.push(format!("{registers} FFs"));
        }
        if let Some(dsps) = utilization.dsps {
            parts.push(format!("{dsps} DSPs"));
        }
        if !parts.is_empty() {
            println!("Resources: {}", parts.join(", "));
        }
    }
    for artifact in &report.artifacts {
        println!("{label}: {}", artifact.display());
    }
}

fn print_timing(timing: fpga_core::Timing) {
    println!("Timing: WNS {:.3} ns", timing.wns_ns);
}

/// Print a top-level error, including lint diagnostics when present.
pub fn print_error(error: &Error) {
    if let Error::LintFailedWith(diagnostics) = error {
        print_diagnostics(diagnostics);
    }
    eprintln!("error: {error}");
}
