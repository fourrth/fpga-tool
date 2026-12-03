# fpga

A command-line tool for small FPGA projects and FPGA learning. Currently only the Basys3 is implemented/tested.

The tool takes a folder of Verilog/SystemVerilog, testbenches, native
constraints, and a board name, and gives you `check`, `test`, `synth`, `impl`,
`bitstream`, `build`, `program`, and `run` without Makefiles or checked-in Tcl.
This program does not translate HDL or constraints: it simply wraps/uses the vendor tools already installed on your system.

## Quick start

Prerequisites:

- **Linux:** Vivado, Verilator, openFPGALoader, and USB permissions for interacting with the dev board.
- **Windows x86_64:** Vivado 2025.2 or newer (xsim, xvlog, and Hardware Manager
  are included). Verilator and openFPGALoader are optional.

The tool checks tools and does not install them. On Windows, both
`C:\AMDDesignTools\<version>\Vivado` and `C:\Xilinx\Vivado\<version>` are
discovered.

```bash
fpga new compute --dev --vcs git
# or: fpga init --vcs git ...
```

Example Blink project:

```bash
cargo install --path crates/fpga #install the binary crate in crates
fpga doctor # check to make sure the system is working

fpga new blink --board basys3
cd blink
fpga check
fpga test
fpga build
fpga program
```

Serial compute project:

> The dev capability allows you to easily do computation over UART projects it automatically handles UART framing, CRC, dispatch, and a typed command wrapper for simple interfaces for fpga experimentation.
```bash
fpga new compute --dev
cd compute
fpga test
fpga build
fpga program

fpga dev ping
fpga dev echo --data hello
fpga dev sumsq --values 3,-4,5
fpga dev dot --a 2,4 --b 3,5
```

The serial port is auto-detected (FTDI `0403:6010` on the Basys 3). Override it
before the command if needed:

```bash
fpga dev --port COM4 --baud 115200 ping
```

`--port` and `--baud` must appear before the command name.

## Commands

| Command | What it does | Hardware? |
|---|---|---|
| `fpga new NAME --board basys3` | create a blink project | no |
| `fpga new NAME --dev [--vcs git]` | create a serial-command project | no |
| `fpga init --board basys3 --top TOP [--vcs git]` | adopt an existing folder | no |
| `fpga check` | lint all RTL (Verilator, or `xvlog` on Windows) | no |
| `fpga test [FILTER] [--wave]` | run every `tb/*_tb.sv` (Verilator, or xsim on Windows) | no |
| `fpga synth` | Vivado synthesis only | no |
| `fpga impl [--allow-timing-fail]` | place and route only | no |
| `fpga bitstream [--allow-timing-fail]` | write the bitstream only | no |
| `fpga build [--allow-timing-fail]` | check → synth → impl → bitstream | no |
| `fpga program` | build if needed, then program | **yes** |
| `fpga run [--allow-timing-fail]` | build + program | **yes** |
| `fpga dev ports` | list serial ports | no |
| `fpga dev commands` | list project commands | no |
| `fpga dev sync` | regenerate dev RTL under `target/` | no |
| `fpga dev new-command NAME ...` | add a command and user stub | no |
| `fpga dev NAME [--field VALUE ...]` | send a command and print the response | **yes** |
| `fpga doctor` | check tools, versions, and board | optional |
| `fpga clean` | remove `target/` | no |

`test` is simulation; `run` is programming hardware. `fpga dev` is serial I/O.
`report` and `--verbose` are still deferred.

## Dev projects

A dev project has a project-local `[dev]` section. It is the ABI shared by the
host CLI and the generated RTL:

```toml
[dev]
baud = 115200
max_payload = 64

[[dev.command]]
name = "ping"
opcode = 0x01

[[dev.command]]
name = "echo"
opcode = 0x02
request = [{ name = "data", type = "bytes" }]
response = [{ name = "data", type = "bytes" }]

[[dev.command]]
name = "sumsq"
opcode = 0x03
request = [{ name = "values", type = "i32", count = "auto" }]
response = [{ name = "result", type = "i64" }]

[[dev.command]]
name = "dot"
opcode = 0x04
request = [
    { name = "a", type = "i32", count = "auto" },
    { name = "b", type = "i32", count = "auto" },
]
response = [{ name = "result", type = "i64" }]
```

### Field types

The wire is always bytes. Schema types are host/port conveniences:

- `bits` with `width = N`: arbitrary-width field; encoded little-endian in
  `ceil(N/8)` bytes, high padding zero.
- `bytes`: opaque variable-length payload (must be the only field on that side).
- `u8`/`u16`/`u32`/`u64`/`i8`/`i16`/`i32`/`i64`: aliases for common bit widths.
- `count = "auto"` on request fields: count comes from the request length.
- `count = N`: fixed-size array.
- Response arrays must be fixed; auto response arrays are not supported yet.
- One request and one response per command, up to 64 bytes.

