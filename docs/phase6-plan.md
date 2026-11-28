# Phase 6: the state machine editor

A module of a project may be a state machine instead of a schematic: states drawn as
circles, transitions as arrows between them, each arrow with the condition that takes
it. It is placed in a schematic like any module, simulated with the rest, written as
Verilog, and checked against Icarus as everything else is.

Status: F1 to F7 done, Nov 28, 2026.

## What a state machine is here

- **Ports** are the module's own, as for any module: inputs, outputs, and a clock and a
  reset among the inputs.
- **States**, each with a name and a place on the sheet. One is the reset state.
- **Transitions**, each from a state to a state (the same one for a loop), with a
  condition, in an order. In a state, the first transition whose condition is 1 is
  taken; with none, the machine stays where it is.
- **Outputs.** Each output port has a default. A state may set outputs (Moore). A
  transition may set outputs while its condition holds (Mealy). What a state sets
  wins over the default; what a taken transition sets wins over the state.
- **Conditions and values** are expressions of the inputs: `go & !stop`,
  `count == 3`, `din`, `mode[1]`, `a != b`, `x < 4`, numbers in decimal, `0x`, `0b`.
  A condition is one bit. A value fits its port. A mistake is said with where it is.
- **Reset:** synchronous or asynchronous, active high or low, chosen with the clock
  port in the module's properties.
- **Encoding:** binary (the default), Gray or one-hot. Which is kept in the file; the
  machine behaves the same either way.
- **Unused codes:** with binary or Gray, codes no state has (5 states in 3 bits leave
  3). By default the machine stays in such a code; a machine marked safe goes to its
  start state from any of them.

In the file, `Module.fsm` holds the states, transitions, defaults, reset and encoding.
A project with one is format 6.

## Milestones

| | What | Checked by |
| --- | --- | --- |
| F1 | The model and its file: states, transitions, outputs, reset and encoding; read, written, kept through `creda fmt`; refused with reasons (two states of a name, a transition to nowhere, no reset state, a reset port that is not a 1-bit input) | Native tests of each refusal, and files read and written back byte for byte |
| F2 | Conditions and values: parsed, checked against the ports' widths, errors at the character | Native tests; and each operator lowered alone and compared with Icarus |
| F3 | Lowering to cells: the state register with its reset, the next state by priority, Moore and Mealy outputs, binary and one-hot | Icarus: the 1011 detector of `tests/designs/fsm` built as a state machine matches it; and a few hundred state machines made at random, each against Verilog the test writes from the same description by its own path (a `case` statement), stepped one input change at a time |
| F4 | The editor in the browser: a new module as a state machine; states dragged from the palette; a transition drawn from state to state; loops; curved arrows with their conditions; select, move, delete, copy, undo; properties of a state and of a transition, and the order of a state's transitions. Problems found as it is drawn: a condition that names no input, an output set to what does not fit; a state that cannot be reached from the start; a trap, a state the machine cannot leave or cannot come back to the start from; a dead transition, one that earlier ones out of its state always take the place of; the inputs for which no transition is taken and the machine stays (shown, not an error); states that are the same, with the same outputs going to the same states on the same inputs, which one step merges | Native tests of each gesture and each problem, each problem shown true by simulating it; a browser test that draws the 1011 detector by hand, saves it, opens it again unchanged |
| F5 | Simulation: the state the machine is in shown on its diagram, and as a name in the waveform; gone into from a schematic, the diagram of that instance. Coverage: the states and transitions a run has been through, and those it has not, marked on the diagram and listed | Browser test: the detector stepped through 1011, its states lit in turn, the waveform naming them, and what was not visited marked |
| F6 | Analysis, in a panel of its own: the state table (each state and input to the next state and the outputs); the same with the states' codes; a Karnaugh map for each bit of the next state and each output, up to six variables, with its sum of products at least cost under it, and the equations alone beyond six; the encodings side by side, binary, Gray and one-hot, with the flip-flops and gates each makes; the codes no state has and where each leads, with "safe" to send them to the start | Each map's equation compared with the cells on every input; the tables with simulation, state by state and input by input; the counts with the lowered circuit; a safe machine forced into an unused code returns to its start |
| F7 | End to end: library state machines (a traffic light, a sequence detector, a UART receiver); one placed in a schematic beside other blocks, drawn in a browser, simulated, and matched with Icarus | `cargo xtask library` on the new modules; a browser test from a blank project to a matched VCD |

Each milestone ends with deliberate breaks of what it adds, a full `cargo xtask ci`,
and a commit, as in phase 5.

## Choices made, to overrule if wanted

