# Plan: a design run on an AWS FPGA, from CReda

Status: A1 to A5 done: A1 checked in simulation, A2 to A5 against stand-ins for AWS and the
F2. Left: the real account made ready (credentials on the agent's machine, the AMI subscribed,
F instances granted) and the counter built and run on it, by hand.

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
  go); `0x010`, `0x014` the cycles run, 64 bits; `0x018` status (bit 0: busy; see A2's pacing). The inputs'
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

### A2: done (but for the real build)

- **The design's clock, paced.** At 250 MHz (`clk_main_a0`, clock recipe A1) a design such as
  picorv32 would not meet timing in one cycle. So the design takes an edge at most once in 16
  shell cycles, at phase 0; what the host writes reaches it (`staged_*`) at phase 4; what it
  gives is taken for reading (`held_*`) at phase 12. Every path into, out of and through the
  design has 8 cycles or more, and the constraints written for the build say so
  (`set_multicycle_path -setup 8 / -hold 7` on the design, the staged and the held registers).
  The design runs at 15.6 MHz at most. Status bit 0 is busy until the design has what was
  written and the outputs read are what it gives after it: a host waits for it after a write
  or a step. The A1 checks run as before, the drivers waiting.
- **The CL folder** (`creda_fpga::cl`): a run sends the wrapper (with `CREDA_FPGA`), the
  design's files, `ocl.inc` (the wrapper's instance, `CREDA`, on the shell's OCL port),
  `timing.xdc` and `make_cl.py`. On the build machine, the HDK's own `create_new_cl.py` makes
  `cl_creda` of its template; `make_cl.py` puts the instance where the template ties off OCL
  (and refuses a template whose OCL section is not where it was), the design beside it, the
  constraints after the template's. Nothing of the HDK is kept in CReda.
- **The build** (`build.sh`, the build machine's user data): the HDK's f2 branch cloned, the
  run's files from S3, the CL made, `aws_build_dcp_from_cl.py --clock_recipe_a=A1`, the
  checkpoint and the reports to S3, the AFI asked for. Its log and status go to S3 every 20
  s; any failure says its line; timing not met says so and makes no AFI; at the end, done or
  not, the machine shuts down, and so is ended (`terminate` on shutdown).
- **`creda_aws`**, through the `aws` command line of the machine it runs on (its credentials
  stay there): `setup` makes or finds the bucket (closed to the public), the role and instance
  profile `creda-fpga-build` (its bucket, and making AFIs: nothing more), the region's newest
  FPGA Developer AMI on Rocky Linux, and keeps them in `~/.creda/aws.json`; `doctor` checks
  the credentials, bucket, role, AMI (subscribed or not) and the F-instance quota (24 vCPUs
  for an f2.6xlarge); `build` wraps, packs, sends and starts an r6i.2xlarge with 150 GB;
  `status`, `follow` and `runs` read S3 and the AFI's state.
- **`creda aws setup --region R | doctor | build DESIGN.v [--top T] [--follow] | status ID
  [--follow] | runs`.**

| Check | Where |
| --- | --- |
| The A1 checks, paced: the drivers wait on status after each write and step | `cargo test -p creda_fpga`, in `ci` |
| The CL made from a copy of the HDK's template by its own script and `make_cl.py`: renamed, the wrapper in, OCL's tie-offs gone and SDA's kept, the files and constraints in place; read by Yosys with the shell's interfaces; a template it does not know refused | same (the HDK cloned to `target/ext/aws-fpga`) |
| What a run sends; names kept for the build and files not Verilog refused; the build script's steps, in order, no AFI when timing is missed, read by `bash -n` | same |
| Against a stand-in for `aws` (a script keeping an account as files, logging every call): no credentials said; an account made ready from nothing, then found again with nothing made twice; doctor's lines, a quota of 0 and an AMI not subscribed said with what to do; a design built (the packed files, the script, the machine's AMI, type, role, ending, disk, tags); followed through its log and states to an AFI available; a failed build over; Verilog that does not read starting nothing | `cargo test -p creda_aws` |

| The design takes only the staged inputs and its clock; what it gives reaches only the held registers (what the constraints name; no simulator can see it) | `cargo test -p creda_fpga` |

Deliberate breaks: 16. Ten caught at once; one the same as what it broke (the outputs taken as
fresh while a write was pending: the write's staging clears it in the same cycle; that check
was dropped); five missed and caught now: a step not held for a write before it (the drivers
always waited: now a step comes straight after a write half the time), the design given the
inputs or read from its outputs around the paced registers (now the structural check above),
an instance profile left without its role (now given it again in the stand-in), the
template's constraints overwritten and its SDA banner dropped (now the CL compared with the
template line by line).

