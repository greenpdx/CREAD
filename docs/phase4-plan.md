# CReda Phase 4 Plan: Hierarchy

Agreed Nov 27, 2026. H0 to H8 are done: phase 4 is complete. H7, Verilog blocks, was done last, on Nov 28.

## Outcome

A design is built of blocks that are themselves drawn. A block is made from logic already on the sheet, or drawn first and then placed. It is entered and left, and while a simulation is open the values inside the instance entered are on its wires. One block serves at several widths. A bus is tapped by a range of its bits. A component written in Verilog is brought in from the command line and placed like any other block.

Phase 4 is done when all of these hold:

1. A module is renamed, and every instance of it, its file and the project's top follow. Its ports are put in another order, and the symbol's pins follow on every sheet it is placed on.
2. An instance of a module is entered from the sheet and left again, with the way back shown as a path. An edit made inside is an edit to the module, and shows in every instance of it.
3. With a simulation open, the wires inside an entered instance carry that instance's values, and two instances of one module show different values.
4. A module with a `WIDTH` parameter is placed at two widths in one design. Entered through each, its buses show that instance's width, and it simulates right at both.
5. A probe is put on a net inside an instance. Its row is named by its path, shows the whole run, and is saved with the project and found again on reopening.
6. A selection of blocks and wires is made into a block: a new module holds them, the nets that crossed the edge are its ports, an instance stands where they were, and the circuit is the same before and after, checked by simulation. One undo takes it all back.
7. A range of a bus is tapped, as `data[7:4]`, by a tool, and several wires are joined into a bus, with widths checked on every connection.
8. A design of three levels with a parameterised module, drawn in the browser both bottom up and by making blocks, matches its Verilog under Icarus on every port at every instant, and the values inside match the reference's signals of the same paths.
9. Entering and leaving an instance of a large design takes less than a frame's worth of work that can be seen; measured and recorded, with the cost in speed and memory of recording every level.
10. A synthesizable Verilog module is brought into a project by `creda import`, is in the palette with its ports as pins, is placed and wired in the browser, and the design simulates as the same design does under Icarus with the original Verilog.
11. `cargo xtask ci` runs a browser test of all of the above.

## What phase 4 starts from

| Already there | Where |
| --- | --- |
| A project of several modules, one file each; a module list in the page; add, remove, show, set the top | phase 2, N6 |
| A module placed as a part: its pins are the module's ports, its parameters the module's | phase 2, N6 |
| Parameters on a module, widths as expressions over them, values set on an instance | the model, `SetModuleParams` |
| Lowering once for each set of parameter values, as `inverter` and `inverter#(W=4)`; elaboration to a flat netlist with names by path | phase 2, phase 1 |
| A module changed under its instances shown as problems: a port gone, a module gone | phase 2, N6 |
| `slice` and `join` blocks, which are what a tap and a joiner lower to | the starter library |
| A session, history, probes, waveform and cross-probing, of the top module only | phase 3 |
| A reader of Yosys JSON netlists, and the pinned Yosys pass script; every test design goes through them | phase 1 |
| Undo, within one module | phase 2 |

What is missing is everything that crosses from one module to another: going in and out, values and probes below the top, one edit that touches two modules, and renaming.

## To confirm first

Answered at H0 by reading the code and by small trials, and written into this document.

| Question | Why it matters |
| --- | --- |
| Does the flat netlist keep a name for every net of every instance, at every level, for every set of parameter values? Where a child's port and a parent's net are one signal, does it have both names? | the map from a wire seen through an instance to its value |
| What does undo need to take back one step that changed two modules, and made or removed one? | make block, and rename |
| What does the scene need to draw a module as one instance of it: widths worked out with that instance's parameters, and a module's own defaults when it is opened from the list | exit criterion 4 |
| What a double click on an instance does now, and what keys are free | how an instance is entered |
| How much history a design of some thousands of signals at all levels makes, against the cap | whether everything can be recorded, as at the top now |
| Can lowering put the cells of a Yosys netlist in place of an instance, as it puts one cell for a starter block? What of the netlist's own names, memories and initial values? | Verilog blocks |

## Confirmed at H0

### The design to test on

`tests/designs/levels` is three levels in Verilog: `levels` holds two `acc`, and each `acc` holds a `step`. `acc` and `step` take a width `W`, and are used at 8 bits (the instance `big`) and at 4 (`little`), so the two instances of each differ inside and carry different values. `tests/projects/levels` is the same design as a project written by hand, three modules, every connection drawn.

| Check | Result |
| --- | --- |
| The Verilog and its Yosys netlist under Icarus print what `expect.log` has | yes |
| `creda compare` of the project against the reference, power-up X and zero, both engines | match: 38 signals at 29 instants |
| The project with its tap moved to the wrong four bits | refused at the first instant it matters, naming `little.calc.b` |

The 38 are every port and net of every instance at all three levels, not the top's ten alone: the reference names them by the same paths.

Found on the way: `creda power-up` wrote Verilog that did not parse when an instance had a name that is a word of Verilog's own (`small` was the first name tried for `little`). Such names are now escaped.

### The questions

| Question | Answer | What it means for the plan |
| --- | --- | --- |
| Does the flat netlist name every net of every instance, at every level and width? | Yes. Elaboration names each as the names of the instances from the top, joined by dots, then its own: `big.calc.sum`. A test (`creda_schem/tests/levels.rs`) works the names and widths out from the drawing by that rule and finds each one once in the netlist, public and of that width, with nothing public left over, for all three test projects | The map is made by rule, as planned. It goes by instance *names*, so a name may not have a dot in it; H1 refuses one. In the files a path is still of IDs, which do not change on a rename |
| Is a child's port the same signal as the net it is on in the parent? | Yes: `wide`, `big.q` and `big.calc.a` are the same bits. The 38 names of `levels` are 18 signals | The history is kept by signal, not by name, or it would hold most things two or three times. A probe names a path; several paths may share one track |
| What does undo need to take back a step across two modules? | More than it has. Each module has its own list of steps, in its own editor, and the editors are held by the page's `Project` in `creda_web`. Adding or removing a module and setting the top cannot be undone at all | H1 moves the set of modules being edited into `creda_schem`, with one list for the project: each entry says which modules it touched, and a module made or removed is part of an entry |
| What does the scene need to draw a module as an instance? | One thing: it asks the module for its default parameters in one place, to tell a bus from a wire. The properties panel works widths out the same way | H3 gives the scene and the panel the instance's values in place of the defaults |
| What does a double click do now, and which keys are free? | A double click with the Select tool adds a bend to the wire under it, and on anything else says there is no wire there. Enter is used only while a wire is being drawn. `U` is free | As decided: a double click on an instance of a module enters it, on a wire it still bends; Enter with an instance selected enters; `U` leaves |
| How much history do all levels make? | By signal, not much more than the top makes now, since most names below the top are signals the level above already has. What decides it is the design's size. From the reference waveform of PicoRV32 running its benchmark: about 530 bytes a cycle for its 559 named signals, so the cap of 256 MB holds about 480,000 cycles | Record everything, as decided. A design the size of a small processor keeps its last half million cycles; the measurement on a generated hierarchy stays at H8 |
| Can lowering put a Yosys netlist in place of an instance? | Yes, and with little new. The reader of Yosys JSON gives the same bit level form that lowering a drawing gives, with ports in their declared order, memories and initial values among what it carries; that is how every design of `tests/designs` reaches the simulator. A Verilog block is its modules added to the design, and an instance whose kind is its top | H7 is the command, the two files, the part and its symbol, and the check that the two files agree. Yosys's own names for modules with parameters (`$paramod...`) stay inside the block and are not shown |

