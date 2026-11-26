# Test designs

One directory per design. `cargo xtask check <name>` builds its reference and
checks that CReda loads it.

| File | Meaning |
| --- | --- |
| `*.v` except `tb.v` | design sources; the top module is named after the directory |
| `tb.v` | optional self checking Icarus testbench, top module `tb`, instance of the design named `dut` |
| `expect.log` | optional; the exact `$display` output the testbench must produce |
| `expect-info.txt` | optional; lines that must appear in the output of `creda info` |
| `expect-load-error.txt` | optional; the design must fail to load, with an error containing each line |

The testbench writes a VCD only when given `+vcd=<file>`, and must end with
`$finish`. A design without a testbench is elaborated and loaded but not
simulated.

Unless a load error is expected, the cell counts `creda info` reports must
equal those of Yosys `stat` on the flattened design.
