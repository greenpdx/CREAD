# CReda System Plan

Nov 26, 2026 · @sv

## Goals and scope

Build a general purpose digital EDA tool in Rust that takes a RISC-V size design from schematic to Verilog and simulates it fast enough to run real programs. It replaces ChipInventor.

- **Flow.** Schematic capture, netlist, structural Verilog, hybrid simulation, waveforms.
- **Scale.** A RISC-V core built from RTL blocks, so a few hundred to a few thousand block instances with deep hierarchy, running millions of cycles.
- **Hierarchy.** Create blocks, place them in larger schematics, push in and pop out.
- **Window layout.** Schematic canvas on top, waveform viewer below, optional Verilog pane on the side.
- **Verilog direction.** Output only. A Verilog block can be placed on the schematic as a symbol, and it passes through unchanged into the generated RTL so RTL generation works later.
- **Primitives.** Word level RTL blocks, including an ALU and an FSM, not individual gates.
- **Stack.** Rust compiled to WASM for the engine and canvases, Vue 3 for the application shell.

## Core design decision

The design database is the source of truth, and the schematic and Verilog are views of it. Simulation and RTL output both read the same IR, so what you simulate always matches what you drew.

- **Module.** Ports (name, direction, width), parameters, instances, nets.
- **Instance.** A reference to a module or cell, parameter overrides, port to net connections.
- **Net.** A name and a width.
- **Schematic.** A separate geometry layer per module (symbol positions, wire segments, junctions, labels) that points into the IR.
- **Storage.** A module is stored once and every instance references it.

### Align with the Yosys cell set

Yosys elaborates Verilog into a small set of word level cells such as `$add`, `$sub`, `$mux`, `$pmux`, `$eq`, `$shl`, `$dff`, `$adff`, `$mem_v2`, `$and` and `$not`. The RTL block library uses the same cell set.

- A Verilog block runs through YoWASP Yosys with one pinned pass script and comes back as those cells.
- The simulator only needs fast models for a fixed, listed set of cell types, whether the logic came from a schematic or from Verilog.
- Generated RTL maps directly back to those cells, so later synthesis is clean.

The result is that we never write a Verilog simulator.

### Pinning the cell set

The supported cell list is whatever the pinned pass script can emit, so the script and the list are fixed together and checked in.

- **Pass script.** `hierarchy -top <top>; proc; opt; memory_collect; opt; tribuf; setundef -zero`. Any change to it is a change to the simulator's contract.
- **Why `setundef -zero`.** Yosys treats `'bx` in the source as a don't-care and keeps it as an X constant in the netlist. Under strict 4-state cell semantics those constants poison real state: PicoRV32 never leaves X after reset without this pass, and matches RTL cycle for cycle with it (checked in the dev container against Icarus). Flop and memory power-up X is unaffected. The same pass also zeroes register bits that are never written, which Yosys removes as undriven; the RTL would show X there.
- **Tristate.** The `tribuf` pass turns `oe ? d : 'bz` into a `$tribuf` cell. It has to run before `setundef -zero`, which would otherwise zero the Z constant and leave a bus that never floats. Several drivers on one net are kept, and CReda resolves them with wire rules.
- **Flop variants.** `opt` merges enables and resets into the flop, so the sim models the whole family, not only `$dff` and `$adff`. The full set came to 61 cell types, listed below.
- **Memories.** Without `memory_collect` Yosys leaves `$memrd_v2`, `$memwr_v2` and `$meminit_v2`. With it there is one `$mem_v2` per memory, which is the form the sim models.
- **Unknown cells.** A cell outside the list is an elaboration error naming the cell and the block, never a silent skip.
- **Yosys version.** The native reference (Yosys 0.52 in the dev container) and the YoWASP build should be the same release, since cell names and parameters change between versions.

### The supported cell set

These 61 cell types are supported, each checked against its Yosys model. Any other cell type is an error.