## Steps across modules at H1

### The workspace

The modules being edited, each in its editor, are now held in `creda_schem` (`Workspace`), not in the page's wrapper, with one list of what has been done across all of them. Everything about it is tested natively.

| What | How it is now |
| --- | --- |
| Undo and redo | the project's. Ctrl+Z takes back the last step whichever module it was in, shows that module, and says so when it was not the one on screen. It was each module's own |
| Adding and removing a module, changing the top | steps like any other, and undone like any other. A module brought back by undo has what was in it, and its own earlier steps |
| Renaming a module | one step: the module's name, the `of` of every instance of it in every other module, the name it is kept under and so its file, and the top if it is the top. In the page it is the first of a module's properties, shown when nothing is selected |
| A name that cannot be | refused with why, and nothing changes: taken, a block of the library, not letters digits and `_` |
| Every sheet that holds a module | is drawn from it as it is after every step, not only when it is next shown |

### The interface of a module

| What | How |
| --- | --- |
| The order of the ports | a port's properties have its place among the ports, from 1; setting it moves the port. The order of the ports is the order of the pins down each side of the symbol, and the order in the file |
| The side of a pin | a port's properties have a side: auto, left or right. Auto is by direction, inputs left and the rest right, as before |
| On the sheets that hold the module | the pins move. A wire that no longer meets its pin is listed among that sheet's problems, as after any change to a module under its instances. No connection is lost: they are by name |
| In the file | `side: Left` or `side: Right` on the port's line, and nothing when it is auto. A project with one is format 3; without, it is written as before |

### What is refused

- **A module inside itself.** Placing one is refused, however far down the loop would close, and the refusal names the way round: "`leaf` cannot hold `main`: `main` holds `middle` holds `leaf`, which would then hold itself". Such modules are not in the palette of the module they cannot go in. An instance already in a file is still drawn.
- **A dot in a name** of a port, net or instance, since a dot is what joins the names of a path.

### Checks

| What | Result |
| --- | --- |
| `acc` of `levels`, which is used twice, renamed | its file under the new name; two lines of `levels` change and nothing else; the same circuit. One undo: every file as it was. Redo: renamed again |
| The top renamed | still the top, still on screen; undone, as it was |
| Seven steps in three modules and across them, then undone one by one and redone | at each point every file is what it was at that point; each undo shows the module it changed; a new step forgets what was undone |
| `sub` made the first port of `acc` | the first pin on the left of both instances on the sheet of `levels`, the others each one down; that sheet lists what no longer meets; undone, it is whole |
| `zero` put on the left | last on the left; the file has `side: Left`, reads back the same, and the project is format 3; set to auto, format 1 again |
| `main` placed in `leaf`, which `middle` holds, which `main` holds | refused, with the way round; so is each on the way, and `leaf` in itself. With the instance that made the way undone, it is allowed |
| In the page's wrapper: a module renamed from its properties | the files to remove and to write are the right ones; a taken name is refused and the status says why; Ctrl+Z leaves nothing unsaved |
| Random edits, undone exactly | now with ports moved, put on sides, and the module renamed among them |

Deliberate breaks: 20. 19 were caught. The one that was not took away a part of renaming that turned out to do nothing: steps kept under a module's old name were being rewritten to the new, but undo goes back through the steps in order, so a step is never looked at while the name it was made under is not the module's name. That code is gone.

### Left for later

- The page has no browser test of renaming or of a port's place and side yet; they are in the test of H3.
- A wire left off its pin by a moved port is not redrawn. Routing is phase 6.
- Undo across modules moves the screen to the module changed. Whether that is wanted every time is to be seen in use.

## Every level at H2

### The session

A session has every port and net of the top module and of every instance below it. Each has the IDs of the instances on the way to it, and a name by that way: `big.calc.sum`. They are in the order of the drawing: the top's, then each instance with what is inside it.

| Asked of a session | Answer |
| --- | --- |
| The signals of one level | by the path of instance IDs to it; the empty path is the top |
| One signal by its key | the path's IDs and its own joined by `/`: `u_big/u_calc/n_sum`. For the top's own it is the ID alone, as before |
| Its value now, its value at a time, a window of its history | as before, for any of them |

### One history for the same bits

A port of an instance is the same bits as the net it is on outside. Such signals share a track: one place that is looked at after each instant, and one history. `levels` has 38 names and 18 tracks: the top's `wide`, `big.q` and `big.calc.a` are one, the clock is one at all three levels. So recording every level costs what the design costs, not what its names would.

The quick look at a signal, from P7 of phase 3, is by track. Speed is as it was: 6.7 million cycles a second on the counter.

### Files

- `creda play --vcd` writes a scope for each instance inside the scope of what holds it, as Icarus does. A project with no instances of modules writes the bytes it wrote before.
- `creda same --inside` compares, besides the top's ports, every port and net of every instance that the reference names by the same path.
- The check of a project in `cargo xtask ci` now plays its bench to a file and compares it so, where there is a reference.

### Checks

| What | Result |
| --- | --- |
| `levels` played from its bench, exported, against Icarus | the same on all 38 signals at 29 instants, powered up as X and as zero |
| From the command line, `creda same --inside` on the same | 7 ports and 31 signals inside |
| One value of `big.calc.sum` changed in the file | refused, naming it and the time; without `--inside` it is not seen |
| The order of the signals, a level by its path, a signal by its key | as the tables above say; a path that does not start at the top finds nothing |
| The two `step`s | 8 bits wide and 4; different values at the same time; unknown before the first clock |
| What shares a track | the six groups named in the test, and nothing else with them; 18 tracks for 38 names |

Deliberate breaks: 7, all caught.

### Left for later

- The page still shows values and probes of the top only. H3 and H4.
- `creda play` prints the final value of every signal at every level, which for a large design is long.

## In and out at H3

### Going in, and back