Not yet: the build on our own Linux machine (with AMD's license); a spending limit; the real
build of the counter.

### A3: the run

An F2 instance started from the run template, the AFI loaded, a program of CReda's on it that
takes requests (write inputs, step or run the clock, read outputs, read the cycle count) and
answers; the agent between it and the page. The page's AWS FPGA flow: the AFIs made, one
loaded, inputs set and stepped from the panel as in simulation, outputs shown; stopped when
done or idle.

Checked by: the program against the wrapper in simulation (A1) standing in for the FPGA; one
real run of the counter, by hand.

### A3: done (but for the real run)

- **The driver** (`creda_fpga::drive`): a `Bus` does reads, writes and waits (`p`: until a
  register's masked bits are a value) on the wrapper's registers, a batch at a time; the
  **line protocol** carries a batch as one line (`r A;w A V;p A M V`, hex) and its answers as
  one line back, or `e WHY`. A `Device` drives a design by its map: in one batch, the inputs
  written, the design waited for, cycles stepped and waited for, the outputs and cycles read.
  So driving an F2 from far off costs one round trip for each thing done. Values as words, from
  hex (`0x…`) or decimal, too wide said.
- **The stand-in FPGA** (`creda_fpga::stand`, `creda fpga serve DESIGN.v`): the design wrapped
  and simulated by CReda, served with the line protocol.
- **CReda's program on the F2** (`creda_fpga.py`, Python, nothing to install): the line
  protocol on slot 0's OCL BAR through AWS's own `libfpga_mgmt` (`fpga_pci_attach`, `peek`,
  `poke`), or on a file with `--bar`, to be checked without an FPGA; a wait that does not end
  is said; each line marks the machine busy.
- **Sessions** (`creda_aws`): `setup` adds the agent's own SSH key (`~/.creda/aws_ssh`) and a
  security group, `creda-fpga-run`, letting SSH in from the agent's address alone (found from
  `checkip.amazonaws.com`, or given; an old address shut when it changes). `session_start`
  takes a run whose AFI is available and starts an f2.6xlarge whose start makes a user `creda`
  with the agent's key (allowed to run only the program as root), installs AWS's FPGA tools
  (`sdk_setup.sh`), loads the AFI, puts the program in place, says `ready` in S3; then a watch
  ends it after 30 minutes idle or 8 hours up, whatever the agent does. `session_open` runs the
  program over SSH (a known-hosts file for each session) and drives it; `session_stop` ends it.
- **The agent** (`creda aws serve`, port 8090): HTTPS for the page (axum; a self-signed
  certificate made beside the token, `--cert`/`--key` for one of your own), CORS and CORP as the
  LibreLane server, a token (made once, kept in `~/.creda/aws_token`, printed at start) wanted
  for all but `health`. Its calls: doctor; runs listed (their small files in one copy, their
  AFIs in one question), one, its log, one started; sessions listed, one started, stopped, its
  map, and `io` (inputs, a step, the outputs and cycles), the session's SSH held open between.
- **The page**: Transform has two views, LibreLane's and **AWS FPGA** (a button in each; the last
  one open kept; `?aws=URL` opens it on an agent). The AWS view: the agent and its token, what
  is ready, the builds and the F2s up; a new build of the project's Verilog or files picked; a
  build followed (its state and log, looked at again every 15 s until it is over) to its AFI;
  **Run on an F2**; the design on it driven: its inputs set, cycles stepped, its outputs and
  cycles read, what was done listed; the F2 stopped.
- **`creda aws session start RUN [--wait] | list | io ID [--set I=V] [--step N] | stop ID`,
  `creda aws serve [--listen A]`, `creda fpga serve DESIGN.v`.**