`fpga dev new-command` accepts `name:type` specs:

```bash
fpga dev new-command mac `
    --request a:i32[] `
    --request b:i32[] `
    --response result:i64
```

It:

1. appends the command to `fpga.toml` with the next free opcode,
2. creates `rtl/dev/cmd_mac.sv` if it does not exist,
3. regenerates `target/<board>/generated/`.

It never rewrites hand-written command modules or the top-level design.

### Generated RTL

Generated files live under `target/<board>/generated/`:

```text
target/basys3/generated/
├── dev_pkg.sv
├── dev_shell.sv
├── dev_uart_rx.sv
├── dev_uart_tx.sv
├── dev_byte_fifo.sv
├── dev_frame_rx.sv
└── dev_wrap_<command>.sv
```

`check`, `test`, and `build` regenerate these automatically before using RTL.
`fpga dev sync` does it explicitly. `fpga clean` removes them.

User-owned files:

```text
rtl/dev_top.sv
rtl/dev/cmd_<command>.sv
```

The generated wrapper decodes little-endian bytes into typed module ports,
serializes the response, and enforces lengths. The user command module only
implements compute; it never touches UART, framing, or CRC.

### Adding a command: mat4x4

Example from `sv_fpga_systolic_array` (see the repo for the actual code):

```bash
fpga dev new-command mat4x4 \
    --request a:i8[16] \
    --request b:i8[16] \
    --response result:i32[16]
```

This adds an opcode to `fpga.toml`, creates `rtl/dev/cmd_mat4x4.sv`, and
regenerates the wrapper/registry under `target/`. The user implements the
compute module; the generated wrapper handles UART, framing, CRC, byte packing,
and the 64-byte response buffer (the annoying stuff you don't really need to implement
every time you want to do something on the FPGA).

The interface for that command is:

```systemverilog
module cmd_mat4x4 (
  input  logic clk, rst, start,
  input  logic signed [7:0] req_a [0:15],   // row-major A
  input  logic signed [7:0] req_b [0:15],   // row-major B
  output logic signed [31:0] resp_result [0:15],
  output logic done,
  output logic [7:0] status
);
```

Host invocation:

```bash
fpga dev mat4x4 \
  --a "1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1" \
  --b "1,2,3,4, 5,6,7,8, 9,10,11,12, 13,14,15,16"
