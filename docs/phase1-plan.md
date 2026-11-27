# CReda Phase 1: Cell Sim Core

Nov 26, 2026 · detailed plan for phase 1 of `system-plan.md`

## Outcome

A native command line simulator that loads a Yosys JSON netlist, simulates it with 4-state logic, and is proven correct against an independent reference. No editor, no browser UI.

Phase 1 is done when all of these hold:

1. `creda sim` runs PicoRV32 executing a compiled RV32I program to completion.
2. Every public signal matches the Icarus reference at every timestamp, for PicoRV32 and for the whole test corpus, in both power-up modes.
3. Every supported cell type passes randomized conformance against `simlib.v`.
4. The event engine and the levelized engine agree on every corpus design and on fuzzed netlists.
5. `creda_core` and `creda_sim` build for `wasm32-unknown-unknown`, and the benchmark runs under Node.
6. A measured cycles per second number exists for native and WASM, with a target written into the system plan.
7. The partition size report for PicoRV32 exists, and the partitioned queue question is answered.

## Confirmed in rustvue

These were run in the container on Nov 26, 2026 and shape the plan. Nothing here is assumed.

| Check | Result |
| --- | --- |
| Pass script on PicoRV32 | 513 cells, 25 cell types: `$add $and $dff $dffe $eq $ge $logic_and $logic_not $logic_or $lt $mem_v2 $mux $ne $not $or $pmux $reduce_and $reduce_bool $reduce_or $sdff $sdffce $sdffe $shl $sub $xor` |
| Wide ports | 11 of 1744 cell connections are wider than 64 bits (`$pmux` B inputs, memory port buses), so the multi-word path is needed from the start |
| Memory shape | one `$mem_v2`: 32 x 32, 2 async read ports, 1 clocked write port with per-bit enable |
| Yosys JSON | bit-level: every bit has an integer ID, constants are the strings `"0" "1" "x" "z"`, parameters are binary strings |
| Cell semantics source | `/usr/share/yosys/simlib.v` has a Verilog model for every internal cell (102 modules) and runs under Icarus 12 with `-g2012` |
| Netlist oracle | `write_verilog -noexpr -norename` plus `simlib.v` under Icarus simulates the exact cells we load |
| X poisoning | without `setundef -zero` the PicoRV32 netlist never leaves X after reset, even with all flops and memory forced to 0 |
| Fix | with `setundef -zero` the netlist matches RTL exactly on the smoke program (store at 215 ns, trap at 265 ns), with flops powering up X |
| Tristate | without the `tribuf` pass, `oe ? d : 'bz` stays a `$mux` with a Z constant, which `setundef -zero` then zeroes; see M3 |
| Latch | `always @* if (en) l = a` becomes `$dlatch` |
| RISC-V compiler | `gcc-riscv64-unknown-elf` 14.2 with picolibc, installed; builds RV32 with `-march=rv32i -mabi=ilp32` |
| Machine | 24 cores, 62 GB RAM, 183 GB free |

The smoke testbench is now `tests/designs/picorv32/tb.v`.

## Measured on PicoRV32 at M1

From `creda info target/ref/picorv32/design.json`:

| Measure | Value |
| --- | --- |
| Design cells | 513 in 25 types, identical to Yosys `stat` |
| Wiring inserted | 215: 153 `$creda_join`, 62 `$slice` |
| Signals | 803, 7030 bits, 66 constants, 11 wider than 64 bits, widest 160 |
| State | 591 flop bits in 105 flops, one 1024 bit memory |
| Clock domains | 1, `posedge clk` |
| Combinational depth | 14 levels |
| Combinational loops | 0 |
| Partitions | 15; the largest holds 500 of 623 combinational cells (80%), the next 97 |

The partition numbers are the early answer to exit criterion 7. One partition holds four fifths of the logic, so per-partition queues and parallel partitions have little to work with on this core. The decision stays at M7, when there are timings to go with it.

Wiring adds 42% more cells than the design has. Its cost is measured at M7; joins and slices are the cheapest kernels there are, and constant folding them into their readers is a known option.

## Cell conformance at M2

M2 was widened from the 25 PicoRV32 cell types to every supported cell: all 45 combinational cells, the 11 flops, the 4 latches and `$mem_v2`. Tiers B and C from the kernel table are therefore done, and M5 keeps only the tristate bus decision and the remaining corpus designs.