| To do this | Do this |
| --- | --- |
| Go into an instance of a module | double click it; or select it and press Enter; or press its name in the tree of instances, at the left |
| Go up one | `U`; the instance that was left is then what is selected |
| Go anywhere on the way | press its name in the path above the sheet |
| See a module as one of its instances | open it by its name; if the design has several instances of it, the ways in are offered above the sheet |

The path is shown above the sheet whenever what is on it is not the top: `levels › big › calc`, each a button. It lies over the top of the canvas, which is the size it was.

A double click on a wire still adds or removes a bend, and on a block of the library does nothing: there is nothing inside one.

### What an instance is to the page

What is on the sheet is a module, looked at as an instance: the IDs of the instances from the top down to it. That decides two things.

- **Widths.** A width written in terms of the module's parameters is worked out with the values that instance gives them. A wire that is a bus through one instance may be a single wire through another. The properties of a port or net show the width as it is written, which is the module's, and under it the width here.
- **Values.** While simulating, the wires carry the values of that instance. The inputs and outputs in the panel are the top module's whatever is on the sheet, and the panel says whose values the wires show.

A module opened by its name is looked at as the top, if it is the top; as its one instance, if the design has one only; and otherwise as none, with its default parameters and no values. The panel says why there are none.

An edit made inside is an edit to the module, so to every instance of it. It restarts a run or not by the rule of phase 3, and the sheet stays where it was.

A press on an input port changes it only at the top. Inside an instance an input is whatever is connected to it outside.

### How the values get there

The worker is told which level is on the sheet, by its path, and from then on its state has the values of that level, with the path so that the page can tell an answer that is for a level it has since left. Telling it does not end a run. The cursor of the waveform, moved into the past, shows the level on the sheet as it was then.

### Also here

- `?project=levels` after the address opens the design of three levels, which is kept with the application as the counter is.

### Checks

Natively (`creda_schem/tests/workspace.rs`, and the tests of `creda_web`):

| What | Result |
| --- | --- |
| Into `big`, into the `step` inside it, and up twice | the module and the path at each point; what was left is selected; the top is not left |
| Straight to a path; a path to nowhere | there; refused, and nothing changes |
| A block of the library entered | refused: "there is nothing inside it to show" |
| `next` of `acc`, through `big` and through `little` | width `W` both times; 8 here, 4 there; and so on down into each `step` |
| `little` given a width of one | nothing in it is drawn as a bus; through `big` it is drawn as before |
| `acc` opened by its name | no instance, no path, the default width, and the two ways in; with one instance taken away, it is the one that is left |
| A net renamed through `big` | renamed through `little`; undone from there, undone here, and the way in kept |
| `U`, Enter, and a double click on an instance, a block, a wire and nothing | in and out as the table above says |
| The worker's state looking at the top, at each `acc`, at a `step`, and at nowhere | the IDs of that level with its values: `q` is 0x5f in one and 0xf in the other; the past likewise; nowhere has none |
| A press on `rst` at the top, and on the `rst` of an instance | the first is an input pressed; the second is not |

In a browser (`web/tests/levels.mjs`, run by `cargo xtask ci`):

| What | Result |
| --- | --- |
| `step` renamed from its properties; a taken name; Ctrl+Z | the list of modules follows; refused with why; every name as it was and nothing unsaved |
| `sub` made the first port of `acc`; Ctrl+Z | the sheet of `levels` lists what no longer meets; undone, it shows `acc` and says so, and the sheet above is whole |
| With 0x30 in the wide register and nothing in the narrow: into `big`, out by the path, into `little` | the wire `any` is bright in one and dim in the other, read from its pixels; `next` is 8 bits here and 4 there |
| Down again into the `step` of `little`; `U`; Enter | the path has three steps; up one with the step selected; in again |
| The net `any` renamed inside `little` | the run starts again and the sheet is still inside `little`; through `big`, by the tree, it has the new name; undone, the old |
| `acc` opened by its name from another module | no instance: plain wires, the panel says why, the two ways in; through one, its values are back |
| A run at 100 cycles a second, watched from inside `big`, then from inside `little` | the run goes on across the move, and each shows its own |

Deliberate breaks: 18, all caught: 17 by the native tests, and one in the worker, which no longer took the level it was told, by the browser test.

### Left for later

- A probe is still of the top module. `P` inside an instance puts a probe in that module's file, which shows only if it is the top. H4.
- The tree of instances does not fold. A design with hundreds of instances of modules is a long list.
- A module looked at as no instance is not simulated at all there; choosing a way in is one press, but the page could choose the first.
- Going in keeps the view the module had when it was last on screen, not one that follows the instance on the sheet above.

## Probes inside at H4

### Whose a probe is

A probe on a port or net inside an instance is the top module's. It is kept in the top module's file with the way to it, the IDs of the instances from the top:

```ron
Probe(id: "b_k3f9", of: "n_sum", radix: Hex, via: ["u_big", "u_calc"]),
```

So it is on that one instance. The same net through another instance of the module has no probe unless it is given one, and the module the net is in is not changed: its file has nothing of it. A probe of the top's own is written as it was, with no `via`.

| What | How |
| --- | --- |
| Putting one on, and taking it off | as at the top: select a wire or a port and press `P`, or set `probe` in its properties. Inside an instance it becomes a probe of the top with the way here |
| The mark on the net | drawn where the sheet is looked at as the instance the probe is on, and not through any other |
| A module looked at as no instance | cannot be probed inside, and says so: there is no one signal to mean |
| Its row | named by the way to it, `big.calc.sum`, in the order the probes were made, the top's own among them |
| The whole run | is there, as for any probe: every level is recorded whether or not it is looked at |

### The two views

- A press on a row's name goes to the instance its signal is in, if the sheet is not there already, and selects every wire of it.
- A wire or port selected marks its row if the probe is on this instance's. The same net through another instance marks nothing.

### When what it is on goes

- An instance deleted at the top takes the probes inside it with it, in the same step.
- Something deleted inside a module below, an instance or a net, may leave a probe of the top on nothing. After every step the top's probes are looked through, and any whose way or signal has gone are taken away as part of that step, though they are kept in another module. One undo brings back both.
- A project opened with such a probe in its file still opens. Its row is named by its key and marked as gone, and `creda check` reports it.

### The file

A project with a probe that has a way to it is format 3. One with only probes of the top's own is format 2 still, and one with none format 1, each written as it was before.

### Checks

Natively:

| What | Result |
| --- | --- |
| `P` on the sum inside the step inside `big` | one probe, in the top module, with the way to it; the files of `acc` and `step` are as they were; the row is `big.calc.sum`; a mark there and none through `little` |
| The same net through `little` given one of its own, written another way, and taken off | two rows, then one; a way of writing that is not one is refused |
| `p_clk` probed inside `big`, where the top has a port with that ID too | the top's own `clk` is not probed by it, can be probed besides, and the module has no problems |
| A module looked at as no instance | refused, with why |
| The file: one of the top's own; then one inside; then that taken off | format 2 and no `via`; format 3 with `via: ["u_small"]`, reading back the same and writing the same; format 2 again. Opened from its files, the same rows in the same order |
| A row pressed, for a signal two levels down, one down, and at the top | the sheet is there each time, with the wires of the signal selected and that row marked |
| The step inside `acc` deleted, with probes of the top on what is inside it through both instances | they go in the same step; one undo and the project is as it was; redo, gone again |
| `little` deleted at the top | the probes inside it go; undone, back |
| A window of the history asked for by key, at the top, two levels down through each instance, and by a key that leads nowhere | each of the first three with its width, its value at the cursor and all of its columns; none for the last |
| In the page's wrapper: `probe` set from the properties of a wire inside `big` | the probe is on the net, as `u_big/n_next`; `creda.toml` says format 3; through `little` it shows none; taken off, format 1 |

In a browser, added to `web/tests/levels.mjs`:

| What | Result |
| --- | --- |
| After a run of some hundreds of cycles, `P` on the sum inside the step inside `big` | a row `big.calc.sum`; with the cursor at time 30 it reads 0x20: the run from before the probe is there |
| A probe on `wide` at the top too | two rows in the order made |
| A press on the first row's name; on the second | the sheet is the step inside `big` with the wire of the sum selected, and that row marked; then the top |
| The sum through `little` selected | no probe, no row marked |
| Saved as a zip and opened again | the same two rows in the same order, and the probe is on the sum inside `big` |

Deliberate breaks: 22. 18 were caught at first.

- Three were in the commands themselves: a net of the top's own counted as probed because something inside with the same ID was; a way that starts at no instance accepted; an instance removed with probes still inside it. A test now holds each.
- One changed the order in which the two parts of a pruning step are undone. Either order gives the same result, since putting a probe back asks only that the first instance on its way is there, and that is in the top.

### Left for later

- The names of rows are in a gutter 130 pixels wide. A long way to a signal is cut off.
- A probe is on one instance. There is no way to say "this net, in every instance".
- A probe whose signal has gone in a file opened from outside is shown as gone but not offered for removal other than by its row.
- When the top is changed to another module, the probes of the old top stay in its file and are not shown.

## Make block at H5

### What it does

Select some blocks, and the properties offer "make a block named". Given a name, one step:

- a new module of that name holds the selected instances;
- an instance of it stands in the module they were in, where they were, and is what is then selected;
- the circuit is the same.

One undo takes all of it back: the new module, the module the selection was in, and the top's probes where they were moved.

### What the ports are

The nets say. For each port or net of the module that a selected pin is on:

| The net | Becomes |
| --- | --- |
| Only selected instances are on it, and it is not a port of the module | a net of the new module, with the ID and name it had |
| Something that stays is on it too, or it is a port of the module | a port of the new module, with its name and width: an output if a selected pin drives it, both ways if one of them is both ways, and an input otherwise |

Inputs come first among the ports, in the order of the drawing, then outputs. Nothing is asked but the name.

The new module has the parameters of the one it was made from, so every width and value means in it what it meant, and the instance gives each the value it has outside. A module with a `WIDTH` makes blocks with a `WIDTH`.

### The drawing

It follows as far as it plainly can, and what it cannot do it leaves for a hand, listed among the problems as anything not yet drawn is.

- **Inside.** The selected instances are where they were. Wires of nets that came whole come with them, and so do wires of a crossing net that ran from one selected pin to another. The ports are put down either side of them, inputs left and outputs right, and each is joined to a pin of its net by a wire with one bend, either way round, if that touches nothing it should not.
- **Outside.** The new instance goes where the top left of the selection was, or a little lower if something is in the way, or under everything. A wire that reached a selected pin is led to the pin that stands for it: as much of the wire as can be kept, and one bend from there. A wire that cannot be led is left out.
- Nothing is ever drawn that shows a connection the netlist does not have. That is checked for every wire added, and a wire that would is not added.

### Probes

A probe of the top on a net that went inside, or on something inside one of the selected instances, is led there: the new instance becomes a step on its way. That holds whether the block was made at the top or in a module below it, through every instance of that module. The rows keep their order. The run starts again, as it does for any change to the circuit.

### Checks

| What | Result |
| --- | --- |
| A block made of a random selection, 210 times: in the counter, the small ALU, each of the three modules of `levels`, a made grid of 12 gates and made registers | 195 made and 15 refused (nothing selected, or everything in a module with no ports). Every one made: the flat netlist is the same but for the block's name as a step in the names; the new module holds exactly what was selected; nothing is wrong between any drawing and its netlist that was not before; one undo and the project is as it was, and that was the only step; redo and it is as made |
| Of those, how many had every connection outside still drawn | 62. Before a wire was tried more than one way, 34 |
| The adder and constant of the counter | ports `q` in and `next` out, both `WIDTH` wide; the net `one` inside; the instance given `WIDTH`; nothing left undrawn outside or inside; entered, the width is 8 |
| Nothing selected; a wire selected; a name taken, a block's name, not a name | refused with why, and nothing changes |
| Probes on a net that goes inside and one that stays, at the top | `one` becomes `incr.one`; `next` stays |
| A block made inside `acc`, of its step and register, with probes of the top through both instances | `big.calc.sum` becomes `big.core.calc.sum`, likewise through `little`, and `big.next`, which went inside, `big.core.next`; undone, they are where they were |
| In a browser (`web/tests/block.mjs`): the counter counts to five; its adder and constant are selected by press and Shift press and made a block; it counts to five; the block is gone into and left; Ctrl+Z | the same count; inside are the two and their wire, with nothing undrawn; after the undo there is one module and no file differs from what is kept |

Deliberate breaks: 18. 16 were caught at first, and a test now holds each of the other two.

- A wire of a crossing net that ran from one selected pin to another was left outside, on nothing. No test design had such a wire; a module written for the purpose has.
- A probe was led wherever a step of its way had the ID of a selected instance, whichever module that step was in. An instance has the ID its own module gives it, so one way may have the same ID twice; a design written so shows the difference.

### Left for later

- The other way, a block dissolved into the module that holds it, as planned.
- The new instance is put where the selection began, not turned or shaped to suit its wires. With many nets crossing, some are left to draw by hand.
- A crossing net keeps its name as the port's name. Two nets cannot have one name, so that is always free; but it may be a poor name for a port.
- The block gets all of the parent's parameters, used or not.

## Taps and joins at H6

### A tap

Select a wire or port of a bus, and its properties offer "tap bits". Give it `7:4`, or `3` for one bit, and one step puts down:

- a tap: a `slice` block that takes those bits, its input width the bus's own width as it is written, so that it follows a parameter;
- a new net on its output, named for the bus and the bits, `q_7_4`;
- a wire from the bus to it, and a short wire out of it to take on from.

The tap goes just below the bus, and further down where something is in the way, so a second tap of the same bus sits under the first. It is left selected. A range past the end of the bus is refused, with the widths: "bits 11 to 8 are past the end of `q`, which is 8 bits wide".

If the bus is made narrower afterwards, the tap is past its end and the project is not a circuit. The problems say which tap and how wide: "instance `tap1`: bits 7 to 4 are past the end of its input, which is 4 bits wide".

### A join

Select wires of two nets or more, and the properties offer "join into a bus named". Given a name, one step puts down a joiner with the nets on its inputs and a new net of that name on its output, as wide as they are together. A `join` block takes two, so three nets are joined by two of them, one after the other.

**The one highest on the sheet is the upper bits**, and so on down, as a bus is written. Each net is taken where its selected wire ends furthest right. The joiner goes to the right of them, level with the upper, with a wire to each of its inputs and a short one out; further along where something is in the way, and without its wires if nowhere is clear.

A width that is in terms of a parameter stays so: `WIDTH` and two single bits make a bus of `WIDTH + 1 + 1`.

### How they are drawn

Both are drawn small: a narrow body with what it does written in it, and no kind written under it.

| | Written in it | Its pins |
| --- | --- | --- |
| A tap | the bits it takes, `[7:4]` or `[3]`, worked out with the module's parameters as it is looked at | not named: one in, one out |
| A joiner | the bus it makes, `[7:0]` | the two that come in are named, `HIGH` above `LOW` |

They take the room on the grid that they took, so drawings that had a `slice` are as they were. The `join` block's two inputs changed places, the upper bits now at the top; nothing kept in the repository had one drawn.

### Checks

| What | Result |
| --- | --- |
| A module with two taps and a joiner, drawn | as kept in `tests/golden/taps.txt`; `[3]`, `[7:4]` with the high bits worked out from a parameter, and `[4:0]`; no kind under them; `HIGH` and `LOW` named and no other pin |
| The library's blocks, drawn | `tests/golden/blocks.txt` kept again for the two that changed |
| `tap bits` offered | for `q` and `next`, which are `WIDTH` wide; not for `clk` |
| `7:4` on the count | a `slice` with `IN_WIDTH=WIDTH`, `OFFSET=4`, `WIDTH=4`; a net `q_7_4` of 4 bits; two wires more; one thing unfinished, the end of the wire out; a circuit of five cells; one undo and the module is as it was |
| ` [0] `; then `7:4` again | one bit, below the first tap; another tap and a net `q_7_4_1` |
| `8`, `11:8`, `4:7`, `top`, nothing | each refused with why, and nothing changes |
| The bus made 4 bits wide under a tap of bits 7 to 4 | not a circuit, with the tap and the widths named |
| Two taps' wires selected and joined | the upper on the sheet is `HIGH`; a net of 8 bits; drawn, with only the end of the wire out unfinished; undone as one step |
| One net selected; a name that is not one; a name taken | not offered and refused; refused with why |
| `clk`, `next` and `rst` joined | two joiners, a bus between them, and a width that still has `WIDTH` in it and comes to 10 |
| In a browser (`web/tests/taps.mjs`): the count tapped as `3:0` and `7:4`, their wires joined as `swapped`, probes on all three, and the counter run to 0x25 | the rows read 5, 2 and 0x52: those bits, and joined the other way up. Six undos and the counter is as it was, with nothing unsaved |

Deliberate breaks: 19. 17 were caught at first, and a test now holds each of the other two.

- The nets to join were put in order by how far along the sheet they end, not how high. Every test had them end in one column. One now joins a wire that ends far right and high with one that ends near and low.
- A tap was put in the first row whatever was there. Two taps of one bus still came out apart, and so did a tap beside the counter's register, since a pin on another's pin or on a wire of another net is refused. A block with nothing of it where the tap's pins and wires go is not: a module written so, with a constant just under the bus, now holds a tap clear of everything placed.

### Left for later

- A tap's range is two numbers. A range in terms of a parameter, as `WIDTH-1:WIDTH-4`, can be had by editing the tap's own parameters, which the label then follows.
- Joining by label, and bundles, as planned.
- A joiner's wires are led one way only. Where that way is taken the joiner is put down without them.
- Which net is the upper bits is decided by where the wires are. It is shown on the joiner and in its properties, and changed by exchanging its two connections by hand.

## Verilog blocks at H7

Done after H8, so the design drawn twice at H8 has no Verilog leaf. The Verilog block has an end to end of its own here: imported, placed twice in a drawn module, and compared with Icarus running the original Verilog.

### Bringing Verilog in

```
creda import <project> <file.v>... [--top <module>] [--param NAME=value] [--as <name>]
```

Yosys reads the Verilog, with the passes every test design goes through, and two files are written into the project:

| File | What it is |
| --- | --- |
| `verilog/<name>.v` | the Verilog, as given; several files one after another |
| `verilog/<name>.json` | the netlist Yosys made of it, as Yosys wrote it, with a note put in of what it was made from: a hash of the Verilog, the module, and the parameters given |

The block is named for the Verilog's module unless `--as` names it. A parameter given with `--param` is fixed from then on; another value is another import under another name, and needs `--top` to say whose parameter it is. Importing again writes the same bytes, which `cargo xtask ci` holds it to.

Nothing is written unless the result is something the simulator runs:

| Given | Refused with |
| --- | --- |
| Verilog that Yosys does not take: a syntax error, a module that is not there | Yosys's own last lines |
| A cell the simulator has no model of, as `$display` in clocked code makes | the cell, where in the Verilog it is from, and that only synthesizable Verilog is accepted |
| A name that is a block of the library's, or a module's that is drawn | which, and to name it with `--as` |

The page never runs Yosys. It reads the netlist, with the reader every test design has come through since phase 1.

### What a Verilog block is in a project

A module, with ports and nothing drawn. So everything that takes a module as a part takes it: it is in the palette, placed and wired like any block, renamed like any module, with its two files following.

| | A Verilog block |
| --- | --- |
| Its pins | the ports of the Verilog's module, in the order declared, inputs left and outputs right |
| Its parameters | none to set: an instance that gives one is not a circuit, and the reason says they were fixed on import |
| Lowering | the modules of its netlist join the design as they are, once however often it is placed, each named under the block's name. Verilog of several modules, one inside another, is one block |
| Simulated | as what it is. Its ports are signals of the session by the way to them, with values and history; what is inside it is not shown |
| Shown or gone into | neither: there is no drawing. The list of modules marks it, and a press on it, or Enter on an instance of it, says so |
| As the top | refused: the top is a module that is drawn |
| In the files | its two files, byte for byte as they were read. A project with one is format 3 |

