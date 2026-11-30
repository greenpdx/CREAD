# Plan: a design run on an AWS FPGA, from CReda

Status: A1 done (the wrapper, checked in simulation). Order: A2 (with the setup of A0 it needs), A3, A4, A5.

Asked for: a design made in CReda (drawn, or imported from Verilog, as `RV_CHIP_All.v`)
built for and run on an AWS EC2 F2 FPGA, everything set up and joined up so that the person
using CReda presses buttons and does not touch the AWS console, Vivado or a terminal.
ChipInventor is not used. Vivado runs on AWS (its FPGA Developer AMI carries it) or, once
AMD grants a license, on a Linux machine of our own: the same build either place.

## The way a design gets onto an F2 FPGA

1. **Wrapped.** The design is the custom logic (CL) inside AWS's shell. The host reaches it
   over PCIe through AXI4-Lite (OCL), and the shell gives it its clock and reset.
2. **Built.** Vivado, through AWS's `aws-fpga` HDK, synthesizes, places and routes the CL
   into a design checkpoint (DCP). An hour or more.
3. **Made an image.** The DCP goes to S3; `aws ec2 create-fpga-image` makes an Amazon FPGA
   Image (AFI) of it; AWS takes a while, and says when it is `available`.
4. **Loaded and run.** On an F2 instance, `fpga-load-local-image` loads the AFI; a program on
   the instance writes the design's inputs and reads its outputs over AXI4-Lite.

## What CReda adds

- **A wrapper of its own making.** From the top module: each input a register written over
  AXI4-Lite, each output one read, at fixed addresses, wide ports over several words; the
  design's clock either free-running from the shell or stepped one edge or cycle at a time by
  a register, with a cycle counter, and its reset by a register. So the FPGA can be driven
  the way CReda's panel and testbenches drive the simulation, and compared with it.
- **The HDK's folder, written.** The CL's sources, constraints and build settings, as the
  HDK takes them, from the design and the wrapper.
- **An agent that holds AWS.** A small service, `creda-aws`, with the AWS credentials and
  nothing of them ever given to the page: it starts and stops instances, runs builds, makes
  AFIs, loads and runs them, and keeps a record of each. It answers the page as the LibreLane
  server does (runs, a live log, files, status), so the Transform view gains a third flow,
  **AWS FPGA**, beside LibreLane, with the same look: start, follow, results.
- **One setup.** `creda aws setup` does, once, what the AWS console would: checks the
  credentials and the region, the quota for F instances, makes the S3 bucket, the roles, the
  security group and the launch templates for the build and the run, and keeps all of it in
  one file. Run again, it finds what is there and makes only what is missing.
- **Costs kept in hand.** Instances run only while a build or a run needs them; each stops
  itself after it is done or idle; the page says what is running and what it costs by the
  hour; a limit set in the setup that nothing goes past.

## Milestones

### A0: the account made ready

`creda aws setup` and `creda aws doctor`: the credentials (a profile of the AWS CLI on the
machine the agent runs on), the region (one with F2), the F-instance quota (new accounts often
have none: the setup says so and how to ask for it), the S3 bucket, roles and instance
profiles, the security group, the build and run launch templates (the FPGA Developer AMI), a
key the agent keeps. All of it named `creda-*` and tagged, found again rather than made twice.
`doctor` says what is ready and what is not, as `creda flow doctor` does for LibreLane.

Checked by: against a stand-in of the AWS API (every call it makes, what it does when a thing
is there already or a quota is 0); then once on the real account, by hand.

### A1: the wrapper, and a design simulated inside it

The AXI4-Lite wrapper written from a top module, and its register map (a file the host side
and the page read). Checked in simulation alone, before any AWS: CReda's own testbench engine
and Icarus, driving the wrapped design over AXI4-Lite as the host will, against the design
simulated bare: the same outputs at every cycle. The counter, the ALU, picorv32 and
`RV_CHIP_All.v` among the designs.

### A1: done

`creda_fpga` (no AWS in it): `ports_of` the top's ports, each clock found (an input that
reaches a flop's or a memory's clock, through the modules placed); `wrapper` writes
`creda_axil`, plain Verilog around the top; `map` says where everything is, as JSON.
`creda axil DESIGN.v [--top T] --out DIR` writes both.