`cargo xtask conform` runs 100 parameter sets of 400 input vectors for each of the 61 cell types, 2.44 million vectors in all, through the cell's model in `simlib.v` under Icarus, and requires the kernel to give the same output after every vector. Widths run from 1 to 130 bits, with X and Z inputs throughout. It takes a few seconds and is part of `cargo xtask ci`.

The kernels are the reference implementation: written to be plainly the same as the Yosys models, not to be fast. Fast paths arrive at M4 and M7 beside them and are checked against them.

### What the references got wrong

Running the kernels against the references found faults in the references. Each is handled explicitly, and none is papered over.

| Finding | Handling |
| --- | --- |
| Icarus Verilog returns 0 for an unsigned division wider than 64 bits when the dividend's top bit is set | division conformance is limited to 64 bits; the wide path is tested against native 128-bit arithmetic |
| Icarus does not follow the IEEE 1364 table for negative exponents consistently | conformance uses non-negative exponents; negative ones follow the IEEE table and are unit tested |
| When an unknown condition selects between two Z bits, IEEE 1364 says X, but Icarus and Yosys's own evaluator both give Z | the kernels give Z, matching both references |
| The `simlib.v` flops and latches race when several inputs change in the same instant: the result depends on the order the simulator processes them in | a kernel step takes the new value of every input at once; conformance changes one input per step, where the model has one right answer |
| The `$mem_v2` model tests clocks with `casez`, so a Z clock matches any edge, and the model then retriggers itself forever | a Z clock is treated like X, no edge; unit tested |
| The `$mem_v2` model also loops forever when a read port with no clock has a reset active | Yosys never generates this; conformance keeps those resets inactive, and the kernel handles the case without looping |

### Semantics worth knowing

- **Edges.** A flop's clock is first compared with its active level, giving 1, 0 or X, and an edge is Verilog's `posedge` of that: 0 to 1, 0 to X, or X to 1. So a clock going from 0 to X does capture data. This is the Yosys model's behavior, kept as is.
- **Unknown conditions do not hold.** An enable or reset that is X is treated as inactive.
- **Memory.** One step does clocked reads of the old contents, then writes, then unclocked reads of the new contents, then read port resets. A write port with no clock wins over a clocked one at the same address. The model evaluates once at power-up, so an unclocked read port shows the initial contents from the start.
- **Arithmetic.** Any X or Z in an operand makes the whole result X, as does division by zero.

## Replay results at M3

`cargo xtask check` now compares CReda with the Icarus reference on every public signal at every instant, in both power-up modes. All of it matches.

| Design | Testbench | Signals | Instants |
| --- | --- | --- | --- |
| counter | count, hold, wrap | 5 | 523 |
| hier | two widths of one module | 20 | 9 |
| loop_sr | set, hold, reset on a gate latch | 4 | 11 |
| tribus | float, drive, fight | 5 | 9 |
| picorv32 | four instruction smoke test | 170 | 68 |
| picorv32 | `rv32i`: every RV32I instruction, 62 checked results | 170 | 2980 |

The RV32I run takes 575,000 cell evaluations and a quarter of a second, including reading a 4.5 MB reference.

### What M3 found

- **`setundef -zero` also zeroes Z constants.** A tristate driver written as `en ? d : 'bz` reached CReda as a mux with a 0 input, so the bus never floated and the netlist no longer behaved like the RTL. The `tribuf` pass now runs before `setundef`, turning those muxes into `$tribuf` cells. This settles the tristate question the plan had left for M5.
- **A testbench must not change an input on the edge that samples it.** The first PicoRV32 testbench released reset in the same instant as a clock edge, and the comparison failed there. Verilog leaves that order open, and a VCD does not record it. The rule is in `tests/designs/README.md`, and the testbenches drive inputs 1 ns after the edge.
- **Icarus gives a vector its own VCD code on each side of a port.** So `tb.q` and `tb.dut.q` are separate signals in the file, and the comparison reads the ones inside the design.

The ordering rules are under "Two engines at M4" below; the engine was reworked there.

## Two engines at M4

There are now two engines, chosen with `--engine event|level`. They share one model of an instant:

1. Logic and latches are evaluated until they go quiet.
2. Then every flop and memory with a changed input is evaluated, all seeing the same settled values, and their outputs change together.
3. If that changed anything, back to 1.

They differ only in step 1. The event engine works in rounds and is the reference. The level engine evaluates logic once, in dependency order, and repeats only the cells that are in a loop. That makes the level engine the hybrid the plan described: there is no separate third engine. Unit delay stays with the event engine.

### What agrees with what