```

The response is 16 values, row-major:
```bash
/dev/ttyUSB1 @ 115200 baud
status: OK
result: 1 (0x1), 2 (0x2), 3 (0x3), 4 (0x4), 5 (0x5), 6 (0x6), 7 (0x7), 8 (0x8), 9 (0x9), 10 (0xa), 11 (0xb), 12 (0xc), 13 (0xd), 14 (0xe), 15 (0xf), 16 (0x10)
```

## Project layout

```text
my_project/
├── fpga.toml          # project, languages, optional [dev] commands
├── rtl/               # all synthesizable .v/.sv
│   └── dev/           # user-owned command implementations (dev projects)
├── tb/                # *_tb.sv testbenches
├── constraints/       # native .xdc constraints
├── target/            # generated RTL, DCPs, reports, bitstream, logs
└── README.md
```

- Test names are filenames: `tb/top_tb.sv` → test `top_tb`.
- `rtl/` files are passed to the selected linter/simulator and Vivado.
- Constraints are passed to Vivado unchanged.
- Dev command stubs are user-owned; generated wrappers and shell are tool-owned.

## Serial host

`fpga dev` uses the `serialport` crate, not Python/pyserial.

- Auto-detects the board UART by USB VID/PID (`0403:6010` on Basys 3).
- Falls back to the only serial port if no matching USB metadata is available.
- Requires `--port` when several matching ports are present.
- Uses 8N1 at the project baud (115200 by default).
- Validates response magic, length, and CRC-16/CCITT-FALSE before decoding.
- Exits non-zero on transport errors or a non-zero FPGA status.

`fpga dev ports` shows the available ports and USB IDs.

## VCS and generated files

- No `.gitignore` is created by default. Pass `--vcs git` to create one.
- The gitignore is negative/whitelist style:

```gitignore
**
!*/
!.gitignore
!fpga.toml
!README.md
!rtl/**
!tb/**
!constraints/**
!scripts/**
!host/**
!.vscode/**
!Makefile
!GUIDE.md

**/.Xil/
```

- `target/` is not whitelisted, so all generated RTL, DCPs, reports, logs, and
  bitstreams stay out of VCS.
- `.Xil/` is Vivado scratch. Normal builds put it under `target/<board>/`.
  It can contain absolute paths and the hostname; it is generated and ignored.
- `fpga clean` removes `target/`, including generated RTL and `.Xil/`.

## Failure policy

- Lint errors fail `check`, and `build` stops before invoking Vivado.
- Any tool error or non-zero exit fails the stage.
- `impl`, `bitstream`, and `build` fail on negative WNS by default.
- `--allow-timing-fail` writes the bitstream, prints a warning, and succeeds.
- `bitstream` deletes the bitstream if timing fails without the override.
- `test` runs all tests, then exits non-zero if any failed.
- `dev` fails on missing/ambiguous ports, busy ports, serial errors, bad CRCs,
  or non-zero command status.
- Warnings are reported but do not fail.

## Verified

Tool tests: **53 unit tests** across core, app, platform, serial, Verilator, and
Vivado adapters (`cargo test --workspace`), plus `cargo fmt --check` and
`cargo clippy --workspace --all-targets` for Linux and the Windows target.

End-to-end:

- Linux blink template: build **WNS +5.604 ns**.
- Linux UART project: 7 sources, build **WNS +2.707 ns**.
- Linux dev template: `test` PASS; build **WNS +0.479 ns** (2972 LUTs,
  1187 FFs, 8 DSPs).
- Linux `testing_fpga_tool` mat4x4: `test` PASS (2 testbenches), build
  **WNS +1.136 ns** (3764 LUTs, 1572 FFs, 8 DSPs).
- Linux clean-workspace `program`: target removed; `program` built and
  programmed successfully. It selected `/dev/ttyUSB1` (interface 1, channel B)
  and ran `ping`, `echo`, `sumsq`, `dot`, and `mat4x4` over the board UART.
  `mat4x4` with identity A and B=1..16 returned 1..16.
- Linux FTDI selection: both `/dev/ttyUSB0` (interface 0) and
  `/dev/ttyUSB1` (interface 1, channel B) are enumerated; `dev` selects
  interface 1.
- Windows 11, Vivado 2025.2, Basys 3 on COM4:
  - `doctor` found xsim, Vivado, and `xc7a35t_0`.
  - Fresh `new --dev` project: check/test/build passed at **WNS +0.479 ns**.
    A project with an extra registered command (stub) built at **WNS +1.016 ns**.
  - Hardware `dev` commands all returned OK: `ping`, `echo --data hello`
    (`hello`), `sumsq --values 3,-4,5` (`50`), and
    `dot --a 2,4 --b 3,5` (`26`).
  - `program` used Vivado Hardware Manager; the dev bitstream is loaded.
- Windows path with spaces: check/test/build/program passed for the earlier
  blink project. Vivado file commands use `cd <dir>` + basename to avoid its
  space-splitting bug.

## Architecture

```text
fpga_core  ←  fpga_app   ←  fpga_vivado
                  ↑      ←  fpga_verilator
                  │      ←  fpga_openfpgaloader
                  │      ←  fpga_serial
                  │      ←  fpga_platform
              fpga_cli
                  ↑
                fpga  (composition root)
```

| Crate | Owns | Must not |
|---|---|---|
| `fpga_core` | manifest, board BSP/UART metadata, dev command schema, languages, stages, diagnostics | spawn processes, touch the filesystem, parse CLI |
| `fpga_app` | project discovery, dev codec/port policy, codegen orchestration, use cases, capability traits, failure policy | depend on a concrete adapter or the CLI |
| `fpga_vivado` | Vivado discovery, Tcl, xsim/xvlog, Hardware Manager programming | decide stage order or timing policy |
| `fpga_verilator` | lint and simulation command construction, diagnostics | discover tests or decide pass/fail policy |
| `fpga_openfpgaloader` | programming and board detection | build anything |
| `fpga_serial` | serial port enumeration/open/read/write | select commands or encode frames |
| `fpga_platform` | vendor env capture, executable lookup, path normalization | know FPGA stages or protocols |
| `fpga_cli` | argument parsing, output, exit codes | construct adapters or own rules |
| `fpga` | composition root and feature flags | business logic |

The generated dev RTL is vendor-neutral; board-specific data lives in the BSP
and project template. Adding a new board means adding UART/USB metadata and a
pin constraint/template, not changing the command protocol.

## Build and test the tool

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo test --workspace
cargo build -p fpga
# Windows cross-compile:
cargo build -p fpga --target x86_64-pc-windows-gnu
```

Dependencies: `clap`, `serde`, `toml`, `thiserror`, `serialport`, and dev-only
`tempfile`. The tool itself has no Python dependency.

## Limitations

- One command at a time; no streaming protocol yet.
- Max payload 64 bytes.
- Response auto arrays are not supported yet.
- Fields are byte-aligned; exact sub-byte packing uses `bytes`.
- `fpga dev new-command` does not migrate an existing command's port list if
  its field types are changed later; update the stub to match.
- Adding a board still requires a BSP entry and board-specific constraints/top
  template.
- `dev` is implemented; pipe/interactive raw transport is not part of this
  release.