- **Priority, not exclusive conditions.** Transitions out of a state are tried in
  order, so overlapping conditions are allowed and mean "the first". This is what an
  `if ... else if` in Verilog does, and needs no proof that conditions do not overlap.
  The editor shows the order as numbers on the arrows.
- **Staying is the default.** A state with no transition taken stays. No arrow is
  needed for it.
- **The encoding is a setting, not a drawing.** States have names; their codes are
  worked out. Binary numbers them in the order they were made.
- **No hierarchy inside a state machine.** A state does not hold another machine. A
  machine can be one module among others in a schematic.

## Not in this phase

- Turning existing Verilog into a state machine diagram.
- Proving two machines the same. (Equivalent states within one machine are found and
  merged, in F4.)
- Counters and data inside a state machine (an "extended" machine). Data paths stay
  in schematics, with the machine choosing what they do.

## F1: done

`crates/creda_schem/src/fsm.rs` holds the machine; `Module.fsm` holds one, read and
written as `fsm: Fsm(...)` with no `Some`, what is at its default left out. A file with a
machine is format 6. Until F3, lowering refuses one: "it is a state machine, which cannot
be simulated yet".

| Check | Where |
| --- | --- |
| The 1011 detector read, written back byte for byte, its IDs the module's | `tests/fsm.rs` |
| Each refusal: repeated and empty names, IDs, transitions to and from nowhere, no start, the clock and reset not inputs of one bit or the same, outputs that are not outputs, a machine that is a drawing too | `tests/fsm.rs` |
| 1,000 machines made at random, of up to six states, read back the same | `tests/fsm.rs` |
| `creda fmt` makes a project with one format 6; `creda check` says it cannot be simulated yet | `creda_cli/tests/cli.rs` |

Deliberate breaks: 14, each caught.

## F2: done

`crates/creda_schem/src/cond.rs` reads conditions and values: inputs, bits of them,
numbers, `! ~ -`, `+ -`, `<< >>`, comparisons, `& ^ |`, `&& ||`, bound as in Verilog.
Every part has its own width and nothing widens it: `a + b` is as wide as the wider and
drops a carry; a comparison and `! && ||` are one bit; a number is as wide as it needs.
A machine's problems now say what is wrong with each condition and value: not read, at
which character; a condition not one bit; a value wider than its output; a name that is
no input, or is the clock.

| Check | Where |
| --- | --- |
| Precedence, numbers, bits, each error at its character, widths, the checks of a condition and a value, values worked out by hand | `creda_schem/tests/cond.rs` |
| A machine's problems, for its conditions and values | `creda_schem/tests/cond.rs` |
| Each operator alone, on inputs of 1 to 40 bits and with numbers: 756 expressions, 30,240 values, the same as Icarus | `creda_live/tests/conditions.rs`, in `cargo xtask blocks` |
| 400 expressions made at random, 12,000 values, the same as Icarus | the same |

The Verilog of an expression puts each part in braces, which Verilog sizes by the part
alone, so Icarus works with the widths CReda gives.

Deliberate breaks: 11. One was missed: a guard that kept `<` from being read as the start
of `<<`, which the shifts, binding tighter, already take. It did nothing and is gone.

## F3: done

`crates/creda_schem/src/lower_fsm.rs` lowers a machine to cells: a register of the
state's code (`$dff`, `$sdff` or `$adff`, the reset either way up), a `$eq` of it with
each state's whole code, the next state by a `$mux` for each transition from the last
to the first, and each output likewise over what the state sets and the default. The
register is a net called `state`. A code no state has is no state: the machine stays in
it, or with `safe` goes to its start, and its outputs are their defaults.

The states are chosen among by a `$mux` each, not one `$pmux`. With the state unknown,
as at power-up, a `$pmux` gives X; a `$mux` gives what its two sides agree on, as
Verilog's `case` does where every branch gives the same. The detector's `found` is 0 at
time 0 in Icarus while `din` is 0, and is in CReda too.

| Check | Where |
| --- | --- |
| `tests/projects/fsm`: two detectors of 1011, one reset on the clock, one at once and low, and a count of what one finds, against `tests/designs/fsm` under Icarus: 9 signals, power-up X and 0, both engines | `cargo xtask project` |
| 300 machines made at random (up to seven states, every reset, every encoding, safe or not, outputs of states and of transitions), each against Verilog the test writes by its own path, a `case` on the state's number: 120,234 steps of one input each, the same | `creda_live/tests/fsm.rs`, in `cargo xtask blocks` |
| The detector stepped by hand; each encoding's codes; a safe machine leaves a code no state has, another stays | `creda_live/tests/fsm.rs`, `creda_schem/tests/fsm.rs` |
| `creda check` takes a machine; `creda lay-out` leaves one alone | `creda_cli/tests/cli.rs` |