| Check | Compared | Result |
| --- | --- | --- |
| Corpus | event, level and Icarus, both power-up modes | all match |
| Loose fuzz | event and level, on netlists with clocks and resets taken from anywhere | 20,000 netlists, 21 million output values, no difference |
| Strict fuzz | event, level and Icarus, on netlists with one right answer | 20,000 netlists, 21 million output values, no difference |

`cargo xtask ci` runs 1,000 of each. `cargo xtask fuzz <count>` runs more; `FUZZ_SEED` picks the starting seed, and a failure prints the seed and the netlist as Verilog. About half the compared values are fully known and a tenth change from one step to the next, and the test fails if either falls too low to mean anything.

A fuzz netlist has 6 to 36 cells of every supported type except `$pow`, wired to random bits of earlier signals, with half the flop data inputs fed back from later ones, and memories with clocked writes.

### What M4 found

- **Flops must wait for logic.** As first built, the event engine evaluated a flop as soon as its clock changed. For a flop clocked from another flop's output, that sampled data halfway through settling, and what it captured depended on logic depth. Both engines now evaluate flops only once logic is quiet. PicoRV32 and the rest of the corpus were unaffected.
- **Inserted wiring made glitches.** The slices and joins that elaboration inserts each took an evaluation round in the event engine. A latch whose set and clear words were assembled from a flop's bits saw, for one round, a word with some bits old and some new, and latched on it. Wiring is now evaluated the instant an input changes, so it takes no round, and no time under unit delay either. The loose fuzz found this at netlist 323.
- **One input on two controls of a flop races inside the Yosys model.** With set and clear driven from the same input, the model's result depends on which of its internal wires updates first. CReda takes both new values at once.
- **Icarus does not propagate a constant Z through a gate.** If a gate's input has been Z since time zero, Icarus leaves the output floating, where IEEE 1364 says X. CReda gives X.

The last two are faults in the references, so strict netlists avoid them. Loose netlists keep both.

### Where the engines may still differ

A latch whose enable, set or clear is driven by logic that glitches within an instant. The event engine's latch can capture during the glitch; the level engine sees only settled values. Neither is wrong: real hardware would depend on delays that zero delay simulation does not have. Fuzz netlists drive latch controls from inputs and from flop outputs, which do not glitch.

### What the level engine saves so far

| PicoRV32, RV32I program | Event | Level |
| --- | --- | --- |
| Cell evaluations | 569,941 | 536,603 |
| Rounds and passes | 15,512 | 13,684 |

Only 6% fewer evaluations. On this core most logic changes every cycle, so there is little to skip, and both engines still pay for the same slow reference kernels. The level engine's real value is its fixed evaluation order, which is what M7 needs to replace the per-cell bookkeeping with a flat array of operations.

## The full corpus at M5

Fifteen designs. Fourteen are simulated, by both engines in both power-up modes, and match Icarus on every public signal at every instant; the fifteenth must be refused. In every one the Yosys netlist also prints what the RTL prints.

| Design | What it covers | Signals | Instants |
| --- | --- | --- | --- |
| counter | clocked path, synchronous reset, enable | 5 | 523 |
| hier | hierarchy, parameters, constant ports, feed-through | 20 | 9 |
| alu | add and subtract with carry and overflow, signed and unsigned compare, shifts, rotate, widening multiply, signed divide, divide by zero | 15 | 113 |
| muxes | case on an index, case on a one-hot select, priority chain, indexed part select | 11 | 8 |
| memories | RAM read directly and through a register, ROM filled in an initial block, RAM with byte enables | 13 | 39 |
| fsm | sequence detector twice, with synchronous and with asynchronous reset, reset pulled between clock edges | 13 | 58 |
| latches | open high, open low, with asynchronous reset, unknown enable | 6 | 15 |
| clocks | clock divided by a flop, clock gated by a latch and AND gate, a flop sampled by the clock it makes | 12 | 68 |
| two_clocks | unrelated clocks, a request passed through a two flop synchronizer | 10 | 135 |
| wide | 128 bit accumulator, multiply, shifts, compares and reductions | 16 | 15 |
| initvals | registers with declared starting values and no reset, one only partly given | 6 | 13 |
| loop_sr | a latch from two NOR gates | 4 | 11 |
| tribus | two tristate drivers on one bus | 5 | 9 |
| picorv32 | the reference core: a smoke test and every RV32I instruction | 170 | 68 and 2980 |
| reject_print | `$display` in clocked code, which must be refused | | |

Between them they use 37 of the 61 supported cell types. The rest, such as flops with set and clear and memories with clocked read ports, are not something `scripts/elab.ys` produces from ordinary Verilog; they are covered by conformance and by the fuzzer.

