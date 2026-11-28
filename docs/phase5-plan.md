# CReda Phase 5 Plan: The Library

Agreed Nov 28, 2026, with three changes written in below. L0 and L1 are done; the rest is not started.

## Outcome

The blocks a digital design is drawn from are all there, found where one looks for them, and each is one block with parameters and not a family of near copies. What is built from them over and over, a counter or a debouncer, comes with the tool as a module that can be opened. What is neither is brought in as Verilog.

Phase 5 is done when all of these hold:

1. A gate has as many inputs as its instance says: one `nand` is a NAND of two, three or eight, of any width. Changing the number changes the symbol, and is refused while it would take away a pin that is connected.
2. Every primitive in the tables below is in the palette, in its group, and lowers to cells the simulator has.
3. Every primitive is checked against Verilog under Icarus, for random inputs, at several widths and several counts of inputs: the same as the cell conformance of phase 1, one level up.
4. A memory is placed, given its contents from a file of hex words, written and read in simulation, and matches Icarus.
5. A register is on the rising edge or the falling, with a reset on the clock or at once, as its instance says. A memory is read at two addresses and written at a third in one cycle.
6. The modules that come with the tool, a counter and the rest, are placed from the palette, and can be gone into and copied into the project to change.
7. A switch, a button, a clock and a lamp are placed on the sheet, and while simulating a press on the switch drives the net and the lamp shows it.
8. An ALU with flags is one block, its operation shown by name in the waveform, and its fast model and its lowered cells agree for every operation and width.
9. For every block of ChipInventor's Basics, Logic, Bus and Clock groups, the table at the end of this plan says what in CReda does its work, and each of those is tested.
10. A design of a few dozen blocks from across the library is drawn in a browser and matches its Verilog under Icarus.
11. `cargo xtask ci` runs a browser test of all of the above.

The state machine drawn as a state diagram, which the system plan has in phase 5, is its own editor and its own plan: phase 5b, after this.

## What phase 5 starts from

| Already there | Where |
| --- | --- |
| 15 blocks, each with a `WIDTH`: `const`, `not`, `and`, `or`, `xor`, `reduce_and`, `reduce_or`, `add`, `sub`, `eq`, `lt`, `mux2`, `reg`, `slice`, `join` | the starter library |
| `reg` with optional `EN` and `RST` pins, which choose among four flops by which are connected | phase 2 |
| 61 cell kinds in the simulator, each checked against Yosys's own model: shifts, multiply, divide, every flop and latch, memory with any number of ports, tristate | phase 1 |
| A tap and a joiner drawn small, with what they do written in them | phase 4 |
| Modules of a project placed as parts; a block made of a selection; Verilog brought in as a block | phase 4 |
| A palette with three flat groups: ports, blocks, modules | phase 2 |

So nothing new is needed in the simulator. What is missing is in the library itself: most of the cells have no block, a block's pins cannot depend on a parameter, and the palette is one list.

## To confirm first

| Question | Why it matters |
| --- | --- |
| What does a block whose pins depend on a parameter need: in the symbol, in the commands when the parameter changes, in the file, and in lowering? | everything with `INPUTS` rests on it |
| Can the `reg` block's way of choosing a flop by which optional pins are connected carry an edge and a kind of reset as well, or is it clearer as parameters? | criterion 5 |
| How is a memory's contents kept: in the instance, in a file beside the module, and how does the page get it? | criterion 4 |
| Where do the modules that come with the tool live, and what happens to a project that uses one when the tool's copy changes? | criterion 6 |
| Is a switch or a lamp a block that lowers to something, or a port of the top module drawn another way? | criterion 7 |

## Confirmed at L0

### Agreed, and changed

The nine decisions put for confirmation were agreed, with these changes:

| Change | In the plan as |
| --- | --- |
| Gates as bus components, 16, 32 and 64 bits wide | presets in the palette: each gate at each of those widths, beside the presets for the number of inputs. They are the one block with `WIDTH` set |
| A memory read twice and written at the same time | `ram` has two read ports and one write port, each with an address of its own, all usable in one cycle. The second read port is optional pins |
| `mux2` an alias | `mux2` is another name for `mux` with two inputs: read where it is found, and written as `mux` from then on |

### The design to test on

`tests/designs/parts` is one of everything the tables below have a block for, in Verilog, each on outputs of its own: gates of three inputs and their inverses, a buffer, two tristate drivers on one bus, parity, add with carry in and out, negate, multiply signed and not, the three shifts, the compares, a mux of four, a decoder with enable, a priority encoder, a register on the falling edge and one with a reset that acts at once, a latch, extend both ways, a memory with one write port and two read ports, a memory that is only read, and a join of three.

| Check | Result |
| --- | --- |
| The Verilog and its Yosys netlist under Icarus print what `expect.log` has | yes; the reset raised and let go between two clock edges is seen at once |
| The cells Yosys makes of it | 47, of 23 kinds, every one a kind the simulator has |
| `creda compare` of the netlist against the reference | match: 45 signals at 159 instants, powered up as X and as zero, on all three engines |

So every block in the tables lowers to cells that are already right. What phase 5 builds is the blocks, not the simulation of them.

The module was first called `library`, which is a word of Verilog's own, as `small` was in phase 4. It is `parts`.

### The questions

