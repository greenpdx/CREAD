# Plan: inputs set where they are seen, and a testbench written in the page

Status: V1 done (Verilog read and written), V2 done (a testbench in Verilog played), V3 done (the testbench in the page), S1 done (a value typed on the sheet), V4 done (drawings written as Verilog), V5 done (Verilog made into a netlist without Yosys: elaboration and continuous logic), V6 done (blocks of statements: flops, latches, power-up values), V7 done (memories, `$readmemh`, picorv32, and Verilog imported without Yosys, in the page too), S2 done (an input set in the waveform, from a time). All done.

Asked for: inputs set on the display, on the sheet and in the waveform; and a testbench
script written, run and checked in the page. (This is item 1 of `user-list.md`, the
testbench file.)

## What is there

- **Sheet:** a 1-bit input flips when clicked; a wider one only puts the cursor in its
  field in the panel under the sheet, where it is typed.
- **Panel:** each input's value, a clock made or stopped and its period; Edge, Cycle,
  Cycles, Run, Reset.
- **Bench:** what was done to the inputs is kept as steps (`at`, input, value or clock);
  **Save bench** writes them as `bench.ron`, and `creda play` runs one from the command
  line to a VCD. The page cannot open, write or run one. `Session::replay` plays steps
  from time zero.

## S1: a value typed on the sheet

Any input clicked on the sheet while simulating: a 1-bit input still flips; a wider one
(or a 1-bit one with Alt) opens a small field over its symbol, holding its value. Enter
sets it (a number, `0x` hex, `0b` binary, `x`), Escape or a click away leaves it as it
was; a value that is wrong is said under the field and kept to be put right. A clock is
not set so: the field says it is a clock, and its period is changed there.

Checked by: a browser test on the sheet's inputs: a wide input set by typing on its
symbol, the panel and the output following; a wrong value said and nothing changed;
Escape; a 1-bit input still flipped.

### S1: done

While simulating, a press on an input of the top on the sheet:

- **One bit,** not a clock: turned over, as before. A button (shown held while pressed):
  held, as before.
- **Wider, a clock, or any pressed with Alt** (a button too, then not held): a field opens
  over its symbol (`Project::input_at` says where it is on the screen), holding its value,
  all of it selected; a clock's holds its period and says so. **Enter** sets it (a number,
  `0x` hex, `0b` binary, `x`; a clock's period, even); the panel and the sheet follow and
  the field goes. A value refused is said under the field (`` `99` does not fit in 4
  bits ``), nothing changes, and the field waits to be put right: typed in again, the
  reason goes. **Escape**, or a press elsewhere (but while it says why), lets it go and
  leaves the input as it was.
- The panel's fields for wide inputs are as they were; the press no longer goes to them.

| Check | Where |
| --- | --- |
| An input's place on the screen, through the view; none for a name not an input | `cargo test -p creda_web` |
| In a browser, on the demo ALU: a's field over its symbol, holding 0, focused and all selected; `0xa` and Enter, a 10 in the panel and the field gone; `99` for b refused and why, nothing changed, the field waiting through a press elsewhere, Escape letting it go; typed in again the reason gone and a press elsewhere letting it go; `0b0101`; typed then pressed away, as it was; `rst`, a button, held and let go, and with Alt typed 1 with nothing held; `clk`, a clock: its period, an odd one refused, 20 set. On the counter: `en` turned over by a press, and with Alt typed `x` | `web/tests/sheet_field.mjs`, in `ci` |
| The panel, the demo, the ALU, the taps and the smoke tests as they were | in `ci` |

Deliberate breaks: 13. Twelve caught at once; one missed, the reason for a refusal kept
while it was being put right (so a press elsewhere would not let the field go): now
typed in again and checked. Caught now.

## S2: an input set in the waveform

An input's row in the waveform: a double click at a time opens the same field there, "from
time t". The value is set from t on, as a step at t (replacing one there for that input);
the steps after it stay. The run is then played again from zero to where it was, with the
steps so changed, and the waveform, sheet and panel show the new run. Undo puts the steps
back as they were and plays again.

Checked by: Rust: the steps changed and replayed give the same as a run made by hand with
the value set at t. Browser: a counter's `en` set to 0 from a time in the past: the count
stops there in the waveform, and the steps (Save bench) have it.

### S2: done