### Declared initial values

A declaration such as `reg [7:0] count = 8'hf0;` reaches the netlist as an `init` attribute on the net. Elaboration moves it onto the signal, and a flop or latch starts with it. Bits the design does not give stay X, or become 0 in a zero power-up.

The reference needed the same. Its flops are instances of the `simlib.v` cells, which know nothing of the attribute, so `creda zero-init` became `creda power-up`: it writes Verilog that sets each flop to its declared value, and for the zero power-up also zeroes whatever is still unknown. Both reference runs now use it.

### What M5 found

- **`setundef -zero` also hides state that is never written.** A register bit that only ever holds its own value, with no reset and no initial value, is removed by Yosys as undriven and then zeroed. The RTL shows X there forever; the netlist shows 0. This is the same trade as for don't-cares, recorded under risks: the script trades some X for a design that can leave reset.
- **Verilog does not look at time zero the way hardware does.** A flop model reacts to a reset edge, and a latch model to a change of an input. A value that is already there at the start, from a declaration, is neither, so Icarus leaves such a flop or latch unknown until something moves. CReda evaluates every cell at time zero, so a reset that is active from the start resets at once and an open latch shows its data, which is what hardware does. The two therefore differed at time zero in three designs. CReda's behavior is kept; the testbench rules now say how to give the reference a real edge.
- **A flop sampled by the clock it generates gets the new value.** In `clocks`, a counter on the fast clock is sampled by a flop on the divided clock that the same edge produces. RTL, netlist and both engines all capture the count after the edge, which is the ordering rule from M4 confirmed against Icarus.

### What is still unverified

- **Zero power-up of memories with clocked read ports.** `scripts/elab.ys` does not run `memory_dff`, so no netlist it produces has such a port, and `creda power-up` does not know where the reference would keep one's read register. The kernel itself is covered by conformance.
- **Unit delay** still has no outside reference.

## Snapshots and WebAssembly at M6

### Snapshots

`Sim::snapshot` records everything about a simulation that changes as it runs: signal values, what each cell stores and last saw, the cells waiting to be evaluated, changes scheduled for later, and the time. `Sim::restore` returns to it, in the same simulation or in a new one of the same design.

| Check | Result |
| --- | --- |
| Random netlists: snapshot at a random step, run on, restore, and compare everything after with an uninterrupted run; then the same into a new simulation | 900 points in `cargo test`: 300 netlists, each on the event engine, the level engine, and the event engine with unit delay |
| Every corpus testbench with 100 rewinds, zero power-up, both engines | still matches Icarus at every instant |
| PicoRV32 RV32I with 250 rewinds, zero and unit delay | waveform file byte identical to a run with none |

A rewind takes a snapshot, runs up to eight instants ahead unrecorded, and restores. `creda sim` and `creda compare` take `--rewinds <n>`, and `cargo xtask check` uses it on the zero power-up runs.

The test was checked against itself: leaving any one part of the state out of `restore` makes it fail. That found a hole at first. Unit delay runs let every change work through before each snapshot, so a restore that forgot the scheduled changes passed; those runs now snapshot with changes still on their way.

### WebAssembly

`creda_web` is the bindings crate: `simulate` and `compare`, taking the netlist as Yosys JSON and the reference as VCD text, and doing the work with the same code as the `creda` command. `cargo xtask wasm` builds it with `wasm-pack` and runs every testbench of every design through it under Node, on both engines.

| | Result |
| --- | --- |
| Runs | 30: 15 testbenches on 2 engines |
| Waveforms | byte for byte the same as native `creda sim`, every run |
| Size | 562 KB, not yet passed through `wasm-opt` |

### The first speed numbers

For the PicoRV32 RV32I program, 1,186 clock cycles, reading and elaborating included:

| | Time | Cycles per second |
| --- | --- | --- |
| Native | 250 ms | about 4,700 |
| WebAssembly under Node 24 | 357 ms | about 3,300 |

WebAssembly takes 1.4 times as long as native. On the small designs the ratio looks far worse, but that is a few milliseconds of start-up, not simulation. The risk recorded in the plan, that WebAssembly might be much slower than native, has not come true so far.

Both numbers are slow in absolute terms, and that is expected: these are the reference kernels, which allocate for every value. M7 is where that changes, and 1.4 is the ratio to watch while it does.

## Speed at M7

### The fast engine