| Check | Where |
| --- | --- |
| A design with wide and narrow ports and a counter driven on the stand-in, and over the line protocol to it served: wide values over words, cut to their widths, a step taking the inputs written with it, cycles counted; what is not an input and too many words said; a line not taken answered | `cargo test -p creda_fpga` |
| The program for the F2 on a file for its BAR: reads, writes, a wait that holds and one that does not, the file written as the BAR would be, busy marked; a device whose id is not `CRDA` said | same |
| `creda fpga serve`: a 40-bit counter reset and counted over the line protocol; it ends with its input; Verilog that does not read said | `cargo test -p creda_cli` |
| Against the stand-ins for `aws` and SSH: the key and the group made, found again, an old address shut and the new let in; a session not started of a run with no AFI or one pending; started (the F2's type, group, ending, tags, and its start: the key, the program as sent, the AFI, the watch; read by `bash -n`); listed; not opened before it is ready; opened over SSH to the program (its command line), driven; the agent's calls (token, runs, one, its log, sessions, map, io twice on one SSH, a value too wide, calls that are not) ; stopped | `cargo test -p creda_aws` |
| The page against the real agent, on the stand-ins, `creda fpga serve` the F2: a token wanted and a wrong one said; what is ready; a build sent from files picked, followed through its log to its AFI, run on an F2, started, ready; the counter reset, counted to 5 and to 255, `wrap` set; a value too wide said; the F2 stopped and ended; LibreLane's view and back; an agent away said | `node tests/aws.mjs`, in `ci` |

Deliberate breaks: 16. Ten caught at once; four missed and caught now: the cycles' high word
dropped (now a device answered from a script, past 2^32 cycles), an answer short of its batch
taken (now said), the agent's user not let run the program as root (now its `sudo` line
checked), a session's SSH kept after it failed (now a wait that times out, and the next call
opening another). Two the same as what they broke: the page's two guards against a look left
pending (when a build is shown, and when the next look is set), each covering for the other;
the page then would have shown a build again over an F2, a bug met while writing this, which
needs both gone and a look left pending past an F2's start, a race the browser test cannot pin.
The page now follows a build and an F2's start by its own looks (`?awspoll=500` in the test),
not only by Refresh, and the builds list follows them too.

Not yet: the real run on an F2; the F2's address must be reachable from the agent (a public
address, from the default VPC).

### A4: the FPGA beside the simulation

A testbench of CReda's (V2) run on the FPGA and in simulation together, cycle by cycle, the
outputs compared, the first difference said with its cycle; the waveform of the FPGA's run
shown with the simulation's. The RISC-V core running a program on both.

### A4: done (but on a real F2)