| Question | Answer | What it means for the plan |
| --- | --- | --- |
| What does a block whose pins depend on a parameter need? | A block's pins are a fixed list, with names fixed when the tool is built, and a symbol is asked for by the block's name alone. That is asked in a dozen places: the pins on the sheet, the drawing, the pin under the pointer, what is being placed, the width of a new net, the properties, making a block, and lowering. Each has the instance in hand, or can. The file needs nothing: a connection is by the pin's name, and `INPUTS` is a parameter like `WIDTH` | L1 gives a block a rule in place of a list, pins for these parameters, and has each of those places ask with the instance's. Nothing in the format changes |
| What when the parameter changes? | Setting a parameter is a command already. Nothing checks that a connection is to a pin the block has, short of lowering, which says "a `and` has no pin `C`" | L1 has the editor refuse a change that would take a connected pin away, and lists a connection to a pin that is not there among the problems, for a file changed by hand |
| Can `reg` carry an edge and a kind of reset? | Yes. It already chooses among four flops by which optional pins are connected; the falling edge is one parameter of every one of them, and a reset that acts at once is the two flops `$adff` and `$adffe` beside the four. A block's parameters are numbers | two parameters that are 0 or 1, `FALLING` and `ASYNC`, each shown in the properties as a choice of two by name. The plan's `EDGE` and `RESET` are these |
| How is a memory's contents kept? | A memory cell wants its contents as one value of as many bits as it has words by width, with X where nothing is given. An instance's parameters are numbers and names, so the contents are not a parameter; and the page already reads files other than modules, since phase 4's Verilog blocks | a file of hex words, `memory/<module>.<name>.hex`, named by a parameter of the instance and kept with the module that uses it, as a Verilog block's files are kept. Read, checked, saved and zipped with the rest |
| Where do the modules that come with the tool live? | Nowhere yet. A project kept with the tool is built into the page already, as the sample counter is | a project in the repository, `library/`, checked like `tests/projects` and built in. Placing from it adds the module to the project in the same step that places the instance, as making a block does |
| Is a switch or a lamp a block, or a port drawn another way? | A session drives the top module's inputs and nothing else, and what is on the sheet at the top is its ports. A block that drove a net inside would be a second way to do what an input does | a port, drawn another way: a port has how it is shown, plain, switch, button, clock, lamp or digit. It acts at the top, where a press on an input already changes it, and is a plain port in the files of a design that holds the module, and in its Verilog |

## Gates at L1

### One gate, as many inputs as it is given

`and`, `or`, `xor`, `nand`, `nor` and `xnor` each have `INPUTS` beside `WIDTH`: a number from 2 to 8, 2 unless set. The pins are `A`, `B`, `C` and on down the left, and `Y` on the right. A gate of two is what it was, and its file says nothing of `INPUTS`.

| When `INPUTS` is changed | What happens |
| --- | --- |
| Made more | pins are added below the others, which keep their places; the wires drawn stay where they are |
| Made fewer | the last pins go. If one of them is connected it is refused, and the first such is named: "`nand1.C` is connected, and a `nand` of 2 inputs has no `C`: clear `C` in its properties first" |
| Not a number from 2 to 8 | refused: "a `nand` has from 2 to 8 inputs, not `9`". It is a plain number, not an expression |

`nand`, `nor` and `xnor` are new, and so is `buf`. One that inverts is drawn with a bubble where its output leaves the body, `not` among them.

A gate of several inputs is lowered to a chain of cells of two, and one that inverts to those and a `$not`. The cell that drives the output has the instance's name, as the one cell of a gate of two always had; those before it are numbered under it, `g$1`.

### A pin taken off what it is on

There was no way to disconnect one pin: deleting a wire leaves the connection, as it should, and only deleting the block took it away. So a gate once wired could never have been made smaller. An instance's pins are now fields of its properties that can be set:

- **cleared**, the pin is on nothing, and the wire that ended on it goes with it, in one step;
- **given the name of a port or a net**, it is on that, moved from whatever it was on.

A connection to a pin the block does not have as it is, which a file changed by hand may hold, is listed among the problems.

### The palette

In groups that fold, in place of one list: Ports, Gates, Reduce, Arithmetic, Compare, Select, Storage, Bus, and the project's Modules. A box above them finds a block by any part of its name or of what is said of it.

A preset is a name for a block with a parameter set. There are 30, five for each gate: `nand3` and `nand4` for the number of inputs, and `nand16`, `nand32` and `nand64` for a bus. They are shown only when looked for, so the list is no longer for them, and any number of inputs from 3 to 8 can be typed as a name whether or not it is listed. What is placed is the one block.

### Everywhere a block's pins are asked for

A block's pins were a list fixed for the block. They are now what the block has for the parameters an instance gives, and each place that asked by the block's name asks with the instance: the pins on the sheet, the drawing, what the pointer is over, what is being placed, the width of a new net, the properties, making a block, and lowering. The file's form is as it was.

### Checks

| What | Result |
| --- | --- |
| A `nand` of two made three, eight, and two again | its pins and their places at each; the symbol as tall as its inputs; `INPUTS` in the file when it is not two, and not when it is |
| An `and` of five with wires on the first, third and fifth, made fewer | refused at four, three, two and by clearing, naming the first connected pin that would go; made six, the wires are where they were |
| A pin cleared; given a name; given another; given one that is not there | off, with its wire; on; moved in one step; refused |
| A file with three connected and two inputs | not a circuit, and listed among the problems |
| What each gate lowers to | one cell for two inputs, with the instance's name; a chain for more; a `$not` after for one that inverts |
| The presets | `nand3`, `xor8`, `and16`, `nor64` are what they say; `nand2`, `nand9`, `add3` and others are not presets; every one listed places its block with one parameter set |
| Drawn (`tests/golden/gates.txt`) | each of the six at 2, 3 and 8 inputs; one bubble on each that inverts and none on the others |
| Against Verilog under Icarus (`cargo xtask blocks`) | 216 blocks as drawn: each of the six at 2 to 8 inputs and at 1, 3, 8, 33 and 64 bits, and `buf` and `not`. 24 random vectors each, 5,184 values, all the same |
| Files kept before this | every project of `tests/projects` reads, is written the same, and matches Icarus, as CI has always held |
| In a browser (`web/tests/gates.mjs`) | the groups; a search by name, by what a block does, and for what is not there; `nand3` placed by name and wired; five inputs, nine refused, two refused with wires on it, three again; simulated through all it matters: low only with all three high; `C` cleared and the gate made two |

Deliberate breaks: 21, of which 17 against the native tests and 4 against Icarus: a gate's kind changed, the inversion left out, an input used twice in the chain, the buffer made an inverter. All were caught.

### Left for later

- The presets by number of inputs are for gates only until `mux`, `join` and `decoder` have a number too, at L2 and L3.
- A gate turned on its side has its pins along the top; one of eight is then wide.
- The search finds by words in what is said of a block, which is as good as those words are.

## Arithmetic, compare, bus and select at L2 and L3

### What there is now