| Kind | Cells |
| --- | --- |
| Logic, 45 | `$not $pos $neg $buf $and $or $xor $xnor $reduce_and $reduce_or $reduce_xor $reduce_xnor $reduce_bool $logic_not $logic_and $logic_or $shl $shr $sshl $sshr $shift $shiftx $lt $le $eq $ne $eqx $nex $ge $gt $add $sub $mul $div $mod $divfloor $modfloor $pow $slice $concat $mux $pmux $bmux $demux $tribuf` |
| Flops, 11 | `$dff $dffe $adff $adffe $aldff $aldffe $sdff $sdffe $sdffce $dffsr $dffsre` |
| Latches, 4 | `$sr $dlatch $adlatch $dlatchsr` |
| Memory, 1 | `$mem_v2`, any number of read and write ports |

A flop or latch starts with the value its declaration gives it, such as `reg q = 1;`, and a memory with its `INIT` contents.

### Synthesizable Verilog only

"No Verilog simulator" holds only for synthesizable code. A Verilog block may not rely on delays, `initial` stimulus, `$display` or other testbench constructs, because Yosys drops or rejects them. The tool reports these when the block is added. Stimulus and checks belong in testbench tables and Rhai scripts instead.

## RTL block library

Every block is parameterized by `WIDTH` and lowers to Yosys style cells, so it simulates and exports the same way as everything else.

| Group | Blocks |
| --- | --- |
| Gates | AND, OR, NAND, NOR, XOR, XNOR, NOT, buffer, tristate buffer, SR and D latch, 1-bit DFF, each with a delay |
| Logic | AND, OR, XOR, NOT, reduce, all N-bit |
| Arithmetic | add, sub, compare, shift, multiply |
| ALU | op select ALU with flags (details below) |
| Selection | mux, pmux (one-hot), decoder, encoder |
| State | DFF with enable, async or sync reset, counter |
| FSM | state machine drawn as a state diagram, Moore and Mealy outputs (details below) |
| Memory | register file, RAM, ROM with hex or ELF init |
| Wiring | constant, bit slice, concat, bus join, sign or zero extend |
| I/O | input switch, clock source, LED and hex display, probe |

### ALU block

- Inputs are A, B and an op select. Outputs are the result plus zero, negative, carry and overflow flags.
- The default op set matches RV32I (ADD, SUB, AND, OR, XOR, SLL, SRL, SRA, SLT, SLTU), and you can enable or disable ops per instance.
- It lowers to arithmetic and logic cells feeding a `$pmux`, and it also has a fast native model for simulation.
- The native model and the lowered cells are two implementations of one block, so a CLI regression test checks them against each other for every op and width. The same rule applies to any block with a native model, including the FSM.
- The waveform shows the op select as a name (ADD, SUB) rather than a number.

### FSM block

- Pushing into an FSM block opens a state diagram editor instead of a schematic. States are bubbles and transitions are arcs labeled with conditions.
- Both Moore outputs (per state) and Mealy outputs (per transition) are supported.
- State encoding can be binary, one-hot or Gray, chosen per instance.
- It generates a clean Verilog `always` block with a `case` statement, which matters for later synthesis.
- Checks flag unreachable states, states with no exit, missing default transitions and overlapping conditions.
- During simulation the current state bubble is highlighted and the last transition taken is shown. The waveform shows state names, not encoded bits.

## Schematic editor

Each requirement here fixes a specific ChipInventor problem.

| ChipInventor problem | Fix |
| --- | --- |
| Components huge compared to the workspace | Compact symbols sized by pin count on a fixed grid, buses drawn as one line |
| Zoomed out, wire connections miss | Snap radius in screen pixels, magnetic pins that highlight before release, dangling ends shown red |
| No way to adjust a wire or bus path | Orthogonal polylines with draggable segments, add and remove bends, rubber banding |
| Wires overlay other wires | Simple auto routing that never overlaps nets, with a manual fallback |
| Simulation needs the clock running | Combinational logic is live, and the clock is just a stimulus you control |

### Wire editing

- Drag any segment sideways and its neighbors stretch to stay attached.
- Double-click to add a bend, and drag a bend onto its neighbor to remove it.
- Moving a component rubber-bands its wires and keeps them orthogonal.
- ERC lists every unconnected pin, multiple drivers and width mismatches.

