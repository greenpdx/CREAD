# Test designs

One directory per design. `cargo xtask ref <name>` builds its reference.

| File | Meaning |
| --- | --- |
| `*.v` except `tb.v` | design sources; the top module is named after the directory |
| `tb.v` | self checking Icarus testbench, top module `tb`, instance of the design named `dut` |
| `expect.log` | optional; the exact `$display` output the run must produce |

The testbench writes a VCD only when given `+vcd=<file>`, and must end with
`$finish`.