| Group | New | How it is lowered |
| --- | --- | --- |
| Gates | `tristate` | `$tribuf`. Several may drive one net; with none enabled the net is `z` |
| Reduce | `reduce_xor` | `$reduce_xor` |
| Arithmetic | `neg`, `mul` (twice as wide, `SIGNED`), `shl`, `shr` (`SIGNED` keeps the sign), carry on `add` | `$neg`, `$mul`, `$shl`, `$shr` or `$sshr`. An `add` with `CARRY` has `CIN` and `COUT`, and is two `$add`: A and B one bit wider, then the carry in |
| Compare | `ne`, `le` | `$ne`, `$le` |
| Select | `mux` of 2 to 16, `decoder` of 2 to 16 outputs, `encoder` of 2 to 16 inputs | `$mux` for two and `$bmux` for more, zeros past the last input; `$demux` of `EN`, or of 1 without it; for the encoder, a `$reduce_or` for `ANY` and a chain of `$mux`, the last input that is 1 winning |
| Bus | `join` of 2 to 8, `extend` | a chain of `$concat`, `A` the upper bits; `$pos`, with zeros or the sign above |

The amount of a shift is as wide as it takes to count the bits, and a mux's select as wide as it takes to name its inputs: `clog2` of them.

Presets for these: `mux4`, `mux8`, `mux16`, `decoder4` and so on, `encoder4`, and `join3`, `join4`. A number is how many inputs or outputs, never a width, so `mux16` is sixteen inputs.

### A join of several

The join made one `join` of two for each pair, so four nets made three joiners. It now makes one, with an input for each net: the highest on the sheet is `A`, the upper bits. Its properties have a width for each input it has, and no more. More than eight are refused, with how many were selected.

A joiner had `HIGH` and `LOW`. One in a file kept from before is read as `A` and `B`, with their widths, and written so; `tests/golden/taps.txt`, kept from H6, reads and draws as it did.

### `mux2`

The plan said a `mux2` would be read as a `mux` of two and written as `mux` from then on. It is not written so. The kept projects `levels` and `mini_alu` have one, and rewriting would change their files the moment they were opened and saved, though nothing in them was changed. So `mux2` stays a block, read, simulated and written as it was, and not offered in the palette, where `mux` of two is what is placed.

### A module named as a block now is

A project may have a module of its own named `mux`, `ram`, `latch` or any of the 18 names that are blocks now and were not. Lowering takes a library block before a module of the same name, so such a project would have simulated as something else without a word. It is now refused when read: "the module `mux` has the name of a block of the library, and would be taken for it: rename it, its file and where it is placed, to open the project". None of the projects kept here has one.

## Storage at L4

| Block | Pins | Parameters | Lowered to |
| --- | --- | --- | --- |
| `reg` | `CLK`, `D`, `EN` and `RST` optional; `Q` | `FALLING` and `ASYNC` beside `WIDTH` and `RESET_VALUE` | `$dff`, `$dffe`, `$sdff`, `$sdffe`, `$adff`, `$adffe`, with the clock's polarity |
| `latch` | `D`, `EN`; `Q` | `WIDTH` | `$dlatch` |
| `sr_latch` | `S`, `R`; `Q`, bit by bit | `WIDTH` | `$sr`, clear winning |
| `ram` | `CLK`, `WE`, `WADDR`, `WDATA`, `RADDR`, `RADDR2` optional; `RDATA`, `RDATA2` | `WIDTH`, `ADDR_WIDTH` (up to 20), `READ` | one `$mem_v2` with one write port and one or two read ports |
| `rom` | `ADDR`; `DATA` | `WIDTH`, `ADDR_WIDTH` | one `$mem_v2` with one read port and none to write |

A read on the clock gives the word as it was before the write of the same edge; a read at once gives it as it is after.

`FALLING`, `ASYNC`, `READ`, `SIGNED` and `CARRY` are shown in the properties as a choice by name, "rising edge" or "falling edge", and kept in the file as 0 or 1, or not at all when it is the default. A number may still be typed. One set to an expression is shown as it is written.

### A memory's contents

A file of hex words in the project, `memory/<module>.<instance>.hex`: the first word at address 0, any number to a line, `_` within a word as wished, `//` to the end of a line a comment, and `x` for a word not known. Words not given power up as the simulation does. A word too wide, a word that is not hex, or more words than the memory holds is refused with its line. A file for an instance that is not there is refused with which.

The command line reads them, the page reads them from a folder or a zip and writes them back, and a kept project of the page can have them. In the project they are kept by the instance's ID, so a memory renamed keeps its contents and they are written under its new name. `tests/projects/regfile` is a ram of 16 words whose first four are in `memory/regfile.mem.hex`, against `tests/designs/regfile`.

### Checks at L2, L3 and L4

| What | Result |
| --- | --- |
| Arithmetic, compare and bus against Icarus | 131 blocks as drawn: each at widths from 2 to 64, signed and not where there is the choice, `mul` up to 32, `extend` from 1 to 64 bits, taps anywhere along a bus, `join` of 2 to 8 inputs of different widths, constants. 3,144 sets of inputs, all the same |
| Select against Icarus | 92 blocks: `mux` at every count from 2 to 16 and three widths, `decoder` at every count with its enable and without, `encoder` at every count, and `mux2`. 3,680 sets of inputs, all the same |
| Gates against Icarus | as at L1, with `tristate` at three widths: 219 blocks, 5,256 sets |
| Storage against Icarus | 57 blocks run through 200 steps each, one input changing at a time and the clock most often: every kind of register at each edge, with and without its enable and its reset, the reset at once checked between edges; `latch` and `sr_latch`; `ram` read at once and on the clock, with one read port and two; `rom`; at widths of 1 to 33 bits, with words from a file and words not given. 11,400 steps, all the same |
| Two `tristate` on one net | it carries the one enabled, and is `z` with neither |
| A ram, natively | its file's words at once; a word not given is 0 or unknown as power-up says; written at one address while two are read, the new word after the edge and not before; a wrong file refused with its line |
| `tests/projects/regfile` | matches its design under Icarus on every signal, at both power-ups and with both engines |
| Choices | a register's edge and reset set by name, kept as numbers, the default kept as nothing, an expression shown as written |
| A second read port | `RDATA2` wired without `RADDR2` is refused |
| A module named `mux` | the project is refused, saying why |
| In a browser (`web/tests/join.mjs`) | the count tapped two bits at a time, and the four taps joined by one joiner of four, in the order drawn: 0x25 gives 0x58 |
| In a browser (`web/tests/memory.mjs`) | `?project=regfile`: `READ` shown as a choice; the file's words read at once; a write and two reads in one cycle; saved to a zip with `memory/regfile.mem.hex`, opened in a fresh page, and the file's words still there |

