# CReda

A digital EDA tool in Rust: schematic capture, hybrid 4-state simulation and
Verilog output, sized for RISC-V class designs. See `docs/system-plan.md`.

[How CReda works](https://claude.ai/artifact/JbYNhZLtGh28kuGvtsydKN) explains the
program as a whole: drawing, hierarchy, simulation, Verilog, the LibreLane and AWS
FPGA flows, and how the code is put together.

Each phase has its plan, and what was done, in `docs/`: the cell simulation core
(phase 1), the schematic editor and its simulation (phases 2 to 5, with the block
library), and state machines drawn as states and transitions, analysed, set out in
tables and Karnaugh maps, and simulated (phase 6, `docs/phase6-plan.md`). Taking a
design to a chip layout with LibreLane is planned in `docs/phase7-librelane-plan.md`.
Notes on making the simulator faster are in `docs/speed-notes.md`, and on trying it on
a very large design in `docs/xiangshan-notes.md`.

CReda is the design tool and the page. What runs a design elsewhere is a backend
it talks to, kept in its own repository: LibreLane runs and every process's
drawing files (`/api/runs`, `/api/tech`), and FPGA builds and runs on AWS
(`creda-fpga`). CReda keeps no backend code: the page's **Transform** view takes
a server's address and token and sends it the design. A page with no server set,
as the published demo, shows nothing of them.

## Layout

| Path | Contents |
| --- | --- |
| `crates/creda_core` | IR, 4-state values, elaboration |
| `crates/creda_hdl` | Yosys JSON reader, Verilog writers |
| `crates/creda_sim` | simulator |
| `crates/creda_wave` | signal history, VCD |
| `crates/creda_schem` | schematics: the model, its text files, lowering to the netlist |
| `crates/creda_cli` | the `creda` binary |
| `crates/creda_live` | a simulation driven by hand: stimulus, stepping, the log of a run |
| `crates/creda_web` | WebAssembly bindings |
| `web` | the Vue application |
| `xtask` | automation |
| `scripts/elab.ys` | the pinned Yosys elaboration passes |
| `tests/designs` | test designs with Icarus testbenches |
| `tests/projects` | schematic projects, as the editor will save them |

## Commands

```
cargo xtask ci              everything below, plus format, lint and unit tests
cargo xtask conform [cell]  check cell kernels against the Yosys models under Icarus
cargo xtask fuzz [count]    run random netlists on both engines and under Icarus
cargo xtask wasm            build for WebAssembly and check it against the native build
cargo xtask bench [loops]   time every simulator on the PicoRV32 benchmark program
cargo xtask web             build the web application and test it in a headless browser
cargo xtask perf            time the editor on a schematic of 2,000 instances, and a session flat out
cargo xtask check <design>  build the references, then check creda against them
cargo xtask ref <design>    build the references into target/ref/<design>
cargo xtask project [name]  check a schematic project, or all of them
cargo xtask import          check `creda import` on the project that has a Verilog block
```

Leaving out `<design>` runs `check` or `ref` on every design.

## The web application

```
cargo xtask web      build everything and run the browser test
cd web && npm run dev    serve it for development, after one `cargo xtask web`
```

The development server prints its address. From outside the container, start
it with `npm run dev -- --host` and use the container's address.

The page opens on a sample counter. Simulate, at the top right, runs the top
module: values on the wires, inputs to press or type, a clock to step or run,
and under the sheet a waveform of whatever has a probe (select a wire or a
port and press P). Save VCD keeps the run so far as a file for GTKWave or
Surfer; Save bench keeps what was done to the inputs, as a `bench.ron` that
`creda play` runs again from the command line, to the same VCD.

A design is built of modules that hold instances of other modules. Double
click an instance, or select it and press Enter, to go into it; `U` goes up,
and the path above the sheet and the tree at the left go anywhere. While
simulating, the wires inside show that instance's values. Undo is the
project's: it takes back the last step in whichever module it was made.
`?project=levels` after the address opens a design of three levels to try
this on. To make a block of part of a module, select the blocks (Shift
adds to what is selected) and give "make a block named" a name: a new
module holds them and an instance of it takes their place. A bus is tapped
from its properties: "tap bits" takes a range such as `7:4`. Wires of
several nets selected together can be joined into a bus, the one highest
on the sheet its upper bits.

The palette is in groups, with a box to find a block by name. A gate has as
many inputs as its `INPUTS` says, from 2 to 8, and `nand3` or `xor16` typed
in the box finds it with that many inputs or that wide. A `mux` has 2 to 16
inputs, a `decoder` 2 to 16 outputs, and a `join` 2 to 8 inputs (`mux4`,
`decoder8`, `join3`). A pin is taken off what it is on by clearing its field
in the block's properties.

Storage: a `reg` on either edge, its reset on the clock or at once; `latch`
and `sr_latch`; a `ram` written on the clock and read at two addresses at
once or on the clock; a `rom`. A memory's first words are kept in the
project as a file of hex words, `memory/<module>.<instance>.hex`.
`?project=regfile` opens a ram whose first words are in one.

The palette's Library group has modules drawn from the blocks: counters, a
clock divider, a shift register, an edge detector, a debouncer, flip-flops,
a full adder, a seven-segment decoder, a register file. Placing one copies it
into the project, with any module it holds, as the project's own. They are
kept in `library/`, checked against Verilog written apart from them.
`creda lay-out <project>` draws every module of a project that has no
drawing.

A port can be shown as a switch, a button or a clock (an input of one bit),
or as a lamp or a digit (an output), in its properties. While simulating, a
switch is pressed on the sheet, a button is held down, a clock runs from the
start, and lamps and digits show their values. In files and in Verilog it is
a port like any other.

The `alu` block is RISC-V's: `OP` is the code an instruction gives (ADD 0,
SUB 8, SRA 13 and so on), with ZERO, NEG, CARRY and OVERFLOW. The codes RV32I
leaves free have ROL 9, XNOR 12, ORN 14 and ANDN 15, where the bit
manipulation extension Zbb puts them, and MIN 10 and MAX 11, signed. A probe
on its `OP` shows the operation by name in the waveform.

