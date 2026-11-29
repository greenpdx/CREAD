# Plan: inputs set where they are seen, and a testbench written in the page

Status: V1 done (Verilog read and written). Order: V2 (the testbench), V3, S1, then V4, V5 to V7, and S2.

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

## S2: an input set in the waveform

An input's row in the waveform: a double click at a time opens the same field there, "from
time t". The value is set from t on, as a step at t (replacing one there for that input);
the steps after it stay. The run is then played again from zero to where it was, with the
steps so changed, and the waveform, sheet and panel show the new run. Undo puts the steps
back as they were and plays again.

Checked by: Rust: the steps changed and replayed give the same as a run made by hand with
the value set at t. Browser: a counter's `en` set to 0 from a time in the past: the count
stops there in the waveform, and the steps (Save bench) have it.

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

### V3: Verilog in the page

S4, below, and the editor it has used for any Verilog file of the project (the testbench,
a Verilog block's sources): errors marked on their lines as it is typed, **Format** (the
file read and written back), the file kept with the project.

### V4: drawings written as Verilog

A drawn module as readable Verilog (its ports, its wires, an `assign` for each gate and
operator, `always @(posedge ...)` for each register, instances for blocks), not the
netlist of Yosys cells written now. Checked by: every drawn project in the tests written,
read by Yosys and by Icarus, run under its testbench to the same log as the drawing's
simulation; read back by V1 with no error.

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
