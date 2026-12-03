//! Composition root for the `fpga` command-line tool.
//!
//! This binary is the only place that names concrete adapters. It constructs
//! the capabilities, injects them into the application, and hands the app to
//! the CLI frontend. No business logic belongs here.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use fpga_app::{App, Linter, Programmer, Services, Simulator};
use fpga_openfpgaloader::OpenFpgaLoaderAdapter;
use fpga_platform::find_program;
use fpga_serial::SerialAdapter;
use fpga_verilator::VerilatorAdapter;
use fpga_vivado::VivadoAdapter;

fn main() -> ExitCode {
    let cli = fpga_cli::parse();

    let vivado = VivadoAdapter::new();
    let verilator = VerilatorAdapter::new();
    let openfpgaloader = OpenFpgaLoaderAdapter::new();

    // Prefer the fast native tools when present; otherwise use the tools that
    // ship with Vivado. This is what makes a Vivado-only Windows install work.
    let use_verilator = find_program("verilator").is_some();
    let use_openfpgaloader = find_program("openFPGALoader").is_some();

    let linter: Box<dyn Linter> = if use_verilator {
        Box::new(verilator)
    } else {
        Box::new(vivado.clone())
    };
    let simulator: Box<dyn Simulator> = if use_verilator {
        Box::new(verilator)
    } else {
        Box::new(vivado.clone())
    };
    let programmer: Box<dyn Programmer> = if use_openfpgaloader {
        Box::new(openfpgaloader)
    } else {
        Box::new(vivado.clone())
    };

    let mut services = Services::new(
        linter,
        simulator,
        Box::new(vivado.clone()),
        Box::new(vivado.clone()),
        Box::new(vivado),
        programmer,
    );
    services.serial = Some(Box::new(SerialAdapter::new()));
    let app = App::new(services);

    match fpga_cli::run(cli, &app) {
        Ok(code) => code,
        Err(error) => {
            fpga_cli::print_error(&error);
            ExitCode::FAILURE
        }
    }
}