- **Registers**, by byte offset: `0x000` the id, `CRDA`; `0x004` the inputs' and outputs'
  words; `0x008` control (bit 0: run); `0x00c` step (a count of cycles; reads what is still to
  go); `0x010`, `0x014` the cycles run, 64 bits; `0x018` status (bit 0: stepping). The inputs'
  words from `0x100`, the outputs' from `0x800`, a port wider than 32 bits over several,
  lowest first; a write takes its byte strobes. Too many words for the room is said.
- **The design's clock**: one clock for all the design's clocks, a pulse at each fall of the
  shell's clock while it runs or steps; a write changes an input at the rise, so the design
  never takes an input as it changes, in the FPGA or a simulator. A `BUFGCE` (its input
  inverted) in the FPGA (`CREDA_FPGA`), a latch and an AND in simulation.
- **AXI4-Lite**: a write's address and data taken together, its answer the cycle after; a
  read's data the cycle after its address; `OKAY` always.

| Check | Where |
| --- | --- |
| Nine designs (counter, alu, regfile, fsm, two_clocks, memories, wide, detector, picorv32): a script of a reset, inputs written at random and steps, the outputs read after each, run four ways, the design wrapped and driven over AXI4-Lite as the host will and the design bare, under Icarus and under CReda's simulator: the wrapped the same as the bare at every read, in each; the two simulators the same wherever both know a bit; the id, and the cycles counted equal to those stepped | `cargo test -p creda_fpga`, in `ci` |
| The ports, clocks, words and offsets of the map; too many words said | same |
| `creda axil` on a file: the wrapper and the map written; Verilog that does not read said where | `cargo test -p creda_cli` |

Deliberate breaks: 9. Six caught at once; one the same as what it broke (a byte written from
a wider slice of the data, cut to the same bits); one that no simulation can see (the clock
gate's latch open at the other level: in a simulator the enable changes only at the rise,
when the gate is shut; in the FPGA it is a `BUFGCE`); one missed, the id itself changed
(checked against itself): now checked against `CRDA`. Caught now.

### A2: the build

The HDK's CL folder written; the build on the build instance (started, the HDK and the folder
sent, Vivado run, the DCP to S3, the instance stopped), the AFI made from it and waited for;
the build's log followed live, its timing and utilization reports kept. Or, with a license,
the same on our own Linux machine, as a second place to build: the agent runs one or the
other. Timing not met is said, as LibreLane's is.

Checked by: the stand-in for the AWS steps; one real build of the counter, by hand.

### A3: the run

An F2 instance started from the run template, the AFI loaded, a program of CReda's on it that
takes requests (write inputs, step or run the clock, read outputs, read the cycle count) and
answers; the agent between it and the page. The page's AWS FPGA flow: the AFIs made, one
loaded, inputs set and stepped from the panel as in simulation, outputs shown; stopped when
done or idle.

Checked by: the program against the wrapper in simulation (A1) standing in for the FPGA; one
real run of the counter, by hand.

### A4: the FPGA beside the simulation

A testbench of CReda's (V2) run on the FPGA and in simulation together, cycle by cycle, the
outputs compared, the first difference said with its cycle; the waveform of the FPGA's run
shown with the simulation's. The RISC-V core running a program on both.

### A5: seamless

The page from nothing to a run: setup said and done from the page (what the agent needs, what
the account lacks), a build started from the Transform view, followed, the AFI loaded and run,
the cost shown and the instances stopped; errors (no quota, timing not met, a build failed)
said in words with what to do.

## To be decided

- **Where the agent runs:** in `rustvue` beside CReda, or on the LibreLane server, beside that
  server's own. Either way the page reaches it as it reaches LibreLane.
- **The region,** and whether the account has an F-instance quota yet (asking for one takes AWS
  a day or more).
- **The AWS credentials:** a profile on the agent's machine, set up by `aws configure`; never in
  CReda's files or the page.
- **A spending limit,** and whether build instances may be spot (cheaper, may stop).
- **The HDK's version:** the F2 HDK's current release, its shell and its CL template, read
  before A1's wrapper is fixed, so that the wrapper fits it.
