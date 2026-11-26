# Test designs

One directory per design. `cargo xtask check <name>` builds its references
and checks CReda against them.

| File | Meaning |
| --- | --- |
| `*.v` except testbenches | design sources; the top module is named after the directory |
| `tb.v`, `tb_<tag>.v` | self checking Icarus testbenches, top module `tb`, instance of the design named `dut` |
| `expect.log`, `expect_<tag>.log` | optional; the exact `$display` output that testbench must produce |
| `fw/<tag>.S`, `fw/link.ld` | optional; an RV32I program built for `tb_<tag>.v` and passed to it as `+hex=<file>`, one 32 bit word per line |
| `power_up_*.v` in `target/ref` | written by `creda power-up`; gives the reference the initial values the design declares, and zero elsewhere for the zero power-up run |
| `expect-info.txt` | optional; lines that must appear in the output of `creda info` |
| `expect-load-error.txt` | optional; the design must fail to load, with an error containing each line |

## What a check does

1. Yosys elaborates the design with `scripts/elab.ys`.
2. Each testbench runs under Icarus three times: on the Yosys netlist with
   X power-up, on the netlist with zero power-up, and on the original
   sources. The netlist and the sources must print the same output, and it
   must equal the expect log.
3. `creda info` must count the same cells as Yosys `stat` on the flattened
   design, and build a kernel for every cell.
4. `creda compare` must match every public signal of both netlist runs at
   every instant.

A design without a testbench stops after step 3.

## Rules for testbenches

- Write a VCD only when given `+vcd=<file>`, with `$dumpvars(0, tb)`, and
  end with `$finish`.
- **Never change a design input in the same instant as the clock edge that
  samples it.** Change inputs on the other edge, or a moment after the
  edge with `#1` or `<= #1`. A VCD records only the final values of an
  instant, so a replay cannot tell which came first, and Verilog itself
  leaves the order open for blocking assignments.
- **Nothing the design must react to may already be in place at time
  zero.** Verilog flops react to a reset edge, and Verilog latches look at
  their inputs only when one changes; a value given in a declaration, such
  as `reg rst_n = 0;`, is neither. CReda evaluates everything at time
  zero, as hardware would, so the two would differ until the first real
  change. Assert a reset with `#1 rst_n = 0;`, and give a latch that is
  open at the start its inputs with `initial #0 en = 0;`.
- Start clocks at their inactive level, so there is no clock edge at time
  zero, where it would race with the power-up state being set.
- Do not release a set and a reset of a latch built from gates in the same
  instant. A real latch goes metastable there, and a zero delay simulation
  oscillates.