Deliberate breaks: 43. 20 against Icarus, each in what a block is lowered to: a shift's sign, the carry, a join's order, an encoder's numbers and its `ANY`, what a mux gives past its last input, a decoder with no enable, a sign extended, `le`, `ne`, `reduce_xor`, `neg`, a signed product, a register's edge and its reset at once, a latch's enable, set and reset changed over, a read on the clock, the second read port, the contents of the file. The rest against the native tests, the `regfile` project and the browser: the memory file's reader, where its files are written and read, the choices by name, a module named as a block, a join's widths, the number of a joiner's inputs, a joiner kept from before, the second read without its address, `mux2` in the palette, presets. All were caught in the end. Three were missed at first, and each said something: the break runner took a browser test that crashed for one that passed; a choice's name was made a number in two places, now one; and a test of a renamed memory had only the memory on the sheet, so could not tell its instance from the first, and now has another block placed before it.

### Left for later

- A memory's contents can be read and saved, but not changed in the page; that needs an editor for them.
- A `ram` of more than 20 address bits is refused: its contents are one value in the simulator, and a million words is as far as that goes well.
- Making a block of a selection does not yet carry a memory's contents into the new module.
- A preset to place `lt` with its inputs changed over, as greater than, is not made yet.

## The library at L5

### What it has

`library/` is a project like any other: 15 modules drawn from the blocks, each with a note that says what it is, and a top, `everything`, that places every one on ports of its own. The top is not offered to place.

| Module | Parameters | Drawn from |
| --- | --- | --- |
| `counter` | `WIDTH` | `add`, `const`, `reg`, `reduce_and`: the sample counter |
| `counter_updown` | `WIDTH` | `add`, `sub`, two `mux`, `or`, `reg`; `load` takes `d` whatever `en` is |
| `counter_mod` | `WIDTH`, `LIMIT` | `add`, `eq`, `mux`, `and`, `reg`; `wrap` is 1 in the cycle it starts again |
| `clock_divider` | `WIDTH`, `LIMIT` | a `counter_mod` always enabled: `tick` one clock in `LIMIT + 1` |
| `shift_register` | `WIDTH`, `LEFT` | two taps, two joins, a `mux` chosen by `LEFT`, `reg` |
| `edge_detect` | | `reg`, `not`, `and` |
| `sync` | | two `reg` |
| `debounce` | `WIDTH` | `xor`, `add`, `mux`, `reduce_and`, `and`, two `reg`: `y` takes `a` once it has differed for 2 to the `WIDTH` clocks |
| `t_ff`, `jk_ff`, `sr_ff` | | gates and a `reg` with its reset |
| `full_adder` | | an `xor` of three, three `and`, an `or` of three |
| `seven_segment` | | a `rom` whose words are `memory/seven_segment.digits.hex` |
| `bcd_counter` | | a `counter_mod` of 4 bits to 9 |
| `register_file` | `WIDTH`, `ADDR_WIDTH` | a `ram`, two reads and a write |

`edge` became `edge_detect`: `edge` is a word of Verilog's own.

### Against Verilog

`tests/designs/everything` is the same 15 modules written as Verilog of their own, not from the drawings, and the same top. Its testbench resets, writes every register, then drives every input at random for 400 cycles. The library matches it on 126 signals at 821 instants, every port of every module and every name they share inside, with both engines and at both power-ups. `cargo xtask library` checks it, and CI runs that.

Making the reference found a fault in `creda power-up`: a `case` that Yosys makes into a rom of its own is a memory whose place in the design it cannot name, so the testbench that powers it up does not build. The reference declares its table as a memory instead, which it can name.

### Drawn by a layout

The modules were written as their connections, with no drawing, and drawn by a layout made for them, `creda_schem::layout`, which is also a command: `creda lay-out <project>` draws every module of a project that has no drawing.

Blocks go in columns by how far they are from the inputs, a register starting again from the left; within a column each is put level with what drives it, where there is room. Each net has a column of its own in the gap after what drives it; a wire to the next column goes along it and in, and one further on or back goes down to a row of its own below everything and up a column of its own before what it goes to. No two nets share a column or a row, so wires of different nets only cross. It is plain: wires that go far go the long way round, and a drawing can be tidied by hand from there.

The layout takes the instances in the order of their IDs, as a file keeps them, so that what it draws does not depend on the order it was given them.

### Placing from it

The palette has a group, Library, of the library's modules the project has none of the name of. Placing one copies it into the project, with every module of the library it holds that the project does not have, as part of the same step: one undo takes the instance and the copies away, and one redo brings them back. A module the project has of the same name is used, not replaced. The copy is the project's from then on: changing it changes nothing in the library or in any other project. A memory's words come with the module that holds it.

What the project says, such as "`clock_divider` and `counter_mod` are copied into the project from the library", now stays until something is done, where before a pointer moving over the sheet took it away.

### Checks at L5

| What | Result |
| --- | --- |
| The library against its Verilog | 126 signals at 821 instants; event and fast engines; power-up X and 0 |
| Every module drawn whole | no problems in any of the 16, as kept, and as the layout draws each again from nothing, which is also what is kept |
| Placing `clock_divider` in a new project | it and `counter_mod` copied; the message; no longer offered; one undo takes all three away, one redo brings them back; a second placed copies nothing |
| A project with a `counter_mod` of its own | only `clock_divider` is copied, and the project's own is used; the copy changed, the library's is not |
| `seven_segment` placed | its words come with it, as `memory/seven_segment.digits.hex` |
| In a browser (`web/tests/library.mjs`) | the Library group, without the counter the project has nor the library's top; found by what it says of itself; `clock_divider` placed in the sample counter with `counter_mod`; gone into, its `LIMIT` made 3; a new project has the library's own, 9 |

Deliberate breaks: 13. The layout with its check for a turn that would touch another net left out, with the arrivals all on one track, and taking the instances in the order given; the copy left out of the step, a module the project has copied over, the library offered whatever the project has, its top offered, the message taken away by the pointer, library modules among the project's own, the library left out of the parts, what a copied module holds left behind; and in the library's files a mux's inputs changed over and a digit's segments. All were caught in the end. One was missed at first: the layout's test drew modules read from their files, which are in the order of their IDs already, so it could not tell that the layout sorts them. It now gives them in the other order.

### Left for later

- The layout makes plain drawings, with long ways round. Most could be tidied by hand.
- A module copied from the library does not change when the tool's does, as meant. `creda check` does not yet say which differ.
- `creda power-up` cannot name a rom that Yosys makes from a `case`.

## On the sheet at L6

### A port, shown another way