- **Vectors from a run** (`creda_fpga::compare`): a VCD of the design (a testbench's, Icarus's,
  `creda play`'s, or the page's own simulation's), the design found in it by its place
  (`tb.dut`, or the top's name as the page writes it); a vector for each rise of the design's
  clock: its inputs and outputs just before the rise. A design with several clocks is taken if
  they rise together in the run, and refused if not: the FPGA gives all one clock. As with
  `creda_wave`'s replay, an input must not change in the instant of the rise that takes it.
- **Replayed** on any device, the F2 or its stand-in: each cycle's inputs written (those that
  changed), the design waited for, its outputs read, one cycle stepped; 256 cycles to a batch,
  so a run of a thousand cycles over SSH is four round trips.
- **Compared** bit by bit where the run knows a bit (an X before a reset is not compared): the
  cycles that differ, the first twenty differences (cycle, time, output, the run's value, the
  FPGA's); **both runs as one VCD** (`simulation.*`, the run's inputs and outputs, `fpga.*`, the
  FPGA's outputs, at each cycle) for GTKWave or Surfer.
- `creda fpga compare DESIGN.v --vcd RUN.vcd [--scope S] [--cycles N] [--out BOTH.vcd]` on the
  stand-in; `creda aws session compare ID --vcd …` on an F2; the agent's
  `POST /api/aws/sessions/ID/replay`; in the page (WebAssembly: `fpga_cycles`,
  `fpga_compare`), in an F2's view, **Beside the simulation**: the simulation's own run (if the
  page simulates the design the F2 has) or a VCD file, replayed and compared there, the
  differences listed, both runs saved.
- Deliberate breaks: 13. Nine caught at once; four missed and caught now: the outputs read
  without waiting for the design to have the cycle's inputs (every output of the counter and
  picorv32 is a flop's: now a design whose output follows an input), the FPGA's values in the
  VCD of both runs given the run's (checked only where they agree: now where they differ), the
  check of clocks rising together gone (now `two_clocks`), a session's SSH kept after a replay
  failed (now a replay that times out, and the next opening another).
- Not done: the two runs drawn in the page's own waveform view (the VCD of both opens in
  GTKWave or Surfer); comparing as the run goes rather than after.

| Check | Where |
| --- | --- |
| Icarus's run of the counter's testbench (261 cycles) replayed on the stand-in a batch at a time: the same; X before reset not compared; both runs as one VCD, read back | `cargo test -p creda_fpga`, in `ci` (`cargo xtask ref` first) |
| A stand-in made to give one bit of `q` wrong at cycle 100: found there, once, said with its time and both values | same |
| picorv32 running every RV32I instruction (Icarus's run of `tb_rv32i`): its 1187 cycles, 361713 bits, the same on the stand-in | same |
| A run with the design not where it is said to be; at most N cycles; a run replayed on another design; two clocks that do not rise together (`two_clocks`) refused | same |
| An output that follows an input straight through: read with the cycle's input, the design waited for | same |
| In WebAssembly, the page's own kind of run: its cycles, the same, and a difference at its cycle; a place not in it said | `cargo test -p creda_web` |
| `creda fpga compare`: the same, both written; a run that differs: the cycle said, failure | `cargo test -p creda_cli` |
| The agent's `replay` against the stand-ins: the cycles' outputs, the last inputs written; inputs not the design's, a cycle short, a value too wide, no inputs said | `cargo test -p creda_aws` |
| The page against the real agent: Icarus's run of the counter's testbench, picked as a file, replayed on the F2: its place not said and said, the same, 261 cycles, 2340 bits; both runs saved; the run altered (q 7 for 5) found in `q` for the 4 cycles it holds; the page's own run refused, as it simulates another design | `node tests/aws.mjs` |

### A5: seamless

The page from nothing to a run: setup said and done from the page (what the agent needs, what
the account lacks), a build started from the Transform view, followed, the AFI loaded and run,
the cost shown and the instances stopped; errors (no quota, timing not met, a build failed)
said in words with what to do.

### A5: done

- **Made ready from the page.** The agent's checks (`creda_aws::ready`), each with how to fix
  it: the credentials (by hand on the agent's machine: `aws configure`, said with what the user
  needs); the setup, when there is none, or its bucket or role gone (the page does it: a region,
  a spending limit, **Set up**); the FPGA Developer AMI not subscribed (a link to it in AWS
  Marketplace); too few F instances (a link to the very quota in Service Quotas, in the region,
  and what to ask for); the limit. **Check again** after. Builds wait until all is ready.
- **What it costs.** On-demand prices from AWS's own price list (Linux, the region; looked up
  once); what runs now, builds and F2s, from EC2: each with its price an hour, how long it has
  run and what it has cost so far; the total an hour against the limit; what a build and an F2
  cost, said before starting either. A build's machine can be stopped from the list or its pane.
- **A limit.** Dollars an hour for all that runs at once ($10 at first; set in the setup, the
  page, or `creda aws limit`): a build or an F2 that would go over it is not started, and that
  is said with what runs and what it costs.
- **Errors in words.** AWS's refusals to start a machine said with what to do and where: no
  vCPUs of the kind (the quota, linked), the AMI not subscribed (Marketplace, linked), none free
  in the region, the build role just made and not known yet, the agent's user without a
  permission. A build that never started says why in its status. A build that missed timing
  says so, what to do, and shows its timing report at once (every report of a build can be
  opened); a build that stopped, or an AFI AWS could not make, says where to look. Links in what
  the agent says open in AWS's console.
- **The agent kept running**: `creda aws service` writes a systemd user unit (restarted if it
  ends) and says how to enable it; the page, when the agent does not answer, says how to start
  it.
- An F2's pane, opened, now only looks (what the design gives), its inputs left as they are.
- `creda aws doctor` prints each fix; `creda aws costs`, `stop ID`, `limit N`, `service`.
- Deliberate breaks: 15. Twelve caught at once; three missed and caught now: the limit judged
  on the new machine alone, not with what runs (the limit tried was under an F2's own price: now
  $2.20, an F2 alone under it, not with the build that runs), the price asked of us-east-1
  whatever the setup's region (the stand-in answered any region: now its prices are a region's),
  the agent saying ready whatever its checks said (only ever asked when all was: now asked with
  no F instances too).

| Check | Where |
| --- | --- |
| Against the stand-in for `aws`: the checks and their fixes (quota linked to its region's console, the AMI to Marketplace, no credentials by hand, no setup by the page); prices from the price list (asked in us-east-1, of the setup's region); what runs, its type, price and start; the limit refusing an F2 with what runs, though alone it fits; set and refused at 0; AWS refusing (no vCPUs, not subscribed) said with links, the run not started saying why; none free said; reports listed and read, a name that is not one refused; the agent's calls (doctor, not ready and ready, costs, limit, reports, setup with a limit); a build stopped by hand, its machine ended, its status said | `cargo test -p creda_aws` |
| The page from nothing, against the real agent: the setup asked for and done from the page (region, limit), the bucket and role made; F instances lacking, how to have them and where; granted, checked again, ready; the prices and the limit before anything runs; a build's cost while it runs; an F2 refused over a lowered limit, and by AWS with the quota linked; a build missing timing said, its timing report shown, another opened; a build machine stopped from what runs; an F2's pane opened again only looking | `node tests/aws.mjs` |
| The service's unit: the agent run, started again if it ends | `cargo test -p creda_aws` |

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