A third engine, `--engine fast`, built beside the two reference engines and checked against them. It follows the same model of an instant and must give the same results. What differs is how the work is done: one flat array holds every signal, each cell is compiled once into an operation, operands of up to 64 bits with nothing unknown run as plain machine arithmetic, only what changed is evaluated, and anything unusual goes to the reference kernel for that cell.

| Check | Result |
| --- | --- |
| Corpus | fast, level, event and Icarus agree on every design, both power-up modes |
| Loose fuzz | 20,000 netlists on all three engines, no difference |
| Strict fuzz | 20,000 netlists on all three engines and Icarus, no difference |
| Snapshots | 80,000 random points across the engines resume exactly |
| WebAssembly | byte identical waveforms to native on all three engines |
| Deliberate breaks | twelve fast paths broken one at a time; the fuzzer caught every one |

The fuzzers earned their keep during the tuning. Twice a rework of the fast engine was wrong in a way no corpus design showed, a fallback that read wiring no longer kept up to date, and zero fill read from the wrong place, and both were caught within seconds.

### Numbers

PicoRV32 running `fw/bench.S`, a loop over a checksum, from `cargo xtask bench`. Every run writes the same checksum in the same number of clock cycles.

| Simulator | Clock cycles per second | Against CReda fast |
| --- | --- | --- |
| CReda fast, native | 310,000 | 1 |
| CReda fast, WebAssembly in Node 24 | 217,000 | 0.70 |
| CReda level | 12,700 | 0.04 |
| CReda event | 11,800 | 0.04 |
| Icarus Verilog on the RTL | 108,000 | 0.35 |
| Icarus Verilog on the cell netlist | 13,000 | 0.04 |
| Verilator | 15,200,000 | 49 |

- The fast engine is 26 times the reference engines, and nearly 3 times Icarus on the RTL.
- WebAssembly runs at 70% of native.
- Verilator is 49 times faster. It compiles the design; CReda interprets it. Closing that needs code generation, which `docs/speed-notes.md` describes and phase 1 does not attempt.

### The target

**One million clock cycles in under five seconds in the browser**, that is 200,000 cycles per second in WebAssembly. Met, at 217,000.

On PicoRV32, which takes about six cycles an instruction with this memory model, that is some 35,000 instructions a second: a program that prints a few lines through a C library in a second or two, and a loop of a million instructions in half a minute. It is enough to develop and debug a core of this size interactively. It is not enough to boot an operating system, and no interpreter will be.

### Partitioned queues: removed

The system plan proposed splitting the design at flops into partitions with a queue each, skipping idle partitions and running them in parallel. The measurement from M1 decides it: PicoRV32's logic falls into 15 partitions and one of them holds 500 of the 623 cells. There is nothing to run in parallel and little to skip as a block.

What the idea was after, not doing work where nothing changed, the fast engine does cell by cell, which is finer. The section is removed from the system plan, with a note on what would reopen it: a design made of many loosely coupled blocks.

### How the tuning went

Each step was chosen from a profile and kept only if the fuzzers still passed.

| Step | Cycles per second |
| --- | --- |
| Reference engines | 12,000 |
| Fast engine, first version | 117,000 |
| Flops evaluated only on their active edge, the memory compiled, small results compared in registers | 224,000 |
| The flops of a clock handled as a group | 224,000 |
| Operands read from their source signals, so most slices and joins are never evaluated | 310,000 |

The third row removed a large share of the instructions the profiler counted and changed the speed not at all, a reminder that instruction counts are not time. The last row is the one that mattered most: PicoRV32 has 215 inserted slices and joins beside its 513 cells, the cost that M1 flagged, and most of them are now never evaluated.

## Scope

**In.** Yosys JSON reader, hierarchical IR, elaboration to a flat netlist, 4-state values, kernels for the full word level cell set, event engine, levelized engine, hybrid of the two, zero delay and unit delay, X or zero power-up, VCD output, reference comparison, snapshot and restore, benchmark, CLI.

**Out, with the phase that owns it.**

| Item | Phase |
| --- | --- |
| RON file format, schematic geometry | 2 |
| Web Worker, shared memory, waveform viewer | 3 |
| Per-cell rise and fall delay tables, transport delay, Liberty | 3 or later |
| ALU and FSM native models | 5 |
| Verilog export, YoWASP in the browser | 7 |
| Compressed history, checkpoint scheduling, parallel partitions | 8 |

## The oracle

The whole phase rests on having a reference that is independent of our code and uses exactly our semantics.

**Pinned pass script** (`scripts/elab.ys`, parameterized by top module):