A port has a way it is shown, beside its side: `plain`, `switch`, `button`, `clock`, `lamp` or `digit`. It is set in the port's properties, "shown as", from the ways that fit it:

| Port | Ways | While simulating |
| --- | --- | --- |
| An input of one bit | plain, switch, button, clock | a switch is turned over by a press, its lever to the right at 1; a button is 1 while the pointer holds it down; a clock is a clock of period 10 as soon as the simulation starts |
| An output of one bit | plain, lamp, digit | a lamp is lit at 1, dark at 0 or while not simulating, and red when unknown |
| An output of more | plain, digit | its value in hex, in a box; `-` while not simulating |
| Anything else | plain | |

Any other is refused with what it is for: "`a` cannot be shown as a lamp: for an output of one bit". A port whose width or direction changes after is listed among the problems: "port `y` is shown as a lamp, which is for an output of one bit".

It is a port all the same. In its module's file it is `Port(..., show: Switch)`, which makes the project format 4; a module that holds this one sees a port; lowering does not look at it, so what is simulated, and its Verilog, is the same as for a plain port. It acts at the top, where a press on an input already changed it: inside an instance it is drawn and does nothing.

### Checks at L6

| What | Result |
| --- | --- |
| The ways offered | an input of one bit, an input of eight, an output of one and of eight, each what the table says; four refused with why; one undo takes a change back |
| Files and netlist | written with `show:`, read back the same; format 4, and a module of plain ports still format 1; the netlist the same as with plain ports |
| A port changed after | a lamp made four bits wide is listed as a problem |
| Drawn | a lamp lit at 1, dark at 0 and while not simulating, unknown at x; a switch's lever further right at 1; a digit of `00101010` written `2a` |
| Held and pressed | a press on a button while simulating holds it and is not a press; a switch is a press and not held; nothing is held while not simulating |
| In a browser (`web/tests/panel.mjs`) | in a new project, a switch, a button and a clock in, two lamps and a digit out, two buffers and a counter from the library, connected by name. Simulated: the clock is one from the start; the lamp is dark, the switch pressed on the sheet, and the lamp read lit from the canvas's pixels on the next frame; the button held and its lamp lit, let go and dark; the counter reset and run five clocks, its digit 5. Saved to a zip and opened in a fresh page: the switch is a port, shown as a switch |

Deliberate breaks: 14. A switch offered for an input of any width, how a port is shown left out of its file, format 4 not given, a port that no longer fits not listed, a lamp dark at 1, a switch's lever always on one side, a button held while not simulating, an undo that does not take the change back, a digit written in bits; and on the page, a clock not made one, a button not set on a press nor cleared on letting go, a lamp's color, and a button pressed as well as held. All were caught in the end. Two were missed at first. The test of a digit looked for its value anywhere, and the wire beside it shows the value too; it now reads the text in the digit's own box. A button pressed as well as held was tried only in the browser, where the button's 1 and then 0 hide it; the native test catches it.

### Left for later

- A clock shown on the sheet has the page's period, 10. Its period is set in the panel, as before.
- A digit of a wide bus is a long box.

## The ALU at L7

### The block

`alu`, in Arithmetic: `A` and `B` of `WIDTH` bits, default 32, and `OP` of four; `Y`, and `ZERO`, `NEG`, `CARRY` and `OVERFLOW`. `OP` is the code RISC-V decodes from an instruction, bit 30 above `funct3`, so a decoder's bits go straight in:

| Code | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 13 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Operation | ADD | SLL | SLT | SLTU | XOR | SRL | OR | AND | SUB | SRA |

Any other code gives 0. `OPS`, a number whose bit `i` keeps the `i`th of these, leaves operations out of an instance; one left out gives 0 for its code, and is not made. A shift is by as many low bits of `B` as count the bits of a word, five of 32, as RISC-V shifts. `ZERO` and `NEG` are of `Y`. `CARRY` is out of the top of ADD; for SUB it is that of `A + ~B + 1`, 1 when nothing is borrowed. `OVERFLOW` is a signed result with the wrong sign, for ADD and SUB. Both are 0 for the rest.

It is lowered to a cell for each operation kept, a compare of `OP` with each code, and a `$pmux` that takes the one chosen; the flags are a few gates more.

### The fast model, measured

`creda_sim::alu` is the ALU as a function of numbers, for words of up to 64 bits. The cells are held to it.

Whether to give the simulator a fast model of the block, one evaluation in place of its cells, was to be measured first. A register of 32 bits that each clock takes what an ALU makes of it and a count runs at 2.1 million cycles a second; with an `add` in the ALU's place, 3.7 million. The ALU's cells cost 209 ns a cycle more than an add. The function does the same work in 2.7 ns. So a fast model would take that design from 2.1 million cycles a second to nearly 3.7, and a design where the ALU is one part of many, a processor, by less.

It is not built into the simulator. It would be a kind of cell of its own, in each engine and in the Verilog written of a design, a second thing to keep right; and two million cycles a second is already more than a person watching a page can use. The function stays as what the cells are held to, and is the model to build in if a design ever wants it.

### Its operation by name

A probe can write its value as `operation`: the name of the operation for the code, `ADD`, `SUB`, and hex for a code of none or one not known. It is offered for signals of four bits. A probe put on what drives an `alu`'s `OP`, with P, is that from the start. It is kept in the file as `radix: Op`, format 4.

### Checks at L7

| What | Result |
| --- | --- |
| By hand | ADD and SUB with and without carry and overflow, the shifts, the compares, a code of none, an operation left out, a shift of 32 bits by five bits of `B`, a 64 bit arithmetic shift |
| The cells against the function | 3,072: every code, at widths 1, 2, 3, 5, 8, 13, 16, 31, 32, 33, 63 and 64, with every operation, with ADD and SRA alone, with the others alone, and with none; words random, all ones, the top bit alone, or equal |
| The cells against Verilog under Icarus | 9 blocks: 8, 16 and 32 bits, with all, with ADD and SRA alone, and with half; 1,800 sets of inputs of every code, each the same. The Verilog written from RISC-V's definitions, not from the cells |
| Names | every code by name, a code of none, an unknown, and another width in hex; a probe of `OP` is `operation` at once, written `radix: Op` in format 4; offered for four bits and not eight |
| In a browser (`web/tests/alu.mjs`) | an `alu` of 8 bits placed in a new project, its pins on ports by name. Simulated: 5 + 3 is 08, 5 - 3 is 02. A probe on `op`, by P, is `operation` in the properties and in the waveform's own choice; the row reads ADD in the first cycle and SUB in the next |