### When the Verilog changes

The netlist has a hash of the Verilog it was made from. If the Verilog kept beside it is another text, `creda check` fails and says to import again, and the page lists the same among its problems. The design still simulates, as the netlist it has. A block whose Verilog is missing simulates too, and is reported the same way.

### Checks

`tests/designs/vblock` is the Verilog: `store`, a memory with a width and an address width, written on the clock and read a cycle late; and `vblock`, which has two of them 8 bits wide, the second given every word inverted. `tests/projects/vblock` is `vblock` drawn by hand, with `store` imported as `creda import ... --top store --param W=8`.

| What | Result |
| --- | --- |
| The project against Icarus running the original Verilog | the same on 20 signals at 23 instants: the 7 ports, the inverted word, and the 6 ports of each memory. Powered up as X and as zero, on both engines |
| Read from its files (`creda_schem/tests/verilog.rs`) | six ports in order, 8 bits where the parameter makes them so; nothing else in the module; format 3 |
| Lowered | one module for the two instances; 13 cells. A parameter given to an instance, and a net of the wrong width on a pin, are each refused with why |
| The hash | unchanged for the files kept; changed by one word, by a line added, by the Verilog gone, and by a netlist with no note in it |
| Not a netlist; a block with the name of a drawn module | refused, naming the file |
| In the page's wrapper | every file as it was read, and nothing to save; marked in the list and in the palette; not shown, not gone into, not made the top, each with why; renamed, its files go under the new name and it is still a circuit |
| Simulated through the worker's own code | 0x16 written to word 1 of both and read back: 0x16 and 0xe9. Looking at the second block: its six ports, with the inverted word going in |
| `cargo xtask import`, in CI | the kept Verilog imported again writes the kept netlist; four that cannot be are refused and nothing is written; Verilog of two modules, one inside the other at two widths, comes in as one block and a module that places it is a circuit; Verilog changed after import fails `creda check` |
| In a browser (`web/tests/verilog.mjs`) | the kept design simulated: 0x16 and 0xe9. The block placed from the palette in a new module and wired to six ports by hand; simulated: 0xa7 written and read. Saved to a zip, opened in a page loaded afresh: three modules, nothing unsaved; simulated again |

Deliberate breaks: 23, of which 18 against the native tests and 5 against `cargo xtask import`. 22 were caught.

The one that was not took out of `creda import` the check that every cell has a model in the simulator. The Verilog with `$display` in it was refused all the same, a step earlier: flattening the netlist refuses a cell of a kind it does not know. The check is kept, as `creda check` has it, for a cell that is known and has no model; nothing in the tests is one.

### Found on the way

- Enter on an instance that cannot be gone into gave its reason only to tests: the page drew nothing, since the key was reported as not meant. It is now answered, and the reason shown.

### Left for later

- Yosys in the browser, so that the page can import, and give a block another parameter. Phase 7.
- The signals inside a Verilog block are simulated and not shown. A list of them to put probes on needs no drawing, and can come before phase 7.
- A Verilog block is read whole each time the project is opened. For a netlist of some megabytes that is noticeable; it is not measured here.
- Several Verilog files are kept as one, one after another, so the kept file is not any one of the files given.
- A block's ports are numbered as IDs. If the Verilog's ports are put in another order and it is imported again, an instance's connections are by name and follow; a probe on one of its ports is by ID and does not.

## End to end at H8

H7 was done after this, so the design drawn here has no imported Verilog block among its leaves. Exit criteria 8 and 9 are met here, and 10 at H7.

### Drawn in a browser, two ways

`web/tests/hier.mjs` draws the design of `tests/designs/levels` with the mouse and keyboard, twice, and saves each from the page. `cargo xtask ci` then checks each against Icarus Verilog as it checks any project: that it is written as creda writes, that it is a circuit, and that it matches the reference at both power-ups on both engines.

| | From the bottom up | Flat, then made into blocks |
| --- | --- | --- |
| How | `step` is drawn, then `acc` with a `step` placed in it, then `levels` with two of `acc`, one given `W` of 8 | everything is drawn in one module, 14 blocks and 30 wires. The six blocks of each accumulator are selected and made a block, and inside each of those the three of its step are made a block again. Instances and nets are then given the names the Verilog has |
| Modules | 3: `step` and `acc` each used twice, with a width | 5: `acc8`, `acc4`, `step8`, `step4`, and the top. A block is made of what is selected, so two selections are two modules |
| Against Icarus | the same on all 38 signals, every port and net of every instance, at 29 instants. CI fails if it is fewer than 38 | the same on 27 signals at 29 instants. The other 11 are ports of the made blocks, which take the names of the nets they were made from and not the names the Verilog's ports have: `big.wide` where the Verilog has `big.q`. Each is the same bits as a signal that was compared |
| Drawing left to finish | none | at the top, 3 nets are not wholly drawn and 4 wire ends are loose: the clock, the reset and `d` each ran to both groups, and what could not be led to the two new instances plainly is left for a hand. Inside the four blocks nothing is |

A drawing with its tap moved by two bits fails the comparison at the first instant it matters, naming `little.calc.b`.

### Every level recorded: what it costs

Natively, in release (`cargo run --release -p creda_live --example perf`), 10,000 cycles with every net changing every cycle:

| Design | Names | Histories | Cycles a second | History |
| --- | --- | --- | --- | --- |
| 2,000 blocks with registers, in one module | 2,001 | 2,001 | 19,400 | 95.4 MB |
| The same 2,000 blocks in three levels: 4 groups of 5 leaves of 100 | 2,030 | 2,001 | 20,100 | 95.4 MB |

Nothing. The 29 names more are the clock and one output at each of the 24 instances and the top, and each is the same bits as a name there already was, so it has no history of its own and is not looked at again. What a design costs to record is what changes in it, whatever the levels.

Against recording the top alone, the difference is the design: the top of the nested one has two signals. Keeping only those would lose the rule that a probe added later shows the whole run, to save what the flat design spends anyway.

### Going in and out

In a browser, the nested design (`?nested=4x5` after the address), simulating. 60 moves by the tree, a frame apart: down into a leaf, across to a leaf of another group, up to its group, up to the top.

| | Median | Longest |
| --- | --- | --- |
| From the press to the frame that shows the level | 15.8 ms | 16.2 ms |
| From the press to that level's values on its wires | 34.2 ms | 35.0 ms |
| Drawing a level | 0.31 ms | 1.87 ms |

The level is on the sheet at the next frame, and its values one frame after: the worker is asked when the level is shown, and its answer is drawn on the frame that follows. CI fails if the first is over 25 ms, the second over 100 ms, or a drawing over 8 ms.