Deliberate breaks: 11, each caught.

## F4a: done, the diagram

F4 is in two parts: F4a draws and edits a machine; F4b finds what is wrong with one as it
is drawn, and merges states that are the same.

A state dragged from the palette into a module with nothing in it makes the module a
machine, with a clock `clk` and a reset `rst` made for it; then the palette offers only
ports and states. The wire tool draws a transition from state to state: a drag, or a press
on each, or a drag out of a state and back for a loop. A state is a ring with its name and
what it sets; the start has an arrow into it; two transitions between the same states bow
apart; a loop is above its state; each is labelled with its place among those out of its
state, its condition, and what it sets. States, transitions and ports are selected, moved,
deleted (a state with its transitions, the start passing to the next), copied, pasted and
undone. The properties are a state's name, outputs and note; a transition's condition, its
place, and outputs; and with nothing selected, the machine's clock, reset, start, encoding,
what it does in a code no state has, and its defaults.

Each change to a machine is one `Become` of the module, which the document judges whole
and undo takes back whole. `crates/creda_schem/src/fsm_edit.rs` holds the edits; the
scene draws states as `Item::Circle` and transitions as lines along a curve.

| Check | Where |
| --- | --- |
| Each gesture, field, refusal and undo | `creda_schem/tests/fsm_editor.rs` |
| The detector of 1011 drawn by hand in a browser, saved, opened again unchanged | `web/tests/fsm.mjs` |
| What it drew matches `tests/designs/detector` under Icarus: 5 signals, the state too, power-up X and 0 | `cargo xtask web` |

Deliberate breaks: 10. One was missed, that Escape gave up the tool with the transition;
the test now sees the tool kept.

Not yet: renaming an input that a condition reads is refused until the condition is
changed; the conditions are not rewritten with it.

## F4b: done, what trying a machine finds

`crates/creda_schem/src/fsm_analysis.rs` tries a machine: in each state, on each value of
the inputs it reads, which transition is taken, where it goes, and what the outputs are.
The inputs are tried every way when they are 12 bits or fewer together, else 4,096 ways at
random with all 0 and all 1, and what is found is then said to be "for the ways of the
inputs tried". The editor works it out once for each change, when it is asked for.

Shown as problems, each at its state: a state never reached from the start; a transition
never taken, because its condition is never 1 or because one before it is wherever it
would be; a state the machine never leaves but by its reset; one from which it never comes
back to its start, or to a state the same as its start; and states that are the same,
found only when the inputs were tried every way. Shown in a state's properties: where it
stays, as the first way of the inputs and how many there are; and, for a state that is
the same as others, "merge into", which in one step sends what went to it to the other and
takes it away with what went from it.

| Check | Where |
| --- | --- |
| Each finding on the detector changed a little; the merge from a state's properties, and undone; inputs too wide to try every way | `creda_schem/tests/fsm_analysis.rs` |
| 317 machines made at random, each with a twin of a state: the twin found the same; with the 1,573 transitions and states found never taken or reached taken away and 61 states merged, each does on every one of 300 steps what it did | `creda_live/tests/fsm.rs` |
| In a browser: where a state stays, a state never reached, a transition never taken, and nothing wrong once it is reached and left | `web/tests/fsm.mjs` |

Deliberate breaks: 11, each caught.

## F5: done, a machine simulated

A machine's state is a signal, `n_state`, named `state` (or `state_` if a port is), as
wide as its code: the session has it, a probe can be on it, and the waveform writes it by
the names of the states, a radix offered for it alone ("its state in the waveform" in the
machine's properties). While simulating, the state it is in is lit on its diagram, and the
states and transitions the run has not been through are dashed; the machine's properties
say how many of each it has been through, and which not.

What the run has been through is worked out in the worker from the history, from where it
was last worked out to (`History::each_change_since`), and afresh when the run is reset: a
transition is taken at a rising edge of the clock, the first out of the state whose
condition held just before it, unless the reset was active.

| Check | Where |
| --- | --- |
| What the detector's run has been through, step by step and all at once, a reset mid-run taking no transition, and afresh after a reset to time zero | `creda_live/tests/fsm.rs` |
| The state lit and what was not visited dashed; the state's radix offered for it alone; a state's name for its code | `creda_schem/tests/fsm_editor.rs`, `creda_live/src/wave.rs` |
| In a browser: a detector inside a schematic, gone into, reset and given 1, 0, 1: its state lit (by the pixels), what the run has been through said, and the waveform naming each state in turn | `web/tests/fsm_sim.mjs`, on `?project=fsm` |

Deliberate breaks: 10. Two were missed: a reset at an edge was taken for a transition, seen
now with a reset mid-run; and a guard against a rise of the clock where the last look
ended, which cannot happen, and is gone.

## F6: done, a machine in tables and maps

"Tables and maps", in a machine's properties, opens a panel over its diagram:

- the state table, each state on each way of the inputs to the next state and outputs,
  when there are 32 ways or fewer; and the same by the states' codes;
- a Karnaugh map of each bit of the next state and of each output, up to six variables,
  the bits of the state the highest first and then of the inputs, in Gray order, a code no
  state has "don't care" (`x`); under each, its sum of products, "at least cost" when the
  search shows it: fewest products, then fewest literals. Beyond six variables the
  equations alone, to ten;
- the encodings side by side: binary, Gray and one-hot, each with its flip-flops and the
  products and literals of its maps' sums of products. (The cells CReda makes are the
  same in number for each: it finds a state by comparing its whole code, whatever the
  encoding. What an encoding costs is in its equations.)