While simulating, a double click on the row of an input of the top in the waveform, on
the plot, opens a field there: `en from 45`, holding what the input was at that time (a
clock's period, for a clock), all of it selected. **Enter** gives it that from that time:
a step at that time (in place of one there for the input), the steps after it kept, and
the run played again from zero to where it was (`Session::set_from`, `play_steps`); the
waveform, the sheet and the panel show the new run, and **Save bench** has the step. A
value refused is said under the field and nothing changes; it waits through a press
elsewhere, and **Escape** lets it go. **Undo set** in the waveform's bar, or Ctrl+Z with
the waveform last pressed on, puts the steps back as they were and plays the run again;
a change made by hand (a value, a clock, a reset, a testbench) leaves nothing to undo.
The row of an output, or of a net, is not set: the page says only inputs are.

| Check | Where |
| --- | --- |
| Set from a time past, the run played again is the run made by hand with the value set then, value for value at every time, and its steps; set back, the run as it was; before a later step, which stays; a step at a time with others after them; an input (a clock too) first given a value late is still zero (no edges) before it; refused (after the run, too wide, an odd period, no such input), nothing changes | `cargo test -p creda_live --test session` |
| `place_at`: a row and its time; nothing on the gutter, below the rows, on a bit of an open bus | `cargo test -p creda_live --test wave` |
| `Live`: set and made a clock from a time, the bench with the step, refused with why, undone to the run as it was, nothing to undo after a change by hand | `cargo test -p creda_web` |
| In a browser, the counter counting ten cycles: `en` set to 0 from 45 by a double click on its row, the count stopped there (3) in the panel and in the waveform, counting before; the bench saved has the step; `2` refused with why, waiting through a press elsewhere, Escape; Undo set, and Ctrl+Z, counting all along again; `q`'s row not set, and why | `web/tests/wave_set.mjs`, in `ci` |

Deliberate breaks: 15. Ten caught at once; one that cannot be reached (the steps played
again after a refusal, which the checks before make impossible); four missed, each a part
nothing had: a clock made late playing from zero, a step put before others at its time,
a bit of an open bus taken for its row, and a refusal let go by a press elsewhere. Each
added; caught now.

## A Verilog reader and writer of CReda's own

Asked for as well: a general Verilog reader and writer, used for testbenches, for drawings
written out as Verilog, for editing and reformatting Verilog in the page, and for designs
read without Yosys. The language: **Verilog-2005** (IEEE 1364-2005) and the parts of
SystemVerilog used most in plain RTL and testbenches: `logic`, `bit`, `int`, `byte`,
`always_ff` / `always_comb` / `always_latch`, `++`, `--`, `+=` and the like, `$error`,
`$fatal`, `$warning`, `$info`, `typedef enum` and `typedef` of a packed type, `'0`/`'1`,
`unique` / `priority` before `case` and `if`, `for (int i = 0; ...)`, named ends
(`end : name`). Not taken (said with its line): classes, interfaces, packages, assertions,
constraints, `fork`, structs and unions, queues and dynamic arrays.

A new crate, `creda_verilog`, with no dependencies, built for WASM as for the command line.

### V1: read and write

- **Preprocessor:** `` `define `` (with arguments), `` `undef ``, `` `ifdef `` /
  `` `ifndef `` / `` `elsif `` / `` `else `` / `` `endif ``, `` `include `` (files given by
  the caller: a folder on the command line, the project's files in the page),
  `` `timescale ``, `` `default_nettype ``, `` `resetall ``; every token keeps the file,
  line and column it came from, through macros.
- **Parser:** the whole of a source to a syntax tree with places: modules (ANSI and
  older port lists, parameters), declarations (nets, variables, arrays, `integer`, `real`,
  `time`, `genvar`), `assign`, instances (named, ordered, `.*`, parameters by name and
  order, arrays of instances), `generate` (`for`, `if`, `case`, blocks named or not),
  `initial`, `always` and its SystemVerilog kinds, tasks and functions (automatic too),
  every statement, every expression with Verilog's precedence, attributes `(* *)` kept,
  `specify` blocks read and kept as they are, primitives (`and`, `nand`, ..., `bufif0`).
  Errors with file, line and column, and the parser goes on past one to find the next.
- **Writer:** the tree as Verilog in one layout (indent, spacing, a line per statement,
  long lists broken), comments kept where they were.

Checked by: every `.v` in the repo, picorv32 and Yosys's `simlib.v` among them, read with
no error, written, and read again to the same tree; written, each design still runs its
testbench under Icarus to the same `expect.log`, and Yosys finds the written design the
same as the original (`equiv_make` / `equiv_induct` on the two). Errors: a set of broken
sources, each error at its place. Writing a written file again changes nothing.

### V1: done

`creda_verilog`, with no dependencies, built for WASM too: `read` (preprocess and parse,
problems as `file:line:column: message`), `write` (a file read, its comments kept),
`write_tree` (a tree made), `tokens` (what a file reads as, to compare).

- **What is kept:** numbers as spelt (`8'hFf`, `3 'h 7` as `3'h7`), parentheses, labels
  (`end : name`, `name : begin`), `begin`/`end` around one statement, `default` with or
  without its colon, `or` or `,` in event lists, attributes on items, statements, ports,
  connections and operators, directives, `specify` blocks as written, empty lines between
  items and statements, and comments: before what they were before, or at the end of the
  line they ended (moved before the next item when they were inside an expression or a
  list written on one line).
- **Layout:** two spaces to a level; `begin` on the line of its `if`, `always`, `for` or
  `case` item; `end else begin`; a statement after `if` on the next line, after `#5` or
  `@(...)` on the same; arithmetic in brackets without spaces (`[WIDTH-1:0]`); a port
  list over a hundred characters, or of more than four ports, or with comments, one port
  to a line, and so an instance's connections; no empty line after `begin`.
- **Yosys's own Verilog**, as its libraries are written: `$` names for modules and
  instances, `$error(...)` and `$attribute(...)` as items, `(n)'b0` and `width'b0`,
  `module X (...);`, commas after the last port or connection, `a.b` as an instance's
  name. Older Verilog's use of SystemVerilog words as names (a port `do`, a wire `bit`).
- **Not taken, and said:** classes, interfaces, packages, programs, assertions, type
  parameters, user-defined primitives (`primitive`), configurations.
- **Macros:** written as what they made. **Format** in the page (V3) is for files with no
  macros used and no `` `ifdef ``: `Read::preprocessed` says if a file has them, and
  Format will say so rather than lose them.

| Check | Where |
| --- | --- |
| Every `.v` of the repo (52), read with no problem; written, the same tokens as the file; written again, the same text; every comment there, in order | `cargo test -p creda_verilog` |
| The same for every `.v` installed: Yosys's 212 files (its cell libraries for every vendor, `simlib.v`, its maps), Icarus's and Verilator's examples: 229 in all, in 3.3 s. Four are said not to be read, each for what it says: two Verilator examples with assertions, one with a type parameter, one of Gowin's with a port list going on into the next `input` | same, ignored by a plain run; in `ci` |
| The 25 testbenches of `tests/designs`, and their designs, read and written: under Icarus each prints its `expect.log` (picorv32's programs too) | same |
| Yosys proves each of the 24 designs as written the same as the original (`equiv_make`, `equiv_simple`, `equiv_induct`) | same |
| Layout: a messy module, branches and cases, a long port list and instance, the testbench given | `tests/language.rs` |
| Verilog-2005 and the SystemVerilog taken, piece by piece; operators binding as Verilog says (each in parentheses); what would run together kept apart; comments at the ends of lines; macros with arguments, `` `ifdef `` / `` `elsif `` / `` `else ``, `` `include ``, `` `__LINE__ ``, a `` `define `` over lines | same |
| Errors in a broken file, each at its line and column, in order, reading going on past each: a missing value, a missing `;` (the next `always` read), a macro not defined, `class`, an `` `ifdef `` not closed; a string and a comment not closed, a character not Verilog | same |

Deliberate breaks: 22. Eighteen caught at once; four missed, three of them gaps:
`` `elsif `` after a branch taken (now a file read with each set of macros); `&` binding
as `|` (the round trip cannot see it, the tokens being the same: now each operator's
binding checked in a tree with every operation in parentheses); and two operators, a
name escaped, arithmetic in brackets run together (now each written apart). Caught now.
The fourth, a `//` comment not stopping what may follow it on its line, cannot change
anything: nothing follows one on its line.

### V2: the testbench played

S3, below, on the reader: the testbench's syntax tree played on the project's simulation.

### V2: done

`creda_live::testbench::play(project, name, text, options)`: the file read by
`creda_verilog`, made into a program (`testbench/program.rs`), and run on the project's
`Session` (`testbench/machine.rs`). `creda play PROJECT tb.v` runs one from the command
line: what it prints on standard output, what failed on standard error with
`file:line: at time T`, the VCD its `$dumpfile` names (or `--vcd`), `--plusarg
+name=value` as `vvp` takes them, `--limit`; exit with failure if anything failed.

- **The design** is the module placed whose name is the project's top: by named ports or
  in order. Its inputs are given what the testbench drives them with (any expression of
  its `reg`s, Z if not connected), from the start: the session starts with them, so a
  reset given by an edge is not given by the start (`Session::start_with`). Its outputs
  are `wire`s; `dut.inner.x` reads a wire inside.
- **A clock** `always #h clk = ~clk;`, with `clk` a 1-bit `reg` starting at 0, given
  nothing else, driving an input: the session's own clock of period 2h. Any other way of
  writing a clock runs as a process.
- **In an instant,** as Verilog orders it: every process able to go goes until it
  waits; what the design is given it is given, and it settles; events and `wait`s that
  now hold wake their processes; when nothing more is active, what waited `#0` goes on;
  then nonblocking assignments land. Then time moves to the next delay's end, a delayed
  nonblocking assignment, or (if anything waits on an event) the next clock edge. A
  clock with nothing left to wake runs on to the limit, as Icarus would run for ever.
- **Taken:** `reg`, `wire`, `integer`, `time`, `logic`, `bit`, `int` and kin, signed or
  not, ranges either way round, arrays; `parameter`, `localparam`; `assign` to a wire;
  `initial`, `always`; `begin`/`end`; `=`, `<=`, `+=` and kin, `++`; delays inside an
  assignment; `if`, `case`, `casez`, `casex`, `for`, `while`, `do`, `repeat`, `forever`,
  `break`, `continue`; `#`, `@(posedge|negedge|...)`, `@name`, `wait`, `->`; tasks
  (inputs, outputs, inouts) and functions; every operator, by Verilog's rules of width,
  sign, X and Z; `$display`/`$write`/`$strobe`/`$monitor` and their `b`/`h`/`o` kin with
  Icarus's formats (`%d %h %x %o %b %s %c %t %m %%`, widths, `-`, `0`); `$time`,
  `$stime`, `$random` (IEEE's, as Icarus has it, with or without a seed), `$signed`,
  `$unsigned`, `$clog2`, `$bits`, `$test$plusargs`, `$value$plusargs`; `$finish`,
  `$stop`, `$error`, `$fatal`, `$warning`, `$info`; `$dumpfile` (its name a string or a
  variable), `$dumpvars` and kin (the whole run is kept anyway).
- **Not taken, said with its line:** `fork`, `disable`, `force`/`release`, `$readmemh`
  (yet), real numbers and delays of part of a unit, `@*`, `generate`, gates, more than one
  instance, any other module placed.
- **Failures:** `$error`, `$fatal`, a `$display` begun `FAIL` or `ERROR`, the limit
  reached before `$finish`, and a loop that never waits (stopped after a set number of
  steps in one instant); each with its time and line.

| Check | Where |
| --- | --- |
| The seven testbenches of `tests/designs` with drawn projects (alu_demo, counter, fsm, levels, mini_alu, regfile, vblock), played on the drawings: each prints its `expect.log` exactly, with no failure, to `$finish` | `cargo test -p creda_live --test testbench` |
| The same seven, powered up to X and to zero: every port at every instant as in Icarus's runs (`target/ref/*/ref.vcd`, `ref_zero.vcd`) | same |
| A testbench of the parts of Verilog a testbench uses (`tests/benches/mini_alu_features.v`, about 60 lines printed: formats, arithmetic signed and not, X and Z, selects, loops, cases, tasks, functions, arrays, the design read, `$random`, delays, nonblocking and `#0`, events, `wait`, `$strobe`, `$monitor`), played here and under Icarus with the design's Verilog: the same, line for line | same, ignored by a plain run; in `ci` |
| A testbench as one is written (`top u(...)`, `#1000 $finish`, `$dumpfile`): run to `$finish`, its clock the session's, its count where it should be; a clock written another way | same |
| Failures with time and line: `$error`, `FAIL`, the limit, a loop that never waits; what cannot be played with its place: another module placed, a port not there, an output to a `reg`, a name not declared, a wire given a value, `fork`, `$readmemh`, a delay of part of a unit, Verilog that does not read, no testbench | same |
| `creda play` on the counter's testbench: its `expect.log` on standard output, the VCD its `$dumpfile` names; one that fails says where and when and exits with failure | `cargo test -p creda_cli` |
| By hand: all seven through `creda play`, their VCDs compared by `creda same` with Icarus's | |

Deliberate breaks: 27. Twenty caught at once; seven missed, each a part the features
testbench did not have: `0 & x`, a remainder by a negative number, a narrow value compared
with a wide one, `casez` with X in its subject, a nonblocking swap, a rising edge from X,
and `$monitor` shown only when what it shows changes. Each added to the testbench, Icarus
checking them; doing so found two things wrong, now right: `$monitor` compared its text,
time and all, so would have shown at every instant; and what waited `#0` went on after
nonblocking assignments landed, where Verilog has it go on before. Caught now, and two
more breaks of those caught.

### V3: Verilog in the page

S4, below, and the editor it has used for any Verilog file of the project (the testbench,
a Verilog block's sources): errors marked on their lines as it is typed, **Format** (the
file read and written back), the file kept with the project.

### V3: done

A **Testbench** button over the sheet opens the panel (`web/src/Testbench.vue`) beside it.

- **The project's testbenches,** each a file of `testbench/` (`.v` or `.sv`), kept with
  its files: in a folder or a zip, saved and opened with the rest, an edit making the
  project unsaved. One is edited at a time, chosen by its name.
- **New:** a testbench for the top as it is drawn (`creda_live::testbench::template`):
  its inputs as `reg`s at 0, its outputs as `wire`s, the top placed; a clock if an input
  of one bit is named as one (`clk`, `clock`), a reset let go at 20 if one is (`rst`,
  `reset`, low if ending `_n`); `$dumpfile`, `$dumpvars`, `#1000 $finish`. Named
  `testbench.v`, or `testbench2.v` and on.
- **The editor:** lines numbered; as it is typed (a quarter of a second after),
  everything that would stop it being played (the reader's errors, and the testbench's:
  a name not declared, a port not there) is listed with its line and column, and its
  line marked; one picked selects its line. **Run** is not offered while any are.
- **Open** a file into the project, **Save** to one, **Remove** (after asking),
  **Format** (`creda_verilog::format`: refused, and why, for a file that uses macros or
  `` `ifdef ``).
- **Run** simulates first if need be, then plays the testbench from time zero in the
  worker (`Live::play_testbench`): its run is the simulation then, so the waveform, the
  sheet and the panel show it, and **Save VCD** saves it. The panel says it passed (to
  `$finish`, nothing failed), or how many failed, or that it ended with nothing to do;
  lists the failures, and what it printed, each with its time. One picked puts the
  waveform's cursor at its time (the sheet shows that instant) and marks its line; the
  lines of failures are marked as such.
- **Not here:** the Verilog of a Verilog block, in the editor. Changed, it would need
  Yosys to make its netlist again, which the page cannot do until V5 to V7; until then
  it stays as it was imported.

| Check | Where |
| --- | --- |
| Testbenches kept with the project's files, refused a name that is not one, opened again with them, unsaved until saved, taken out; New's testbench for the counter, its clock and reset found, reading with nothing wrong; what is wrong with one, line and column; one formatted as written already | `cargo test -p creda_web` |
| A testbench played in the worker: its printing with times and lines, `$finish`'s time; the simulation then the run (its time, its VCD); one that cannot be played says why and changes nothing | same |
| `format`: laid out; one that does not read; one with a macro, refused | `cargo test -p creda_verilog` |
| In a browser, on the counter: New; a mistake marked on its line, listed, its line selected when picked, and Run not offered; the counter's own testbench (`tests/designs/counter/tb.v`) run from not simulating: passed, what it printed as Icarus printed it, the simulation at its end; a line of the log picked: the cursor at its time, the sheet then, its line marked; a check that fails: its time and line, its line marked, picked to its time; Save; Format, and a macro refused; Open, a second kept, Remove after asking, what was typed kept; New again named apart; the project's zip with it; another project, none | `web/tests/bench.mjs`, in `ci` |
| The run's VCD saved from the page: every port at every instant as Icarus has it, and the very bytes `creda play` writes of the same testbench | `cargo xtask web` (`benched`), in `ci` |

Deliberate breaks: 18. Fourteen caught at once; four missed, each a gap now filled: a
name with a folder in it taken (now refused, and checked); the reset's start the wrong
way round (New's text now checked for it); what is typed not kept with the project, only
on screen (now read back after another testbench was opened and taken out); the line
picked marked but another selected (the selection now checked); New a second time over
the first (now named apart, and checked); and another project's panel showing the last
one's testbenches (now checked). Caught now.

### V4: drawings written as Verilog

A drawn module as readable Verilog (its ports, its wires, an `assign` for each gate and
operator, `always @(posedge ...)` for each register, instances for blocks), not the
netlist of Yosys cells written now. Checked by: every drawn project in the tests written,
read by Yosys and by Icarus, run under its testbench to the same log as the drawing's
simulation; read back by V1 with no error.

### V4: done

`creda_schem::hdl::write(project)`: the top and every module it uses, those it places
first, each as a person would write it, laid out by `creda_verilog::format`. `creda verilog
PROJECT [--out FILE]`, and **Save Verilog** in the page.

- **A drawn module:** its parameters as `parameter`s; its ports, and its nets as `wire`s
  (or `reg`, where an `always` gives them their value), by their names, escaped where
  they are not plain or are keywords; its note as a comment above it, and each block's
  note above the block.
- **Each block** as its cells in `lower` mean it: a gate `assign y = a & b & c;` (`~(...)`
  if it inverts); `add`/`sub` with the carry or borrow out as the top of a sum one bit
  wider (`assign {cout, y} = a + b + cin;`); `mul`, `lt`, `le`, `shr`, `extend` with
  `$signed` where SIGNED; `slice` a part select; `join` a concatenation, A on top; `mux2`
  and `mux` (`s == 0 ? a : ... : 0`, 0 past the last input); `decoder`, `encoder` (the last
  that is 1), `tristate` (`{W{1'bz}}`); `reg` an `always @(posedge|negedge clk ...)` with
  its reset over its enable, at once or on the clock; `latch`, `sr_latch` (R wins);
  `ram`/`rom` an array, its contents written in as the file gives them (a word of `x`
  all unknown), reads at once or on the clock; `alu` an `assign` choosing by OP, its
  flags as the cells have them.
- **A state machine:** its codes as `localparam`s named for its states, a register with
  its reset (on the clock or at once, high or low), and an `always @*` of the next state
  and the outputs, a `case` of the states, each state's transitions in order as `if` /
  `else if`; conditions and values worked out at their own widths as the machine has
  them (braced where Verilog would widen them), numbers sized.
- **An instance** of another module with its parameters; of a **Verilog block**, by the
  name its source has and with the parameters it was imported with (from the netlist),
  its source written once after.

| Check | Where |
| --- | --- |
| Every block of the library, at every count of inputs and widths `blocks.rs` tries (gates, arithmetic and compares, select, storage over 200 steps, the ALU), written by CReda and run under Icarus on the same random inputs as the drawing: the same outputs, bit for bit, as the drawn block (and as the Verilog written by hand) | `cargo test -p creda_live --test blocks`, in `ci` |
| The seven drawn projects with testbenches (alu_demo, counter, fsm, levels, mini_alu, regfile, vblock), written and run under Icarus with their designs' testbenches: each prints its `expect.log` | `cargo test -p creda_live --test testbench`, in `ci` |
| Every project of `tests/projects` written: Yosys reads and elaborates it (`hierarchy -check`, `proc`), and CReda's reader finds nothing wrong | same |
| Names escaped; widths and expressions; a condition kept at its own width; the counter written, every line; what cannot be written says why | `cargo test -p creda_schem` |
| `creda verilog`, to standard output and to a file; **Save Verilog** in a browser | `cargo test -p creda_cli`; `web/tests/bench.mjs` |

Deliberate breaks: 30, one of each block's and the machine's meanings and of the
instances. All caught at once.

Found while making it: a memory's file read by `$readmemh` makes a word written `x` only
its low digit unknown, where CReda has the whole word unknown, so the contents are
written into the Verilog; and `$signed(a) >>> n` inside an unsigned `?:` is a logical
shift, so the ALU's SRA is braced.

### V5 to V7: designs read without Yosys

Verilog read, elaborated and turned into CReda's netlist in Rust, so a design is imported
and simulated in the page with no Yosys: **V5** elaboration (parameters, `generate`, the
hierarchy, widths and signedness, constant functions) and continuous logic (`assign`,
operators, primitives); **V6** `always` blocks (to multiplexers, flip-flops with their
resets and enables, latches), tasks and functions in them; **V7** memories and `initial`
contents (`$readmemh`), and the page's import using it. Checked, each, by every design in
`tests/designs` read both ways, by Yosys and by CReda, and the two netlists simulated under
the same testbench to the same log and the same values at every instant; picorv32 running
its programs last.

### V5: done

`creda_synth::synthesize(files, top)`: Verilog sources read by `creda_verilog`, the top
(given, or the module no other places) and every module under it made into a
`creda_core::ir::Design` of the cells of Yosys's library, as Yosys's `read_verilog` and
`scripts/elab.ys` make them. `creda info|sim|compare|...` take a `.v` or `.sv` file as
the design, made so.

- **Elaboration:** each module made once for each set of parameter values (named
  `name#(P=v,...)` where given): parameters by name and in order, in the header or the
  body, typed or not; `localparam`; constant functions run (loops, `if`, `case`, parts of
  variables, `return`); ranges either way round; `generate` `for`, `if`, `case` and blocks,
  named and not (`genblkN`), their nets named under them (`b[0].n`); ports the ANSI way and
  the old; a net used and not declared a wire of one bit; `supply0`, `supply1`.
- **Continuous logic:** `assign` (to a net, a bit or part of one, a concatenation) and a
  wire's declaration assignment, each expression by Verilog's rules of width and sign, a
  cell to an operator: `$add` to `$pow`, the shifts (`$sshr` signed), compares, `$eqx`,
  logic, reductions, `$mux`; constants folded where every bit is one (by
  `creda_core::ops`, moved there from the testbench); a select whose place is not known a
  `$shiftx`; a power of two raised a shift, and to a small constant multiplications, as
  Yosys makes them; gates (`and` to `xnor`, `buf`, `not`, `bufif`, `notif`); instances of
  modules; `c ? a : 'bz` and `bufif` a `$tribuf`, several driving one net; a constant X
  given to a cell a 0 (`setundef -zero`).
- **Not yet, said with its line:** `always` and `initial` (V6), arrays (V7), `defparam`,
  arrays of instances, names into other modules, a function called with what is not a
  constant (V6).

Found and put right on the way: `creda_hdl::verilog` dropped the space that ends an
escaped name used whole in a connection, so Yosys could not read the netlist back.

| Check | Where |
| --- | --- |
| The designs of `tests/designs` with no blocks of statements (loop_sr, mini_alu, tribus), made by CReda: simulated against Icarus's references of Yosys's netlist, powered up to X and to zero, every signal at every instant the same | `cargo test -p creda_synth --test designs`, in `ci` |
| mini_alu, and two designs made for this (`tests/synth/arith`: every operator at widths and signs that differ, selects not known, a range not from 0; `tests/synth/structure`: parameters every way, constant functions, generate, the hierarchy, gates, supplies, a concatenation driven): Yosys proves CReda's netlist the same as its own (`equiv_make`, `equiv_simple`, `equiv_induct`). A loop of gates and tristates are simulated, not proved: Yosys's prover takes neither | same |
| arith, structure and `tests/synth/powers` (powers every way, which Yosys's prover does not take): 300 random vectors, now and then an input all X, through Icarus running the Verilog and CReda simulating its netlist: every output the same, bit for bit | same |
| The modules made for each set of values, generate's names, a net declared by use, constants folded and X a 0, tristates, a constant function run; what cannot be made said at its line and column | `tests/making.rs` |
| `creda info` and `creda compare` on a `.v` file, against a reference; one that does not read says where | `cargo test -p creda_cli` |

Deliberate breaks: 22. Seventeen caught at once; five missed, each a part the designs did
not have: a compare whose right side is the wider, a select not known in a range not
from 0, parameters given in order that differ from the defaults, `supply0`/`supply1`, and
`!==` made as `!=` (the same but for X, which the vectors then never had). Each added; the
vectors now give an input all X now and then, Icarus agreeing. Caught now.

### V6: done

`always`, `always_ff`, `always_comb`, `always_latch` and `initial` made into cells by
`creda_synth` (`src/module/process.rs`), as Yosys's `proc` and `opt` make them, so a design
of `tests/designs` with no memory is made and simulated without Yosys.

- **Statements run on values that are cells' outputs:** blocking assignments read after
  them, nonblocking ones apart; parts of a variable given values, at a place known or not;
  `if`, `case`, `casez`, `casex` joined into choices: a `$pmux` where no two items can
  match at once, a chain of `$mux` first item first where they can; items no value
  reaches left out (`proc_rmdead`); a `case` every value of which has an item has no
  "none matched" (no latch); loops run through (`for`, `while`, `repeat`, `do`) where their
  ends are known; functions and tasks run on values not known; variables of named blocks.
- **Edges:** a block on one edge makes flops of what it gives values to; on two, an `if`
  first on the other one's level is a reset that does not wait: `$adff` to a constant,
  `$aldff` to a value, and what it does not reset kept while it is on.
- **Levels:** what a block gives a value on every path drives the net; where a path keeps
  it, a `$dlatch` open when none does, its enable as `proc_dlatch` makes it; a choice of Z
  a `$tribuf`.
- **For the whole module, as `opt_dff`:** a choice of a constant in front of a flop's data
  its synchronous reset (`$sdff`), choices that give it its own value its enable
  (`$dffe`, `$sdffe`, `$adffe`, `$sdffce` where the enable gates the reset), a flop whose
  data is a constant only that constant, flops that take the same one; cells nothing reads
  gone.
- **Power-up values:** from `initial`, from a declaration (`reg q = 1`, `output reg q = 1`),
  a bit at a time.
- **Refused, with the line:** a `$display` in a block (Yosys makes a `$print` cell),
  `always` that waits a time, `forever`, `wait`, a loop whose end is not known, two
  controls that do not wait for the clock, arrays (V7).

| Check | Where |
| --- | --- |
| Every design of `tests/designs` with no memory, 17 (alu, alu_demo, clocks, counter, crossing, detector, fsm, hier, initvals, latches, levels, loop_sr, mini_alu, muxes, tribus, two_clocks, wide), made by CReda: simulated against Icarus's references of Yosys's netlist, powered up to X and to zero, every signal at every instant the same | `cargo test -p creda_synth --test designs`, in `ci` |
| The same 15 that Yosys's prover takes (not loop_sr, tribus), and `tests/synth/blocks` (every kind of block, flop, reset, enable, latch, `case`, function and task): Yosys proves CReda's netlist the same as its own | same |
| arith, structure, powers, blocks: 300 random vectors through CReda and through Icarus running Yosys's own netlist (data, then resets, then clocks, each its own instant): every output bit the same; and with inputs X now and then, every bit both know the same (Yosys's own simplifications know some bits CReda leaves X) | same |
| Each kind of block makes the cell Yosys does, with its controls and polarities; full cases, overlapping items, left-out items; latches' enables; tristates; power-up values; functions and tasks; what is refused, at its line | `tests/making.rs` |
| `creda info` on a clocked `.v`: an `$sdffe` | `cargo test -p creda_cli` |

Found and put right on the way: a `case` on unsized items (`0:`, `1:`) is compared at 32
bits, so it was not seen to be full and made a latch Yosys does not: a case is now
looked at on the bits of its subject that change. And the vector check now runs Icarus on
Yosys's netlist, not the source: where an input is X a block of statements and the cells
made of it differ, as they do for Yosys.

Deliberate breaks: 30. Twenty-four caught at once; six missed, each a part nothing had:
a tristate driven from the `else`, an `initial` of one bit over a declaration's value, an
overlapping item giving what the default does on some bits, a reset whose constant is the
`else`'s, a `case` on an edge with no default, and two flops alike but for their power-up.
Each added; caught now.

### V7: done

Memories and their contents, every design of `tests/designs` and picorv32 made by CReda,
and Verilog imported as a block without Yosys, on the command line and in the page.

- **Memories** (`src/module/memory.rs`), as `scripts/elab.ys` makes them: a read where its
  value is used, at once (the same address read twice one port); a write on a block's
  clock a port of its own, its enable, address and data what the block's choices leave
  them (0, X, X where it is not reached), part of a word too, the later of a block's
  writes the one that wins (`WR_PRIORITY_MASK`); contents from an `initial` (a loop of
  them too) and from `$readmemh` and `$readmemb` (comments, `@address`, a start and an
  end), a file read through what the caller gives; a memory's ports one `$mem_v2`. Refused,
  with the line: one written in a block on levels or by a reset that does not wait, of
  more than one dimension, read whole.
- **What Yosys's `opt` does that shows**, found by picorv32: a cell one input settles
  (`0 && x`, `x & 0`, ...) folded; constants carried through the netlist until nothing
  changes; a flop's bit that can only ever be one constant (its data, its resets, its
  power-up value; X and its own value anything) that constant, through its choices too
  when that settles the whole flop, as Yosys folds a choice whole; a flop's data
  rewritten where it is when its enable is pulled out, so the net the block named shows
  what Yosys's does; a net nothing drives that has a power-up value that value
  (`integer i` of an `initial` loop); `(* parallel_case *)` and `(* full_case *)` taken.
- **Kept as Yosys keeps it:** `creda_hdl::yosys_json::write`, the netlist as `write_json`
  writes it, which `read` reads back.
- **Import without Yosys:** `creda import --creda` (Yosys still the default, so the kept
  netlists stay as they are); `creda_synth::synthesize_with` gives the top's parameters
  values, the top keeping its name. In the page, **Import Verilog** in the Modules panel
  (`Project::import_verilog`): the block made in the browser, checked to be something the
  simulator runs, kept as `verilog/<block>.json` and `.v` with the same note as
  `creda import`, one step to undo. A block imported again replaces its earlier self.

Afterwards, from a design given to the page (a processor whose register file is cleared by
a reset that does not wait for the clock): a memory written in a block on more than one edge,
or in one on levels, is made registers, a word each, named `regs[0]`, `regs[1]`, ..., from
0 (or its lowest index, if below), as Yosys's `mem2reg` makes it: a read the word at its
address, chosen among them (a constant one, that word); a write each word whose address it
is. The words are then flops (with that reset) or logic, as any variable is. A memory
written on a clock alone is still one `$mem_v2`. Checked by `tests/synth/resetmem` (a
register file cleared so, a table written on levels, one numbered from 2, a RAM): proved
by Yosys the same as its own netlist, and run against Icarus on Yosys's. The vector check
now starts every input at 0, and gives X to data and resets only: a clock that comes out
of X is an edge to the Verilog array Yosys writes a memory as, and not to a memory cell.

Found and put right on the way: undoing a module put in where one was took it away
altogether (`Workspace`'s turn now gives the one it replaced back); a workspace's revision
could stay the same over such a change, so the page did not look again (editors' revisions
are now kept when they go); `creda_hdl::verilog` wrote a string parameter (`MEMID`) without
escaping its backslash, and a port of no bits as an error.

| Check | Where |
| --- | --- |
| Every design of `tests/designs` but picorv32, 22, made by CReda and kept as Yosys's JSON and read back: against Icarus's references of Yosys's netlist, powered up to X and to zero, every signal at every instant the same | `cargo test -p creda_synth --test designs`, in `ci` |
| picorv32 made by CReda running the programs of its three testbenches (the smoke one, rv32i, the bench): 170 signals at every instant, both power-ups, the same | same |
| Yosys proves CReda's netlist the same as its own (`scripts/elab.ys`, memories mapped) for 19 designs; left out: a loop of gates and tristates (loop_sr, tribus, parts), simulated; and in `everything`, `u_can_a.next` and `u_can_b.next` (a state machine's next state, which `opt_dff` rewrites in paths the flop's enable makes don't-care, differently from CReda; its flop is proved, and the net is the reference's at every instant of the replay) | same |
| Memories one cell with their ports, enables and priorities; addresses as wide as the last index; contents from an `initial` and from files; parameters given to the top; parallel and full cases; flops that are constants and those they feed | `tests/making.rs` |
| `creda import --creda`: the block CReda made runs vblock's testbench to what it printed with Yosys's, and the project checks | `cargo xtask import`, in `ci` |
| The page's import: what it made said, the block in the palette, undone at once to nothing to save, the design simulated to the same values as with Yosys's; Verilog that does not read, and a name of the library, refused with why and nothing changed | `web/tests/import_verilog.mjs`, in `ci`; `creda_web`'s `verilog_is_imported_as_a_block_without_yosys` |

Deliberate breaks: 27. Twenty-one caught at once; six missed, five a part nothing had (an
address one wider at 17 words, a `@` address in hex, `parallel_case`, `full_case`, the
attributes read at all), each added and caught now; and one the same as what it broke (a
constant flop's bit put into what reads it, which the constant that drives it does anyway).

## S3 (V2): the testbench, in Verilog

A testbench is a Verilog module, as one written for Icarus is: the design's top placed in
it, its inputs driven from `reg`s, its outputs on `wire`s, time passing in `initial`
blocks. For example:

    module testbench();
      reg [31:0] i_instruction = 0;
      wire [31:0] o_immediate;
      top ai45(.i_instruction(i_instruction), .o_immediate(o_immediate));
      initial begin
        #10 i_instruction = 32'h00500093;
        #10 if (o_immediate !== 32'd5) $error("addi: got %h", o_immediate);
        #1000 $finish;
      end
      initial begin
        $dumpfile("testbench.vcd");
        $dumpvars(0, testbench);
      end
    endmodule

The design is not run from this file: it is the project's top, simulated as it is now.
Yosys cannot read a testbench (`initial`, `#`, `$finish` are not hardware), so CReda reads
it with its own Verilog reader (V1) and plays it on the simulation as the steps are
played now. What it takes, a testbench's usual part of Verilog:

- **Declarations:** `reg` and `wire`, with widths and a starting value (`= 0`);
  `integer`; `parameter` / `localparam`; `` `timescale `` read and kept to.
- **The design placed once,** by named ports (`.a(a)`) or in order; its name must be the
  project's top, its ports its ports.
- **`initial` blocks,** any number, run side by side as Icarus runs them: `begin`/`end`;
  `#n` delays; `=` (and `<=`) to `reg`s; `if`/`else`; `repeat (n)`; `for` and `while` over
  `integer`s; `forever`; `@(posedge x)`, `@(negedge x)`, `@(x)`, `wait (e)`.
- **`always`** with a delay or an event: `always #5 clk = ~clk;`, `always @(posedge clk)`.
  A clock so written is a clock in the simulation.
- **Expressions:** numbers in any base with `x`/`z`, the operators of Verilog (`===` and
  `!==` too), part and bit selects, concatenation, the inputs, outputs and wires of the
  design's top read by name, and `uut.inner.wire` into it.
- **System tasks:** `$display`, `$write`, `$monitor` (to the bench's log), `$time`,
  `$finish`, `$stop`, `$error`, `$fatal`, `$dumpfile` / `$dumpvars` (the VCD it names is
  the run, saved), `$random` (as Icarus gives it, from its seed).

What it does not take is said with its line ("`fork` is not taken in a testbench"). A
failure is `$error` or `$fatal` reached, or a `$display` starting with `FAIL` / `ERROR`:
each with its time and line. `creda play testbench.v` plays it (the project from the
folder) and exits with an error if anything failed; `bench.ron` is still read.

Checked by: Rust: each construct read and played; errors with their lines; and the same
testbenches run through Icarus with the design's Verilog, the two VCDs the same (as the
page's runs are checked now), the counter's and the adder's. The command line: pass and
fail exit codes.

## S4 (V3): the testbench in the page

A **Testbench** panel beside the simulation: the Verilog edited (lines numbered, what
cannot be read marked on its line as it is typed), **Run** (from time zero: the waveform,
sheet and panel show the run, to `$finish` or its end), **Open** and **Save** as a `.v`
file kept with the project (in `testbench/`, apart from the design's `verilog/`), and
**New** (a testbench made for the top: its ports declared, the top placed, a clock if it
has one, `$dumpvars` and `$finish`, as the example). After a run: its log (`$display`), and
each failure with its time; one clicked puts the waveform's cursor and the sheet at its
time and marks its line.

Checked by: a browser test: a testbench made by **New** for the counter, a mistake in it
said on its line, put right, run; a check that holds and one that fails, with its time and
line; a failure clicked shows its time; saved and opened again; the VCD the same as
Icarus's for that file.

Each milestone: deliberate breaks, `cargo xtask ci`, then a commit.