```
hierarchy -top <top>; proc; opt; memory_collect; opt; tribuf; setundef -zero
```

**Three levels of checking.**

| Level | What is compared | Reference |
| --- | --- | --- |
| Cell | one kernel, random widths, signedness and 4-state inputs | the cell's module in `simlib.v`, run under Icarus |
| Design | every public signal at every timestamp | Icarus running the `-noexpr` netlist with `simlib.v` |
| Engine | event engine against levelized engine | each other, on the corpus and on fuzzed netlists |

**Why the netlist and not the RTL.** RTL simulation is X-optimistic (`if (x)` takes the else branch) and a cell netlist is not, so the two legitimately differ. The netlist under `simlib.v` uses the same cells and the same semantics we implement, so any difference is our bug. The RTL run is kept only as a sanity check that the pass script preserved behavior.

**Replay.** The Icarus testbench is the only stimulus. Its VCD drives our top level inputs, and every other public signal is compared. No stimulus language is needed in phase 1.

**Comparison rule.** Compare final values per timestamp, on ports and public nets, matched by hierarchical name. The first mismatch reports the time, the signal, both values, and the driving cell.

**Yosys `sim`** is a second opinion when our result and Icarus disagree and the cause is unclear. **Verilator** on the RTL is the speed ceiling, and Icarus is the speed floor.

## Workspace

```
creda/
  Cargo.toml              workspace
  rust-toolchain.toml     pinned stable, wasm32 target
  crates/
    creda_core/           values, IR, elaboration
    creda_hdl/            Yosys JSON reader, simlib-instance Verilog writer (for fuzzing)
    creda_sim/            kernels, event engine, levelized engine, snapshot
    creda_wave/           VCD writer, VCD reader for replay and compare
    creda_cli/            the `creda` binary
  xtask/                  reference generation, conformance runs, CI entry point
  scripts/elab.ys
  tests/designs/<name>/   <name>.v, tb.v, optional firmware
  docs/
```

- `creda_core` and `creda_sim` do no file, clock or thread access, so they compile to WASM unchanged.
- Dependencies stay few: `serde` and `serde_json` for the reader, `clap` for the CLI, `thiserror` for errors, `proptest` for randomized tests. A VCD reader crate is chosen at M3 after checking what is current; the fallback is a small hand written one, since VCD is simple.
- `cargo xtask ci` runs format, clippy, tests, the WASM build, and the fast part of the corpus. It is the single definition of "green".

## Design

### Values

- Two bitplanes per signal, `a` and `b`, in the Verilog VPI encoding: 0 is (0,0), 1 is (1,0), Z is (0,1), X is (1,1). A signal is fully known when `b` is zero.
- All signal state lives in one flat `Vec<u64>` arena. Each signal has an offset and a word count.
- Signals of 64 bits or fewer use one word per plane and take the fast kernels. Wider signals take a generic multi-word path.
- Every kernel checks `b == 0` on its inputs first and runs a plain 2-state operation when true. Real designs spend almost all their time there after reset.

The flat arena is what makes snapshot and restore a memory copy, and later lets the worker expose state through a SharedArrayBuffer without a redesign.

### IR and elaboration

1. **Read.** JSON becomes hierarchical `Module`, `Instance`, `Net` values. The IR is bit level, like the Yosys netlist: a module owns numbered single-bit wires, and ports, nets and connections are lists of wire or constant references. A word level schematic lowers to this form directly. `serde` is not derived yet; the file format is phase 2 work and will define its own types.
2. **Flatten.** Instances of modules are expanded, with hierarchical names kept for every public net.
3. **Bits to words.** Yosys connects individual bits. Each cell output port becomes one signal. A cell input that is exactly one whole signal reads it directly, which is the common case. Any other input gets an explicit `$slice` or `$creda_join` cell inserted, shared between all readers of the same bits, so kernels only ever read whole signals. `$creda_join` takes any number of inputs, where Yosys `$concat` takes two.
4. **Drivers.** A bit nothing drives reads as Z and is counted in the report. Bits with several drivers get a `$creda_resolve` cell with tristate resolution, one per run of bits that share the same drivers.
5. **Clock domains.** Flops are grouped by clock signal and polarity.
6. **Loops.** Strongly connected components of the combinational graph are found and marked for the event engine.
7. **Checks.** An unknown cell type, or a supported cell with an unsupported parameter combination, is an error naming the cell and its source location. Nothing is skipped silently.

### Kernels

Semantics are defined by `simlib.v`. Kernels are pure functions over arena slices, shared by both engines.