### Auto routing, kept simple

- A\* on the grid. The cost penalizes bends, passing through a component body, and most of all running collinear on top of another net. Crossings are allowed at a small cost.
- Collinear overlap between different nets is never allowed, because that is what creates false looking connections.
- If A\* finds nothing within a small search budget, fall back to a plain L route marked "needs attention" for manual fixing.
- A wire you edit by hand becomes a preference, not a lock. Moving it carries a higher cost, so the router keeps your path unless there is no reasonable alternative.

### Hierarchy

- **Make block from selection.** Lasso some logic and the tool creates a module. Nets crossing the boundary become ports and the selection is replaced by an instance.
- **Auto symbols.** Inputs on the left, outputs on the right, editable later.
- **Parameters.** One `WIDTH` parameterized block instead of copies.
- **Buses.** Named buses, taps like `data[7:4]`, width checks on every connection.
- **Push and pop.** Double-click to go inside, with breadcrumbs showing where you are, and live values shown inside too.

### Combining wires into buses

- **Bus join symbol.** N wires or narrower buses in, one bus out, with bit order shown on the symbol (MSB at top). In the IR it is a concat.
- **Join selection.** Select several wires, pick "join into bus", and the joiner is placed and the bus named automatically.
- **Join by label.** Wires labeled `d0` to `d7` join the bus `d[7:0]` by name, with no joiner drawn, like KiCad labels.
- **Bundles.** A named group of different signals (`valid`, `ready`, `data[31:0]`) drawn as one thick line, like a SystemVerilog interface. A tap pulls a member out by name, such as `bus.data`, and Verilog export flattens it into separate ports.
- **Width checks** on every join, tap and bundle member.

## Hybrid simulator

The simulator models about 40 Yosys style cells with 4-state logic. Synchronous logic runs on a fast clocked path, and everything else goes through an event queue.

- **4-state values.** 0, 1, X, Z with resolution for tristate and wired buses, stored as two 64-bit bitplanes so a 32-bit bus is one operation. Values wider than 64 bits (wide concats, memory words) use multiple words on a slower path.
- **Clocked fast path.** At elaboration, combinational cells between flops are levelized into topological order. Each clock edge evaluates them in one pass with no event queue, the way Verilator works.
- **Event path.** A timestamped queue with delta cycles handles async resets, latches, tristate, multiple clock domains and gate delays.
- **Partitioning.** Elaboration decides per region which path to use. Combinational loops are flagged or forced onto the event path.
- **Worker.** The sim runs in a Web Worker so the UI never blocks.
- **Speed target.** A cycles per second target for a reference RV32I core is set in phase 1 and measured from the CLI on every change, so performance is tracked from the start and not discovered in phase 8.

### Running without a clock

- Combinational logic evaluates the moment an input changes. Flip a switch and the output updates.
- The clock is a stimulus source you can run, pause or step one edge at a time.
- Step controls work at every level, one delta cycle, one event, one clock edge, N cycles, or run until a condition.
- Registers power up as X or as 0, chosen per simulation.

### Delay models

- **Zero delay.** Functional, delta cycles only, the fastest mode and the default for RTL.
- **Unit delay.** Every gate takes one time unit, which shows glitches and logic depth.
- **Cell delays.** Rise and fall delay per cell type from a table, and later from Liberty files after synthesis.
- **Inertial or transport.** Inertial (the default) swallows pulses shorter than the gate delay, while transport passes every pulse.

### Partitioned queues with clock barriers

Flops split the flattened design into combinational partitions, and each partition gets its own small event queue. Between clock edges a partition runs only its own queue, and the clock edge is a barrier where all flops sample at once.

This is an experiment for phase 8, not a foundation. In a CPU the logic between flops is heavily shared (control signals reach most of the datapath), so partitions tend to collapse into one or two large ones and the gain may be small. The levelized clocked path carries performance. Phase 1 reports the partition size distribution of the reference core, and that measurement decides whether this section gets built.