Deliberate breaks: 16, all caught the first time. A shift by every bit of `B`, SLT unsigned, SUB's carry 0 when `A` equals `B`, ADD's carry from the wrong bit, ADD's overflow on signs that differ, an operation left out still made, SRA's code, the function's carry for SUB; the name of an operation in small letters, a probe of `OP` begun in hex, `Op` written as `Hex`, the operation offered for any width; and the waveform's own choice without it. Three of the lowering's were tried against Icarus as well as against the function, and caught by both.

### Left for later

- The ALU's flags are four pins; a design that wants them as one bus joins them.
- No preset by width, `alu8`, yet.

## Decisions this plan makes

Each was a suggestion until the plan was agreed, and stands as changed above.

| Topic | Decision | Why |
| --- | --- | --- |
| Gates with several inputs | one block for each kind of gate, with `INPUTS` on the instance, from 2 to 8, beside `WIDTH`. The pins are `A`, `B`, `C` and on | as `WIDTH` already does for bits. Six kinds by four sizes would be 24 blocks, and ChipInventor's list shows the gaps and the names that come of that |
| More than 8 inputs | join them into a bus and use a `reduce` | a symbol with 9 pins down one side is a bus drawn the long way |
| Familiar names | the palette offers presets that place the one block with its parameters set: `nand3` and the like for the number of inputs, and each gate as a bus of 16, 32 and 64 bits | found by the name people look for, and still one thing to test |
| Inverted gates | `nand`, `nor` and `xnor` are kinds of their own, drawn with a bubble | that is what is looked for; an "invert" option on `and` is not |
| `INPUTS` and `OUTPUTS` | plain numbers, not expressions in a module's parameters | the pins of a symbol must be known to draw it |
| Taking pins away | making `INPUTS` smaller is refused while the pins that would go are connected | nothing is disconnected behind the back |
| `mux2` | an alias: another name for `mux` with two inputs, read where it is found and written as `mux` from then on | drawings kept now open as they were, and there is one block |
| A register's edge and reset | parameters: `FALLING` and `ASYNC`, each 0 or 1 and shown as a choice by name. `EN` and `RST` stay pins that are used or not | which pins are connected says what it has; how it behaves is said in words |
| Latches | blocks of their own, `latch` and `sr_latch`, not an option of `reg` | they store on a level, not an edge, and are not to be had by accident |
| Three kinds of thing to place | primitives, which are built in and cannot be opened; library modules, drawn from primitives, which can; and Verilog blocks | says what can be looked into and what cannot |
| Library modules | kept with the tool as a project of drawn modules. Placing one copies it into the project, where it is the project's own from then on | a project stays whole in its folder, and does not change when the tool does |
| Divide | not a primitive; by import | it is large, slow as logic, and seldom what is wanted |
| What is not here | every block of ChipInventor's that is a whole component: UART, I2C, SPI, CAN, video, filters, sensors, RISC-V parts. Those are for `creda import` | they are designs, not parts of a library |

## The primitives

Every one has `WIDTH` unless it says otherwise, default 1. "New" is new in phase 5.

### Ports and constants

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| input, output, inout | | | a port of the module | have |
| `const` | `WIDTH`, `VALUE` | `Y` | a constant | have |

### Gates

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| `not` | `WIDTH` | `A`; `Y` | `$not` | have |
| `buf` | `WIDTH` | `A`; `Y` | `$buf` | new |
| `and`, `or`, `xor` | `WIDTH`, `INPUTS` | `A`, `B`, …; `Y` | a chain of `$and`, `$or` or `$xor` | have, with two inputs |
| `nand`, `nor`, `xnor` | `WIDTH`, `INPUTS` | `A`, `B`, …; `Y` | the same, and `$not` | new |
| `tristate` | `WIDTH` | `A`, `EN`; `Y` | `$tribuf` | new |

### Reduce

| Block | Pins | Lowers to | |
| --- | --- | --- | --- |
| `reduce_and`, `reduce_or` | `A`; `Y` of one bit | `$reduce_and`, `$reduce_or` | have |
| `reduce_xor` | the same | `$reduce_xor`: the parity | new |

### Arithmetic

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| `add`, `sub` | `WIDTH` | `A`, `B`; `Y` | `$add`, `$sub` | have |
| `add` with carry | `WIDTH`, `CARRY` 0 or 1 | and `CIN`; and `COUT` | `$add` one bit wider, and a tap | new option |
| `neg` | `WIDTH` | `A`; `Y` | `$neg` | new |
| `mul` | `WIDTH`, `SIGNED` | `A`, `B`; `Y` of `2 * WIDTH` | `$mul` | new |
| `shl`, `shr` | `WIDTH`, `SIGNED` for `shr` | `A`, `B` the amount, `clog2(WIDTH)` wide; `Y` | `$shl`, `$shr`, `$sshr` | new |

### Compare

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| `eq` | `WIDTH` | `A`, `B`; `Y` of one bit | `$eq` | have |
| `lt` | `WIDTH`, `SIGNED` | the same | `$lt` | have |
| `ne`, `le` | as `eq` and `lt` | the same | `$ne`, `$le` | new |

Greater is less with its inputs changed over; a preset places `lt` so.

### Select

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| `mux` | `WIDTH`, `INPUTS` 2 to 16 | `A`, `B`, …, `S` of `clog2(INPUTS)` bits; `Y` | `$mux` for two, `$bmux` for more | `mux2` have |
| `decoder` | `OUTPUTS` 2 to 16 | `A` of `clog2(OUTPUTS)` bits, `EN` optional; `Y0`, `Y1`, … of one bit | `$demux` | new |
| `encoder` | `INPUTS` 2 to 16 | `A`, `B`, … of one bit; `Y`, and `ANY` | priority, from compare and select cells | new |

A demux of a bus is a decoder and gates; a preset is not offered until it is asked for.