| Tier | Cells | When |
| --- | --- | --- |
| A | the 25 types PicoRV32 uses | M2, done |
| B | remaining unary, binary, reduce and compare cells; `$xnor $pos $neg $le $gt $eqx $nex $shr $sshl $sshr`; flop family `$adff $adffe $aldff $aldffe $dffsr $dffsre`; latches `$sr $dlatch $adlatch $dlatchsr`; `$slice $concat $buf` | M2, done |
| C | `$mul $div $mod $divfloor $modfloor $pow`, `$shift $shiftx`, `$bmux $demux $tribuf`, full `$mem_v2` (sync read, transparency, priority, reset, init) | M2, done |
| Rejected with a clear error | formal cells (`$assert $assume $anyconst` and relatives), `$specify*`, `$print $check`, `$fsm`, `$alu $macc $lut $sop $fa $lcu`, pre-collect memory cells | M1 |

Width extension and signedness (`A_SIGNED`, `A_WIDTH`, `Y_WIDTH`) are where cell bugs hide, so conformance draws widths from 1 to 130 and both signedness settings for every cell.

### Engines

This is the design as built; the reasoning is under "Two engines at M4".

Both engines are one type, `Sim`, sharing the netlist, the kernels and the signal values, with `poke`, `peek`, `read`, `settle`, `advance`, `snapshot` and `restore`.

**Event engine.** Logic is evaluated in rounds until quiet. With unit delay, every cell's output is instead scheduled one time unit later. Loops are reported if they do not settle. It is the reference.

**Level engine.** Logic is evaluated once in dependency order, with the cells of each loop repeated until stable. Zero delay only. This is the hybrid of the original plan; a separate third engine was not needed.

**Both.** Flops and memories are evaluated only when logic is quiet, together, on the settled values. Wiring cells are evaluated the instant an input changes.

**Power-up.** Flops and memories start X or 0, chosen per run. A memory's `INIT` parameter and the initial values declared for flops are honored in both modes.

**Determinism.** Same netlist, same stimulus, same result, bit for bit, on native and WASM. Snapshot, restore and continue must equal an uninterrupted run. This is tested, because checkpoints and time travel later depend on it.

### CLI

| Command | Does |
| --- | --- |
| `creda info <json>` | cell counts by type, signal widths, clock domains, loops, partition sizes; `--cells` prints only the counts, `--top` names the top module |
| `creda sim <json> --ref ref.vcd --vcd out.vcd` | replays inputs from a reference VCD, writes our VCD |
| `creda compare <json> --ref ref.vcd` | replays and reports the first mismatch, exit status nonzero on mismatch |
| `creda power-up <json>` | writes Verilog that gives a reference simulation the design's declared initial values, and zero elsewhere with `--powerup zero` |
| `creda bench <json> --hex fw.hex --loops <n>` | runs PicoRV32 against a built in memory model, with no waveform file, and prints cycles per second |

Common flags: `--powerup x|zero`, `--engine event|level|fast`, `--scope tb.dut`, `--rewinds <n>`; `sim` also takes `--delay zero|unit`.

## Test corpus

Each design is small, targets one risk, and has a self checking Icarus testbench.

| Design | Risk it covers |
| --- | --- |
| counter, shift register | basic clocked path |
| ALU, comparator, barrel shifter | arithmetic, signedness, width extension |
| mux tree, one-hot `$pmux` | select with X, no select, several selects |
| register file, RAM, ROM | `$mem_v2` ports, write enables, init |
| FSM with sync reset, FSM with async reset | flop variants, reset release |
| D latch, SR latch from gates | latches, combinational loop on the event engine |
| tristate bus with two drivers | Z resolution, decides whether the script needs `tribuf` |
| gated and divided clock | derived clocks, delta ordering |
| two clock domains | domain grouping |
| wide datapath, 128 bits | multi-word path |
| two level hierarchy with parameters | flattening and names |
| PicoRV32 with firmware | everything at once, and speed |

PicoRV32 firmware comes in three sizes: the hand assembled four instruction smoke test already working, an assembly test set covering each RV32I instruction, and one compiled C program that prints through a memory mapped UART.

## Milestones

Each milestone ends in a check that either passes or does not.

| Milestone | Status |
| --- | --- |
| M0 | done Nov 26, 2026 |
| M1 | done Nov 26, 2026 |
| M2 | done Nov 26, 2026, extended to the full cell set |
| M3 | done Nov 26, 2026 |
| M4 | done Nov 26, 2026 |
| M5 | done Nov 26, 2026 |
| M6 | done Nov 26, 2026 |
| M7 | done Nov 27, 2026 |