- **Small queues.** Each heap stays small and cache friendly instead of one global queue holding everything.
- **Idle partitions cost nothing.** A partition whose inputs did not change is skipped for the whole cycle.
- **Parallel.** Partitions do not interact until the edge, so they can run on several workers. This is conservative parallel discrete event simulation with one clock period of lookahead. In the browser it requires WASM threads (see open questions).
- **Zero delay partitions** skip the queue entirely and use levelized evaluation.
- **Timing checks for free.** A partition must settle before the next edge. An event reaching a flop D input inside the setup window, or after the edge, is a timing violation, flagged on the waveform with its path highlighted.
- **Exceptions.** Async resets, latches and paths with no flop in them cross partitions as timestamped messages. Crossings between clock domains are flagged as CDC points.

## Waveform viewer

Only probed signals are displayed, but recording is broader so a probe added later still shows full history. Displaying everything buries the signals you care about, and recording only probes means rerunning the sim every time you add one.

### Display versus recording

|  | What it covers |
| --- | --- |
| Displayed | Probes only, in the order you add them, grouped and collapsible |
| Recorded | Every net in the current module, every probe, all ports of blocks you push into |
| Recovered on demand | Anything else, by rerunning from the nearest checkpoint |

### Probes

- Click a wire to add a probe. A probe on a bus shows the bus, which can be expanded to bits.
- A probe is a placed object on the schematic, so it is saved with the design and travels with the block.
- Probe sets can be saved and named, for example "fetch stage" or "ALU debug".
- Pushing into a block can optionally probe its ports automatically.

### Checkpoints and storage

- Every N cycles the sim saves a full state checkpoint. Because the sim is deterministic, a rerun from a checkpoint reproduces any unrecorded signal exactly.
- History is stored in compressed, FST-like blocks.
- Export to VCD and FST for GTKWave or Surfer.

### Viewer

- Min/max decimation per pixel column, so millions of cycles draw quickly.
- Buses as hex, binary, decimal or signed, plus enum names for ALU ops and FSM states.
- Cursors, markers and delta time between them.
- **Cross-probing.** Clicking a waveform signal highlights the wire, and dragging the time cursor colors the schematic by value at that instant (green 1, dark 0, red X, blue Z).

## Verilog

Verilog only flows out of the schematic. The one exception is a Verilog block, which is placed as a symbol and passed through unchanged.

- **Structural RTL export.** One Verilog module per schematic module, from a simple walk over the IR. ALU and FSM blocks export as readable behavioral code, not cell soup.
- **Verilog blocks.** Ports come from the module header and become the symbol. For simulation the block runs through YoWASP Yosys into cells. For export the original source is copied as is. Only synthesizable Verilog is accepted.
- **YoWASP hosting.** The YoWASP Yosys package is bundled and served from the same origin, because COEP blocks cross-origin resources that lack the right headers, which rules out loading it from a CDN.
- **Verilog pane.** Read-only, showing generated code. Selecting a block or wire on the schematic highlights the matching lines.
- **Flow out.** The exported RTL feeds Yosys, OpenROAD and OpenLane for the ChampionCHIP challenge, and FPGA flows.

## Design file format

A CReda project is a folder of plain RON text files, one per module, so git diffs and merges work like source code.

```
myproj/
  creda.toml           project, top module, libraries, sim defaults
  modules/alu32.ron    one file per schematic module
  fsm/ctrl.ron         FSM blocks
  verilog/uart.v       Verilog blocks stay plain .v
  probes/fetch.ron     named probe sets
  .creda/              caches, checkpoints, waveforms (gitignored)
```

- **Three parts per module.** Interface (ports, parameters), netlist (instances, nets) and geometry (placement, wire paths). A logic change and a wire tidy show up as separate diff hunks.
- **Stable short IDs** for instances, nets and wires, never renumbered on save, so renaming or moving one thing changes one line. Sequential IDs like `u1` collide when two git branches each add an instance, so the ID scheme is an open question.
- **Port directions** are `In`, `Out` and `InOut`. `InOut` is needed for tristate buses and wired nets.
- **Parameter expressions.** A width such as `"WIDTH"` is an expression over the module's parameters. The grammar is small and fixed: integer literals, parameter names, `+ - * /`, parentheses and `clog2()`. It exports unchanged to Verilog parameter expressions.
- **Deterministic order** and integer grid coordinates, so saving twice gives identical files.
- **Why RON.** It maps directly onto Rust types through serde, allows comments, reads cleanly with enums like `In` and `Out`, and serde can export JSON for other tools.