### Storage

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| `reg` | `WIDTH`, `RESET_VALUE`, `FALLING`, `ASYNC` | `CLK`, `D`, `EN` optional, `RST` optional; `Q` | one of `$dff`, `$dffe`, `$sdff`, `$sdffe`, `$adff`, `$adffe` | have, rising and reset on the clock only |
| `latch` | `WIDTH` | `D`, `EN`; `Q` | `$dlatch` | new |
| `sr_latch` | `WIDTH` | `S`, `R`; `Q` | `$sr` | new |
| `ram` | `WIDTH`, `ADDR_WIDTH`, `READ` at once or on the clock, `INIT` a file of hex words | `CLK`, `WE`, `WADDR`, `WDATA`, `RADDR`, and `RADDR2` optional; `RDATA`, `RDATA2` | `$mem_v2` with one write port and one read port or two | new |
| `rom` | `WIDTH`, `ADDR_WIDTH`, `INIT` | `ADDR`; `DATA` | `$mem_v2` with no write port | new |

### Bus

| Block | Parameters | Pins | Lowers to | |
| --- | --- | --- | --- | --- |
| tap (`slice`) | `IN_WIDTH`, `OFFSET`, `WIDTH` | `A`; `Y` | `$slice` | have |
| `join` | `INPUTS` 2 to 8, a width for each | the upper bits at the top; `Y` | `$concat` | have, with two |
| `extend` | `IN_WIDTH`, `WIDTH`, `SIGNED` | `A`; `Y` | `$pos`, which pads with zeros or with the sign | new |

That is 15 blocks now and 33 after, of which 6 are the same block with more to it.

## The modules that come with the tool

Drawn from the primitives, kept with the tool, placed from the palette under their own group. Each can be gone into; placing one puts a copy in the project.

| Module | Parameters | What it is |
| --- | --- | --- |
| `counter` | `WIDTH` | up, with enable and reset on the clock: the sample counter |
| `counter_updown` | `WIDTH` | with a direction and a load |
| `counter_mod` | `WIDTH`, `LIMIT` | counts to a limit and starts again, with a pulse when it does: the heart of every clock divider |
| `clock_divider` | `WIDTH`, `LIMIT` | an enable one cycle in so many, from `counter_mod` |
| `shift_register` | `WIDTH`, and which end | serial in, all bits out, on enable |
| `edge` | | a pulse of one cycle on a rising edge of its input |
| `sync` | | two registers in a row, for a signal from outside the clock |
| `debounce` | `WIDTH` of its count | an input that has held for so many cycles |
| `t_ff`, `jk_ff`, `sr_ff` | | the flip-flops of the textbooks, from `reg` and gates |
| `full_adder` | | one bit, with carry in and out, drawn from gates |
| `seven_segment` | | a hex digit to seven lamps, from a `rom` |
| `bcd_counter` | | a decade, with a carry |
| `register_file` | `WIDTH`, `ADDR_WIDTH` | two read ports and one write, from `ram` |

## On the sheet while simulating

| Block | What it does |
| --- | --- |
| `switch`, `button` | drives a net of one bit: a switch stays, a button is 1 while held |
| `clock` | a clock of a period, as an input of the top made a clock is now |
| `lamp` | shows a bit: lit, dark, or unknown |
| `hex_display` | shows 4 bits as a digit |

Whether each is a block of its own or a port of the top drawn another way is one of the questions for L0. Either way they are of the top module only, and a design with them still has plain ports in its Verilog.

## The ALU

One block, as the system plan describes it: `A`, `B` and an operation in; the result and four flags out, zero, negative, carry and overflow. The operations are those of RV32I, each to be had or left out on the instance. It lowers to the arithmetic and logic cells and a one-hot select, and has a fast model as well. The two are held to each other by a test for every operation and width, and the waveform shows the operation by name.

This is the first block with a fast model beside its cells, and the first with names for values. Both are built here for the ALU alone, and made general only when a second block wants them.

## Design

### Pins from parameters

A block's pins are now a list. They become what a rule gives for the instance's parameters: a block says, for `INPUTS` of n, which pins there are. The symbol is made from that, so it grows down its left side. Everything that asks a block for its pins asks with the instance's parameters: drawing, the pin under the pointer, wiring, lowering, and the properties.

Changing such a parameter is a command like any other. If pins would go that are connected, it is refused with which. If pins are added, wires already drawn are where they were, since the pins there were keep their places.

### Lowering a gate of several inputs

A chain of two-input cells, the first two inputs into the first. For a `nand`, `nor` or `xnor`, a `$not` after the last. The cells are named under the instance, so a waveform of the flat netlist can still be read.

### A memory's contents

A file of hex words, one to a line, kept in the project beside the modules and named by the instance. The page reads it with the project's other files. A file that is not there is a memory that powers up as the simulation's power-up says.

### The library project

A project like any other, kept in the repository, checked by `creda check` and against Verilog like `tests/projects`, and built into the page. The palette lists its modules; placing one copies its module, and any it holds, into the project under its name, or uses the one there if the project has it already.

### The palette

Groups in place of one list, each folded or open: Ports, Gates, Reduce, Arithmetic, Compare, Select, Storage, Bus, On the sheet, Library, and the project's own Modules. A box at the top finds a block by any part of its name or of what it says of itself, so `nand3` and "parity" both find something.

## Crates

| Crate | Gains |
| --- | --- |
| `creda_schem` | pins from parameters; the new blocks and their lowering; the commands for a parameter that changes pins; groups and presets; the memory's file |
| `creda_live` | the blocks on the sheet as stimulus and display; names for an ALU's operations |
| `creda_sim` | the ALU's fast model, if it is worth having: measured before it is kept |
| `creda_web` | the library project built in; placing from it; the palette in groups |
| `web` | the palette folded, with its search; lamps and switches drawn and pressed |
| `xtask` | conformance of every primitive against Verilog; the library project's checks |

## Milestones

Each ends in a check that either passes or does not.

**L0. Questions.** The five above answered here. A test design in Verilog that uses one of everything in the tables, with its reference.
*Done when* the answers are in this document, and the reference builds.

**L1. Pins from parameters, and the gates.** `INPUTS` on `and`, `or`, `xor`; `nand`, `nor`, `xnor`, `buf`; presets; the palette in groups with its search.
*Done when* native tests place a `nand` of two, make it three and five and back, with wires on it, and are refused where a connected pin would go; goldens of each gate at 2, 3 and 8 inputs match; each gate at each count and several widths matches Verilog under Icarus on random inputs; and files kept before this read and write unchanged.

**L2. Arithmetic, compare and bus.** `neg`, `mul`, `shl`, `shr`, carry on `add`, `ne`, `le`, `reduce_xor`, `extend`, `join` of several.
*Done when* each matches Verilog under Icarus at several widths, signed and not where it has the choice; and a join of four in a browser carries the four in the order drawn.