Phase 1 is complete. All seven exit criteria under "Outcome" hold.

**M0. Workspace and oracle.** Repository, workspace, toolchain pin, `cargo xtask ci`. `xtask ref <design>` runs Yosys and Icarus and leaves `design.json` and `ref.vcd`. Install the RISC-V compiler packages.
*Done when* `xtask ref picorv32` reproduces the store at 215 ns and trap at 265 ns from the smoke test, from a clean checkout.

**M1. Values, IR, reader.** Value type with property tests on the encoding. JSON reader, flattening, bits to words, driver and loop analysis, rejected cell errors, `creda info`.
*Done when* `creda info` on PicoRV32 reports 513 cells in the same 25 types and counts as Yosys `stat`, and every corpus design loads or fails with the intended error.

**M2. Tier A kernels and cell conformance.** The 25 PicoRV32 cell types. `xtask conform` generates a Verilog bench per cell from `simlib.v`, runs random vectors through Icarus, and compares to the kernel.
*Done when* every tier A cell passes random conformance, including X and Z inputs. Done for all 61 cell types at 40,000 vectors each.

**M3. Event engine and replay.** Event engine with zero and unit delay, VCD writer and reader, `creda sim`, `creda compare`.
*Done when* every corpus design that uses only tier A cells matches Icarus, and PicoRV32 matches on the smoke test and the assembly set, in both power-up modes.

**M4. Levelized engine and hybrid.** Levelizing, clock domain handling, hybrid split, engine differential test. A fuzzer builds random netlists in our IR, writes them as `simlib` instances, and checks both engines and Icarus against each other.
*Done when* event, levelized and hybrid agree on the whole corpus and on a fuzz run of 1,000 netlists with no mismatch.

**M5. Rest of the corpus, and initial values.** Flop initial values from Yosys `init` attributes are honored, with a design that has them.  The cell set was completed at M2 and the tristate decision made at M3. What remains is the rest of the corpus designs: arithmetic, memories with clocked reads, async reset, latches, gated and divided clocks, two clock domains, and a wide datapath.
*Done when* the remaining corpus designs match Icarus, and the system plan lists the final supported cell set and pass script.

**M6. Snapshot and determinism.** Snapshot and restore on both engines, WASM build of the benchmark run under Node.
*Done when* snapshot, restore and continue equals an uninterrupted run at 100 random points, and the native and WASM runs of PicoRV32 produce identical VCDs.

**M7. Measure and tune.** `creda bench`, Verilator and Icarus baselines on the same firmware, profile driven tuning, partition size report.
*Done when* the numbers and the chosen target are written into the system plan, and the partitioned queue section is either kept with evidence or removed.

M1 and the oracle half of M0 can run in parallel. M2 conformance tooling and the M3 VCD code can too. Everything else is in order.

### Tuning order for M7

Only what the profile justifies, tried in this order because each is cheaper than the next:

1. Pre-resolve every operand to an arena offset, so the inner loop is a flat array of small op records.
2. Specialize ops by width class and constant operands at elaboration.
3. Skip the settle when no input or flop output changed.
4. Per-cell dirty tracking, kept only if it beats the full pass on PicoRV32, since a busy CPU may not benefit.
5. Fuse common pairs such as compare feeding mux.

## Risks

| Risk | Handling |
| --- | --- |
| A subtle `simlib.v` semantic is misread | cell conformance is automated and runs in CI, so the spec is executed, not interpreted |
| Derived clock races | resolved at M3: flop outputs wait for logic to settle, as in Verilog, so a flop behind a gated clock captures the same data as in Icarus; unit tested, and a corpus design follows at M5 |
| `setundef -zero` hides X a designer wrote on purpose, and state that is never written | accepted and documented; power-up X of real state is still modeled, which is the X that finds reset bugs |
| Multi-driver nets confuse `opt` | resolved at M3: `tribuf` is in the script, and the tristate bus design matches Icarus |
| Bit level JSON makes word recovery messy | explicit `$slice` and `$concat` insertion keeps kernels simple; cost is measured at M7 |
| Icarus is slow on long programs | long firmware is compared in windows, with full compares on the short tests |
| WASM is much slower than native | measured at M6: 1.4 times as long as native on PicoRV32, before any tuning |
| Yosys version drift between Debian (0.52) and YoWASP | the supported cell list is generated from the pass script and checked in; a version bump reruns conformance |