### The exit criteria

| Criterion | Held by | State |
| --- | --- | --- |
| 1. A module renamed; ports reordered | H1, and `levels.mjs` | met |
| 2. An instance entered and left; an edit inside shows in every instance | H3 | met |
| 3. Two instances of one module show different values | H3, read from pixels | met |
| 4. One module at two widths, right at both | H0 against Icarus; H3 for the widths shown | met |
| 5. A probe inside an instance: named by path, the whole run, saved and found again | H4 | met |
| 6. A selection made a block: same circuit, one undo | H5: 195 random selections, and the counter in a browser | met |
| 7. A bus tapped by a range; wires joined; widths checked | H6 | met |
| 8. Three levels drawn in the browser both ways, against Icarus at every level | above | met: 38 of 38 from the bottom up; by blocks, 27 by name, the rest the same bits under other names |
| 9. Going in and out of a large design; the cost of recording every level | above | met |
| 10. A Verilog module imported, placed, and simulated as its Verilog does | H7: against Icarus, and placed and wired in a browser | met |
| 11. `cargo xtask ci` runs a browser test of all of the above | `levels.mjs`, `block.mjs`, `taps.mjs`, `hier.mjs`, `verilog.mjs` | met |

### Checks

- The made hierarchy is sound, drawn whole, and a circuit of 2,000 cells (`generate.rs`).
- Deliberate breaks: the page no longer asked for a level's values when the level changed, and `hier.mjs` failed on the time to values, 2,000 ms where 35 is usual. A drawing with a wrong tap failed the comparison with Icarus.

### Left for later

- Making a block of logic that many nets run past leaves the module it was in to tidy by hand, as the second drawing shows. Routing is phase 6.
- Two selections that are the same logic make two modules. Finding that a new block is one that exists already, with or without a parameter between them, is not attempted.
- A made block's ports have the names of the nets, which is right for the design it came from and may not be for a library.
- Frames were measured in a headless browser, as in phase 3.

## Decisions this plan makes

Each is a suggestion until the plan is agreed.

| Topic | Decision | Why |
| --- | --- | --- |
| What is entered | an instance, not a module: the sheet shown is the module, seen as that instance, by a path of instance IDs from the top | values and widths belong to an instance; the module alone has neither |
| A module opened from the list | shown with its default parameters and no values. If it is the top, or has one instance only, it is shown as that | there is no one instance to mean otherwise; the panel says so and lists the instances to enter through |
| Entering and leaving | double click on an instance of a module, or Enter with it selected, goes in. The path is shown above the sheet, each step a button; `U` goes up one | a double click is what the system plan asks; a starter block has nothing inside and does nothing |
| Editing inside | edits the module, so every instance. The path shows how many there are | one module, one drawing; a copy to change alone is made by duplicating the module |
| What is recorded | every port and net of every instance at every level, once for each signal however many names it has, under the same cap | a probe added later still shows the whole run, at any level; measured at H8, and if too much, levels are recorded on first being entered or probed |
| A probe below the top | kept in the top module's file, as the path of instance IDs and the port or net. It goes when an instance on its path goes | a probe is of a run, and a run is of the top; a probe in the child's file would mean every instance of it |
| File format | version 3 only for a project that has a probe with a way to it, a port with a side or a Verilog block; versions 1 and 2 still read and are still written where they are enough | as version 2 was done |
| The symbol | made from the ports: inputs left, outputs right, in the order of the ports. Order can be changed, and a port can be put on the other side. No drawing of symbols | what the system plan calls auto symbols, editable later |
| Make block | the selected instances and the wires among them move to a new module. A net with pins on both sides becomes a port, an input if it is driven from outside and an output if from inside; a port of the parent among them stays outside. The new instance is placed where the selection was, and wires to it are redrawn as straight as they can be | the nets say what the ports are; nothing is asked but a name |
| The other way, a block dissolved into its parent | not in phase 4; undo takes back a block just made | it needs wire routing to do well |
| Taps | a tap is the `slice` block drawn small, labelled with its range, put on a bus by a tool that asks the range. A joiner is the `join` block the same way, and "join selection" places one for the wires selected | nothing new to lower or simulate |
| Joining by label, and bundles | not in phase 4 | they change what a net is; they come with the full library or after |
| A Verilog block | `creda import <project> <file.v>... [--top <module>] [--param NAME=value] [--as <name>]` runs Yosys in the container with the pinned pass script and writes two files into the project: the Verilog as given, in `verilog/`, and beside it the netlist Yosys made of it, as JSON. The page reads the netlist; it never runs Yosys | Yosys in the browser is phase 7. Until then the project must carry what the browser needs, and the Verilog stays as the source |
| What a Verilog block is on the sheet | a part in the palette under the module's name, its pins the module's ports in their declared order, inputs left and outputs right. It cannot be entered or edited; its properties name the file it came from | the same symbol rule as a drawn module |
| Its parameters | fixed when it is imported. Another width is another import, under another name (`--as`) | one netlist is one set of values; choosing per instance needs Yosys at hand, which is phase 7 |
| Hierarchy inside the Verilog | flattened by Yosys into the one block | the pass script already does it |
| Values inside a Verilog block | its ports only, in phase 4. Its inner signals are simulated but not shown or probed | there is no drawing to show them on; a list of them to probe is small and can follow |
| The Verilog changed after import | the netlist records a hash of the Verilog; `creda check` and the page say when the two no longer agree, and `creda import` again brings it up to date | two files that must agree need something that notices when they do not |
| A module inside itself | refused when it is placed, at any depth, with the loop named | lowering would not end |

## Design

### Paths

A path is the list of instance IDs from the top module down to an instance. The editor holds the path being looked at as well as the module. The same module reached by two paths is one drawing with two sets of widths and values.

### The session

The session's map, now from each port and net of the top to a signal, becomes a map from a path and a port or net to a signal. It is built by walking the project as lowering does, so that the name of each net in the flat netlist is found by rule and not by search. A child's port is the same signal as the net it is on in the parent; both are in the map.

`creda play --vcd` writes a scope for each instance, as Icarus does, so the two can be compared level by level with `creda same`.

### The worker and the page

The page tells the worker which path it is looking at, and gets the values of that level each frame, as now for the top. The history holds all levels. A window is asked for by signal, whatever its level.

### Probes and the waveform

A row is named by its path, as `alu.adder.carry`. Selecting a row whose signal is on another level enters that instance and selects the wire. Selecting a wire marks its row only if the probe's path is the one being looked at.

### Verilog blocks

The project gains a third kind of thing to place, after starter blocks and drawn modules. Reading a project reads `verilog/*.json` with the reader phase 1 has, and each becomes a part: its name, its ports with their directions and widths. Lowering puts the netlist's cells in place of an instance, their names under the instance's, so two instances are two copies. Nothing else downstream changes: elaboration and the simulator already take these cells, which is how PicoRV32 is run.

