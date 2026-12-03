# {{name}}

A Basys 3 SystemVerilog project created by `fpga new`.

## Layout

- `rtl/` — synthesizable SystemVerilog (top module `top`)
- `tb/` — self-checking testbenches (`*_tb.sv`)
- `constraints/` — native Basys 3 XDC pin constraints
- `fpga.toml` — project name, board, top module

## Commands

```bash
fpga check     # lint
fpga test      # simulate every tb/*_tb.sv
fpga build     # synth -> place & route -> bitstream
fpga program   # load the bitstream onto the board
fpga run       # build + program
```

No Makefile or Tcl is needed. Generated files live under `target/`.