- the codes no state has, and where each leads: it stays, or goes to the start.

`crates/creda_schem/src/fsm_tables.rs` builds them from what trying the machine found;
prime implicants by merging terms a bit apart, essential primes first, then a search of
covers with a budget, beyond which a short cover is found greedily and said not to be
least.

| Check | Where |
| --- | --- |
| The detector's tables and equations, worked out by hand; codes no state has as "don't care", and where they lead; a cyclic function's least cover; each map against its table, on machines changed at random | `creda_schem/tests/fsm_tables.rs` |
| The equations of the maps of 286 machines made at random, as Verilog, against a `case` written for each by its own path, under Icarus: 35,232 states and ways of the inputs, the same | `creda_live/tests/fsm.rs`, in `cargo xtask blocks` |
| The state table against runs: 35,816 outputs and 5,613 edges of the clock as it says | `creda_live/tests/fsm.rs` |
| In a browser: the detector's tables, maps, equations and encodings; one-hot, its codes no state has, and safe | `web/tests/fsm_tables.mjs` |

Deliberate breaks: 10, each caught.

## F7: done, end to end, and the library's machines

The library has nine machines. Six are machines alone; three are machines with the data
they work on around them, a bit counter and a shift register, as a schematic:

| Module | What it is |
| --- | --- |
| `traffic_light` | green until a walker asks and the timer ticks; yellow; red with the walk light |
| `detect_1011` | 1011 on a line, overlapping allowed |
| `can_stuff` | the bit stuffing of CAN: after five bits of one value a stuff bit of the other; between frames it starts again |
| `multicycle_control` | the control of a multi-cycle processor: fetch, decode, then an ALU operation, a load, a store or a branch in the cycles each takes |
| `skid_buffer` | the control of a stage of a pipeline with valid and ready and a skid register: empty, one, two |
| `eth_rx` | the framing of an Ethernet frame a byte at a time: preamble, start of frame, data, the end, and errors |
| `uart_rx` | a UART receiver, a bit a tick: `uart_rx_control`, a counter and a shift register |
| `spi_master` | SPI, mode 0, a byte: `spi_control`, a counter and a register that loads or shifts |
| `i2c_write` | I2C, writing a byte with its acknowledge: `i2c_control`, a counter and a register |

These are the controllers of those protocols and processors, not all of them: `uart_rx`
samples a bit on each tick, not in its middle; `i2c_write` drives `sda` and reads `sda_in`
rather than sharing one line; `can_stuff` is the stuffing, not the frame.

| Check | Where |
| --- | --- |
| Each against Verilog of its own in `tests/designs/everything`, written as Verilog commonly is (a state register and `case`, or counters), on every port through the top: 258 signals, power-up X and 0, both engines | `cargo xtask library` |
| Each has nothing wrong as trying it finds; `can_stuff` was found never to come back to its start but by its reset, and now starts again between frames | `creda_schem/tests/library.rs` |
| A crossing drawn in a browser from a blank project: `traffic_light` and `clock_divider` placed from the library, named, their parameters set, wired to ports by hand; saved and opened again unchanged; and as the Verilog of `tests/designs/crossing`, on 25 signals, the machine's state too | `web/tests/crossing.mjs`, `cargo xtask web` |

The layout leaves a machine as its states are placed, wherever it is asked to lay one
out. `cross` is a word of SystemVerilog, so the traffic light's walk light is `walk_on`.

Deliberate breaks: 9, one in each machine of the library and one in the layout. One was
missed, the layout laying out a machine, as the test of the library no longer asked it
to; a test now does.