```ron
Module(
  name: "alu32",
  params: { "WIDTH": 32 },
  ports: [
    Port(id: "p1", name: "a",  dir: In,  width: "WIDTH"),
    Port(id: "p2", name: "b",  dir: In,  width: "WIDTH"),
    Port(id: "p3", name: "op", dir: In,  width: 4),
    Port(id: "p4", name: "y",  dir: Out, width: "WIDTH"),
  ],
  instances: [
    Inst(id: "u1", cell: "$add", params: { "WIDTH": "WIDTH" },
         conn: { "A": "a", "B": "b", "Y": "sum" }),
  ],
  nets: [ Net(id: "n7", name: "sum", width: "WIDTH") ],
  geometry: Geometry(
    symbol: Auto,
    place: { "u1": (x: 12, y: 8, rot: 0) },
    wires: [ Wire(net: "n7", path: [(16, 9), (24, 9), (24, 14)], hand: true) ],
  ),
)
```

The `hand: true` flag is what gives a hand edited wire its higher routing cost.

## Architecture

The sim and Yosys run in a Web Worker, the canvases run as WASM on the main thread, and Vue only holds coarse state like sim time, run state, selection and cursor.

&#91;embedded content: architecture · main thread, worker, shared IR\]

The Vue shell sends run and step commands to the worker, Yosys turns Verilog blocks into cells for the sim, and the waveform canvas reads signal history straight from shared memory.

| Crate | Job |
| --- | --- |
| `creda_core` | IR, hierarchy, nets, buses, parameters, ERC |
| `creda_schem` | geometry, symbols, wires, R-tree, undo as commands |
| `creda_hdl` | structural Verilog export, Verilog block ports |
| `creda_sim` | hybrid simulator on Yosys style cells |
| `creda_wave` | signal history, checkpoints, VCD and FST |
| `creda_cli` | batch sim, export, regression tests, run natively |
| `creda_web` | WASM bindings (exists: simulate and compare), later canvas rendering and the worker protocol |

Two pieces of this architecture are not settled and are listed under open questions: how signal history crosses from the worker to the waveform canvas, and which rendering backend the canvases use.

### Development environment

Work happens in the `rustvue` incus container (Debian 13), built by `~/bin/homeshare` with the `base`, `node`, `rust`, `wasm` and `eda` components.

| Tool | Version | Used for |
| --- | --- | --- |
| Rust stable, `wasm32-unknown-unknown`, wasm-pack | 1.100, 0.13.1 | engine and canvases |
| Node | 24 | Vue 3 shell and build |
| Yosys | 0.52 | 4-state reference sim, JSON netlists for tests |
| Icarus Verilog | 12.0 | second 4-state reference |
| Verilator | 5.032 | speed comparison only, it is 2-state |

A nightly toolchain with `rust-src` is added only if WASM threads are chosen. The dev server must send COOP and COEP headers, the same as the production host.

## Phased plan

Each phase leaves a usable tool, and auto routing comes after hierarchy because good manual editing matters more and the router is easier to tune on real schematics.

1. **Cell sim core.** Yosys style cell models, 4-state logic, levelized clocked path, event queue. A Yosys JSON netlist reader, so test designs come from Verilog through native Yosys before any editor exists. Tested from the CLI against Icarus Verilog running the same cell netlist with Yosys `simlib.v`, with Verilator used only as a speed baseline because it is 2-state. The detailed plan is in `docs/phase1-plan.md`. Sets the speed target and reports partition sizes on a reference RV32I core.
2. **Editor basics.** Compact symbols, pixel based snapping, magnetic pins, orthogonal wires, segment dragging, rubber banding, undo, text file format with one file per module.
3. **Live sim and waveform.** Clockless combinational updates, step controls, probes, cross-probing.
4. **Hierarchy.** Blocks, make block from selection, push and pop, parameters, buses with taps.
5. **RTL library.** Full block set including the ALU and the FSM state diagram editor, with equivalence tests between native models and lowered cells.
6. **Auto routing.** A\* with the cost rules, L route fallback, wire locking.
7. **Verilog.** Structural RTL export, Verilog blocks through YoWASP (reusing the phase 1 JSON reader), Verilog pane.
8. **RISC-V scale.** ELF memory init, checkpoints, compressed history, performance work, the partitioned queue experiment, crsimriscv co-simulation.