**L3. Select.** `mux` with `INPUTS`, `decoder`, `encoder`.
*Done when* each matches Verilog at every count from 2 to 16; and a drawing with a `mux2` kept from phase 4 opens, simulates and saves as it was.

**L4. Storage.** `FALLING` and `ASYNC` on `reg`; `latch`, `sr_latch`, `tristate`; `ram` and `rom` with their files.
*Done when* each kind of register and latch matches Verilog, with reset at once checked between clock edges; a `ram` is written and read through both read ports in one cycle in a browser, with its contents from a file kept in the project through a save and a reopen; and two `tristate` on one net carry whichever is enabled.

**L5. The library project.** The thirteen modules above, drawn, each against Verilog. Placing from it.
*Done when* every one matches its Verilog on every port; a browser test places `clock_divider`, which brings `counter_mod` with it, goes into it, changes its copy, and sees the tool's own unchanged in another project.

**L6. On the sheet.** Switch, button, clock, lamp, hex display.
*Done when* a browser test flips a switch and reads the lamp from its pixels on the next frame; holds a button; and sees a design with them write plain ports to its files.

**L7. The ALU.** The block, its flags, its fast model if kept, names in the waveform.
*Done when* its cells match Verilog for every operation at 8, 16 and 32 bits; the fast model matches the cells on random inputs; and the waveform row of its operation reads `ADD`, `SUB`.

**L8. End to end.** A design of a few dozen blocks from across the library, drawn in a browser, against Icarus. The ChipInventor table below filled in and each line of it held by a test.
*Done when* exit criteria 9, 10 and 11 hold.

L1 comes first: everything with `INPUTS` rests on it. L2, L3 and L4 follow in any order. L5 needs L4. L6 and L7 need nothing but L1.

| Milestone | Status |
| --- | --- |
| L0 | done Nov 28, 2026 |
| L1 | done Nov 28, 2026 |
| L2 | done Nov 28, 2026 |
| L3 | done Nov 28, 2026 |
| L4 | done Nov 28, 2026 |
| L5 | done Nov 28, 2026 |
| L6 | done Nov 28, 2026 |
| L7 | done Nov 28, 2026 |
| L8 | not started |

## ChipInventor's blocks, and what does their work

From `ChipInventor_Blocks.md`, the groups that are parts and not whole designs.

| Theirs | In CReda |
| --- | --- |
| CONSTANT, INPUT, OUTPUT, INOUT | `const` and the ports |
| Note | the note of a module, an instance or a net; a note placed on the sheet is not planned |
| BUS CONNECTION, bus_to_wires, wires_to_bus, concat_block, concatenate, wire_to_bus_7, wire_to_bus_10, bus_16_to_2x_bytes, bus_to_bus_4_5 | taps and `join` |
| onetotwo, onetotwo8, onetotwo16, onetofour, ONE_TO_TWO, ONE_TO_THREE | a wire to each: a net has as many ends as it needs |
| AND2b, and3b, OR2b, OR3b, XOR2b, XOR, NAND2b, NOR2b, inverterC, Buffer | the gates, with `INPUTS` |
| mux2, mux2_8, MUX2_32, mux_4to1, mux4x1, mux4_8, MUX4_32, mux48, mux8_1, mux16_8, selector | `mux` |
| demux2, demux2_1, demux2_8, demux4_8 | `decoder`, and gates for a bus |
| FullAdder, adder16signed, subtractor16signed, number_module16 | `full_adder`, `add`, `sub`, and `neg` with a `mux` |
| gain16signed | `mul` |
| div16signed | by import |
| saturation16 | drawn, from compares and a `mux`; not a block |
| equal, equal_8Bit, greater16signed | `eq`, `lt` |
| sign_extend, extend8to16unsigned, extend_8_to_16 | `extend` |
| D_FLIP_FLOP, FALLING EDGE D FLIP-FLOP, register, data_register, save16 | `reg` |
| T_FLIP_FLOP, JK_FLIP_FLOP, SR_FLIP_FLOP, t_ff_falling_edge_reset_high | `t_ff`, `jk_ff`, `sr_ff` |
| bidir_buffer | `tristate` |
| up_counter, counter12, cont16, counter_6bits, counterM, pulse_count4 and its kin | `counter`, `counter_mod` |
| counterbcd, DecadeCounter | `bcd_counter` |
| clock_div, clock_divider, generic_clock_divider, clock_divisor_adjustable, div2, one_hz_clock and the other fixed rates | `clock_divider` with its `LIMIT` |
| synchronizer | `sync` |
| debouncer, button_stabilizer | `debounce` |
| pulse_gen, pulso_unico | `edge` |
| shift_register_LSB_posedge and the three like it | `shift_register`, with `FALLING` on its registers |
| bcd_to_7_segments_CC, bcd2ssgd | `seven_segment` |
| blockram, imem, RISCV_IMEM, RISCV_DMEM | `ram`, `rom` |
| REGISTER_FILE, RISCV_REGISTER_UNIT | `register_file` |
| ALU, ALU_8Bit, RISCV_ALU | the ALU |
| pll_24MHz and the other PLLs | nothing: not logic, and not simulated here |
| Everything in Interfaces, Sensors, Communication and Display, and the rest of Custom | `creda import`, where the Verilog is to be had |

## Risks

| Risk | What limits it |
| --- | --- |
| Pins from parameters reach into everything that asks for a block's pins | asked at L0; done at L1 for the gates alone, on which every later block rests |
| A parameter changed leaves wires on pins that are gone | refused while they are connected; a test for each block that has such a parameter |
| 33 primitives is a long palette | groups that fold, and a search |
| Library modules in a project drift from the tool's | meant: a project owns its copy. `creda check` can say which differ, if that is wanted |
| A memory's file is one more thing for a project to lose | it is listed with the project's files, checked by `creda check`, and a missing one is said, not guessed |
| The ALU's fast model is a second thing to keep right | measured first; kept only if it is faster by enough to matter, and then held to the cells by a test |
| Old drawings | the two-input gates read and write as they did, and `mux2` reads as `mux`; a test opens every project kept now |

## Not in phase 5

- The state machine drawn as a diagram: phase 5b.
- Divide, and the whole components of ChipInventor's list: by import.
- A note placed on the sheet.
- Delays on gates in the page: the event engine has them, and the page does not show them yet.
- Bundles, and joining by label.
- Auto routing: phase 6. Verilog out, and Yosys in the browser: phase 7.