Only synthesizable Verilog comes through: no delays, no `initial` blocks that drive signals, no system tasks. What Yosys refuses, `creda import` reports in Yosys's words and writes nothing. A cell the simulator does not have is an error naming the cell.

The page reads and writes the two files unchanged, in a folder or a zip, and shows the Verilog nowhere yet: the pane for it is phase 7.

### Edits across modules

A project level step: a list of commands, each on a named module, with modules made or removed, done and undone as one. Make block and rename are such steps. Undo is then one list for the project, in the order things were done; an undo that changes a module not on the sheet says which.

### Renaming and the interface

Renaming a module changes its name, its file, the `of` of every instance, and the top if it is the top. Reordering ports and changing a side are commands on the module; sheets that hold an instance are redrawn, and a wire that no longer meets its pin is shown as unrouted, as it would be after any change to a module.

## Crates

| Crate | Gains |
| --- | --- |
| `creda_schem` | Verilog blocks as parts, and their lowering; paths; the scene drawn as an instance; project level steps and undo; rename, port order and side; make block; the tap and join symbols and tools; the loop check |
| `creda_live` | the map by path; values and history at every level; scopes in the VCD |
| `creda_web` | entering and leaving; the path; values by level; probes with paths |
| `creda_cli` | `play` and `same` at every level; `import` |
| `web` | Verilog blocks in the palette, their files kept through open and save; the path above the sheet, an instance tree, the tap tool's range, make block |

## Milestones

Each ends in a check that either passes or does not.

**H0. Questions, and a design to test on.** The questions above answered here. A design of three levels in Verilog with a testbench, one module of it parameterised and used at two widths, its Icarus reference, and the same design as a project written by hand.
*Done when* `creda compare` matches the hand written project to the reference on every port, and the answers are in this document.

**H1. Steps across modules.** Project level steps and undo. Rename a module. Port order and side. The loop check.
*Done when* native tests rename a module that is used and is the top, undo it, and find every file as it was; reorder ports and see the pins move on a parent's sheet; and place a module inside itself two levels down and are refused.

**H2. The session at every level.** The map by path, values and history for all levels, scopes in the VCD.
*Done when* the design of H0, played from a bench, matches Icarus on every signal of every instance that both name, at every instant, for both power-ups; and two instances of one module have different histories.

**H3. In and out.** Entering and leaving in the editor and the page, the path, the instance tree, the scene drawn with an instance's widths, live values inside.
*Done when* a browser test enters each of two instances of one module, reads different values from the pixels of the same wire, and different widths on the same bus; edits inside one and sees the other changed; and leaves by the path.

**H4. Probes inside.** Probes with paths, format 3, rows named by path, cross-probing across levels.
*Done when* a probe put inside an instance after a run shows all of it; a project with one is saved, reopened and has the same rows; a version 2 project is read and written unchanged; and selecting the row enters the instance.

**H5. Make block.** From a selection, with its inverse by undo.
*Done when* a property test makes a block from random selections of random sound modules and finds the flat netlist the same but for names; a browser test makes the counter's increment logic a block, simulates, and reads the same count; and one undo restores every file.

**H6. Taps and joins.** The two symbols, the tap tool, join selection, width checks.
*Done when* golden drawings of both match; a browser test taps `q[7:4]` of the counter and joins two wires, and the simulated values are those bits; and a tap past the end of its bus is a problem with the widths named.

**H7. Verilog blocks.** `creda import`, the two files, the part, its lowering, the check that they agree.
*Done when* a component in Verilog, with a memory and a parameter among what it uses, is imported into a project; a module that places it twice matches Icarus running the original Verilog on every port at every instant, for both power-ups; a browser test places and wires it from the palette, saves, reopens and simulates it; Verilog that cannot be synthesized is refused with the reason; and the Verilog edited after import is reported.

**H8. End to end.** The design of H0 drawn in a browser twice, bottom up and flat then by making blocks, each against Icarus at every level, with one of its leaves an imported Verilog block. Measurements: entering and leaving on a generated design of 2,000 blocks in instances three deep; cycles a second and history with every level recorded, against the top alone.
*Done when* exit criteria 8, 9 and 10 hold and the numbers are in this document.

H1 and H2 do not depend on each other. H3 needs both. H4 needs H3. H5 needs H1. H6 and H7 need nothing before them but H0, and can go anywhere; H7 can come first if the components are wanted soon.

| Milestone | Status |
| --- | --- |
| H0 | done Nov 27, 2026 |
| H1 | done Nov 27, 2026 |
| H2 | done Nov 27, 2026 |
| H3 | done Nov 27, 2026 |
| H4 | done Nov 27, 2026 |
| H5 | done Nov 27, 2026 |
| H6 | done Nov 27, 2026 |
| H7 | done Nov 28, 2026 |
| H8 | done Nov 27, 2026, without the Verilog leaf |

## Risks

| Risk | What limits it |
| --- | --- |
| The flat netlist does not name every net inside every instance, or merges across a boundary lose a name | answered at H0: it names them all, and a test holds it to that for every test project |
| Recording every level fills the cap quickly on a large design | measured at H8; the fallback is to record a level from when it is first entered or probed, which the decision table names |
| One undo list for the project surprises: an undo changes a sheet not in view | the step says which module it changed, and the page shows that module |
| Make block draws poor wires round the new instance | they are plain and marked for attention where they could not be straight; routing is phase 6 |
| A changed interface leaves parents with loose wires | already shown as problems on each parent; rename and reorder keep connections, since they are by ID |
| Format version 3 | only written when needed; versions 1 and 2 read, and `creda fmt` rewrites only when asked |
| An imported netlist is large in the project and in git | it is one JSON file for each block, written the same way each time so it diffs; a few hundred cells is tens of kilobytes |
| The Verilog and its netlist drift apart | the hash, checked by `creda check`, in CI for the test projects, and by the page on opening |
| Verilog that someone else wrote is put in a project | its licence is for the person importing it to check; the tool copies the file as given, header and all |
| Editing inside while simulating restarts the run, more often now | the rule of phase 3 stands: inputs, clocks and probes are kept; an edit to the drawing alone restarts nothing |

## Not in phase 4

- Dissolving a block into its parent.
- Drawing a symbol by hand.
- Joining by label, and bundles.
- A net lit through every level of the hierarchy when pressed.
- A module shared between projects, and libraries of them.
- The full block library, the ALU and the FSM editor: phase 5.
- Auto routing: phase 6.
- Yosys in the browser, so that Verilog can be imported, edited and given parameters in the page; the Verilog pane; Verilog out: phase 7.
- Entering a Verilog block, and probes on the signals inside one.