## Feature ideas

These are grouped by what they help with. None are required for the first phases.

### Debugging

- **Time travel.** Scrubbing the cursor replays schematic state, including backward.
- **Value badges.** When paused, every bus shows its hex value next to the wire.
- **Net highlighting.** Click a net and it lights up through every level of hierarchy.
- **Pipeline view.** Tag registers as pipeline stages, and a strip above the waveform shows which instruction is in each stage per cycle.
- **Disassembly in the waveform.** An instruction bus displays as RISC-V assembly, not hex.
- **Value search.** Jump to the next time a condition holds, such as `pc == 0x80000010`.
- **Register file and memory viewers.** x0 to x31 with ABI names, and a hex dump of RAM, both at the cursor time.
- **UART console.** A UART block whose output appears in a console pane, so `printf` from a RISC-V program just works.
- **Fault injection.** Force a net stuck at 0 or 1, or flip a bit at time T, and watch what breaks.

### Verification

- **crsimriscv as reference.** Run the same ELF on both and compare retired instruction traces. On the first mismatch the waveform jumps to that cycle.
- **Block testbench table.** A vector table per block, so each block is verified before it goes into the core.
- **Assertions on wires.** "Never X after reset", "these signals are one-hot".
- **Coverage.** Toggle coverage per net, FSM state and transition coverage, ALU op coverage, shown as a heat map on the schematic.
- **Scripted testbenches.** Embedded Rhai scripting for stimulus and checks, without writing Verilog testbenches.

### Design quality

- **Critical path estimate.** Unit delays per cell highlight the longest combinational path, giving a rough clock limit before synthesis.
- **Activity heat map.** Toggle counts per net as a first rough power indicator.
- **Visual diff.** Compare two versions of a schematic, made easy by the text file format.

### Teaching and community

- **Event queue visualizer.** Show events and delta cycles firing, tying into the crsimriscv teaching work.
- **Guided labs** for the Costa Rica RISC-V group, with a Spanish UI from the start.
- **Read-only share links** so students can open a design in the browser.
- **Library packs.** Gates, 74xx series, RTL blocks, RISC-V building blocks.

### Integration

- **AI assistant.** Describe a block and get Verilog, a symbol and a testbench, ready to simulate.
- **Collaborative editing** later, with CRDT based design files.
- **FPGA in the loop.** Run the exported design on an FPGA and compare against the simulation.

## Extensions

The core stays small, and everything domain specific (RISC-V decode, bus protocols, peripherals) plugs in as an extension. One extension works in the browser and on a desktop build alike.

### Three tiers

1. **Declarative.** A RON or TOML table with no code, such as an opcode table, a CSR name map or an enum for FSM states. This covers most decoders.
2. **Script.** Rhai scripts for stimulus, checks and simple formatters, editable inside the tool.
3. **Compiled.** Rust built as a WASM component with a WIT interface, sandboxed, for anything fast or complex like cell models and protocol decoders. Browsers do not run components natively, so the browser build transpiles them with `jco`, while a desktop build can load them directly with wasmtime.

### Extension points