A component written in Verilog is brought into a project from the command
line, with `creda import`, and is then in the palette like any block. Only
synthesizable Verilog comes through. `?project=vblock` opens a design that
places one, a small memory, twice.

`?grid=50x40` after the address opens a schematic of 2,000 gates made by
rule, and `?registers=50x40` one with registers in which every net changes
every cycle (to be run powered up as 0), for seeing how a large one does. `?nested=4x5` is the
same 2,000 blocks in three levels.

A project is kept in a folder, as
`creda.toml` and `modules/*.ron`, which Open and Save read and write in
browsers that can open folders (Chromium ones, and only on `localhost` or
over HTTPS), or in a zip file, which works in any browser. `creda check
<folder>` checks a saved project from the command line.

The `creda` binary, on a netlist and reference that `cargo xtask ref` built:

```
creda info target/ref/picorv32/design.json
creda compare target/ref/picorv32/design.json --ref target/ref/picorv32/ref_rv32i.vcd
creda sim target/ref/picorv32/design.json --ref target/ref/picorv32/ref.vcd --vcd out.vcd
creda sim ... --delay unit --vcd out.vcd     every cell takes one time unit
creda compare ... --powerup zero             against a reference that powers up to zero
creda compare ... --engine fast              the fast engine; `level` and `event` are the references
creda bench target/ref/picorv32/design.json --hex target/ref/picorv32/bench.hex --loops 20000

creda check tests/projects/counter           a schematic project: is it well formed, is it a circuit
creda fmt tests/projects/counter             rewrite its files in the one form creda writes
creda compare tests/projects/counter --ref target/ref/counter/ref.vcd
creda play tests/projects/counter tests/projects/counter/bench.ron --vcd out.vcd
                                             play what was done to the inputs, by hand or in the page
creda same tests/projects/counter out.vcd --ref target/ref/counter/ref.vcd
                                             is that VCD what the reference has, on every port
creda import myproject uart.v --top uart --param WIDTH=8
                                             bring Verilog in as a block: Yosys makes a netlist of it,
                                             kept in verilog/ with the Verilog; place it from the palette
creda compare ... --rewinds 100              snapshot, run ahead and return, 100 times; must change nothing
creda power-up target/ref/initvals/design.json   Verilog that sets a reference's power-up state
```

## Requirements

Rust (pinned in `rust-toolchain.toml`), Yosys 0.52, Icarus Verilog 12, for
test firmware `gcc-riscv64-unknown-elf`, for the WebAssembly check
`wasm-pack` and Node, for the benchmark Verilator, and for the web application's
test `chromium-headless-shell`. The `rustvue` container has all of
them.