| Extension point | Examples |
| --- | --- |
| Value decoders for the waveform | RISC-V opcode decode to assembly, ABI register names, CSR names, IEEE float, fixed point Q formats, ASCII |
| Protocol decoders | UART, SPI, I2C, Wishbone, APB, AXI4-Lite, shown as transactions over the bits, like sigrok |
| Cell models | caches, memory controllers, timers, interrupt controller, fast native peripheral models |
| Block generators | FIFO, CRC, LFSR, barrel shifter, Wallace multiplier, ROM from a table, generated with parameters |
| Stimulus sources | ELF loader, UART input from a console, VCD replay, GPIO buttons and switches |
| Panels and viewers | register file, pipeline strip, memory hex view, LEDs and 7-segment, VGA framebuffer display |
| Analysis passes | lint rules, coverage, critical path estimate, toggle activity |
| Exporters | Verilog, Yosys JSON, schematic as SVG or PDF, Tiny Tapeout and OpenLane project layouts |
| Importers | Logisim and Digital circuits, ChipInventor designs if its format allows (Yosys JSON is built in, from phase 1) |
| Co-simulation bridges | crsimriscv, Spike, Verilator built models, FPGA in the loop |

### RISC-V extension pack

The first extension pack doubles as the test of the extension API. It holds the opcode decoder for RV32IMFVB, ABI and CSR names, the ELF loader, the UART console, the register file and pipeline viewers, and the crsimriscv trace compare.

## Decisions and open questions

| Topic | Decision |
| --- | --- |
| Project name | CReda |
| License | private |
| Crate naming | `creda_*` with underscores |
| Design format | RON text, one file per module |
| Desktop build | later, likely Tauri with the same Vue shell |
| COOP and COEP | expected on the host, needed for SharedArrayBuffer |
| Gate level primitives | required, alongside RTL blocks |
| FSM outputs | both Moore and Mealy |
| Hand edited wires | a preference with higher routing cost, not a lock |
| Yosys JSON reader | built in, phase 1 |
| 4-state reference | Icarus Verilog running the post-Yosys cell netlist with `simlib.v`; Yosys `sim` as a second opinion; Verilator for speed only |
| Verilog blocks | synthesizable subset only |
| Cell set | defined by one pinned Yosys pass script ending in `setundef -zero`, unknown cells are errors |
| Cell semantics | Yosys `simlib.v` is the executable spec for every cell, checked by `cargo xtask conform`; the few deliberate departures are listed in `docs/phase1-plan.md` |
| Simultaneous input changes | a cell sees all of them at once, so results do not depend on evaluation order |
| Order within an instant | logic settles first, then every flop and memory with a changed input is evaluated on the settled values and their outputs change together, then logic again; so a flop always captures data from before its clock edge |
| Determinism | the native and WebAssembly builds write byte identical waveforms, and a restored snapshot resumes exactly; both are checked on every design |
| Engines | event (rounds, the reference, has unit delay) and level (dependency order, loops repeated); they differ only in how logic is settled and are fuzzed against each other |
| RISC-V width | RV32, matching crsimriscv; XLEN stays a parameter in the extension pack and nothing in the tool assumes 32 |
| Reference RV32I core | PicoRV32 (513 cells, 25 cell types after the pass script) |
| Port directions | `In`, `Out`, `InOut` |
| YoWASP Yosys | bundled, served same origin |
| Partitioned queues | phase 8 experiment, gated on measured partition sizes |
| Dev environment | `rustvue` container, Debian 13 |

### Open questions

| Question | Options | Needed by | Suggestion |
| --- | --- | --- | --- |
| How does signal history reach the waveform canvas? | (a) WASM threads with one shared memory, which needs nightly Rust, `build-std` and atomics; (b) stable Rust, worker copies compressed history blocks into a SharedArrayBuffer or posts them | phase 3 | (b) first. It stays on stable, and the viewer only needs decimated data per pixel column. Revisit if the partition experiment justifies threads. |
| ID scheme for instances, nets and wires | sequential (`u1`), or short random (`u_k3f9`) | phase 2 | Short random, so branches merge without collisions. |
| Canvas rendering backend | Canvas2D through web-sys, WebGL, or wgpu | phase 2 | Canvas2D for the schematic, with the waveform behind a small trait so it can move to WebGL if drawing is the bottleneck. |
| Speed target | cycles per second on the reference RV32I core | phase 1 | Measure the first levelized build, then set the target from what a `printf` test program needs. |

