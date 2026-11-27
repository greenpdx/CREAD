# CReda Phase 2: Editor Basics

Nov 27, 2026 · detailed plan for phase 2 of `system-plan.md`

## Outcome

A schematic editor in the browser that fixes the five ChipInventor problems the system plan names, saves designs as text files that diff and merge like source code, and hands what is drawn to the phase 1 simulator.

Phase 2 is done when all of these hold:

1. A counter and a small ALU are drawn in the browser from the starter library, saved, closed and reopened unchanged.
2. `creda sim` on the saved counter matches the Icarus reference of `tests/designs/counter` on every port at every instant. What is drawn is what is simulated.
3. Saving twice gives byte identical files, and any single edit changes only the lines for the thing edited.
4. Every edit can be undone and redone, and a random sequence of edits undone to the start gives the starting files, byte for byte.
5. Each row of the ChipInventor table below has a test that shows its fix.
6. A generated schematic of 2,000 instances pans and zooms at a steady frame rate, measured and recorded.
7. `cargo xtask ci` builds the web app and runs a headless browser test of it.

Live values on the schematic, probes and waveforms are phase 3. Hierarchy beyond opening a module is phase 4. The full block library is phase 5. Auto routing is phase 6.

## Confirmed in rustvue

Run in the container on Nov 27, 2026.

| Check | Result |
| --- | --- |
| The RON sample from the system plan | parses as written with `ron` 0.12 and `serde`, including a width that is either a number or an expression in quotes |
| Round trip | load, save, load gives equal values; a second save is byte identical |
| Comments | **lost on save**: `ron` reads them and does not keep them |
| Layout | `ron`'s own writer puts every field on its own line, 60 lines for the 20 line sample, or collapses whole subtrees onto one line; it has no "one record per line" |
| Errors | carry line and column and name the alternatives: `10:37-10:45: Unexpected variant named Sideways in enum Dir, expected one of In, Out, or InOut` |
| Canvas from Rust | `web-sys` Canvas2D bindings build for `wasm32-unknown-unknown` in 12 seconds |
| Web libraries | Vue 3.5, Vite 8.4, Playwright 1.65, all current on npm with Node 24 |
| TypeScript | pinned to 6.0: the Vue type checker, `vue-tsc` 3.3, does not run on TypeScript 7 (found at N0) |
| Browser for tests | `chromium-headless-shell` 156, a Debian package, installed at N0 through `homeshare -c web` |

## Decisions this plan makes

These settle the open questions the system plan left for phase 2, and a few that the checks above raised. Each is a proposal until confirmed.

| Question | Decision | Why |
| --- | --- | --- |
| Where the editor's logic lives | all of it in Rust, in a crate with no browser in it | so every behavior is tested natively, quickly, and with property tests, as phase 1 was |
| Rendering | the editor produces a display list; a small Canvas2D backend draws it | the list is plain data, so drawing is tested without a browser, and the backend can be swapped |
| ID scheme | short random IDs with a kind prefix, such as `u_k3f9` | two branches adding an instance each must merge without a collision |
| Writing files | our own writer, one record per line, in a fixed order; `ron` only for reading | a rename then changes one line, which the stock writer cannot give |
| Comments | a `note` field on modules, instances and nets; free comments in the file are not kept, and the editor says so when it opens a file that has them | the tool rewrites the file on save and `ron` drops comments |
| Connectivity | the netlist is the truth and geometry is a view of it, as the system plan says; every wiring edit changes both in one command | so simulation never depends on how a wire happens to be drawn |
| Project storage in the browser | the File System Access API, working on a real folder, with import and export of a zip as the fallback | a folder of text files under git is the point of the format; only Chromium browsers have that API |
| Test browser | install `chromium-headless-shell` in `rustvue` and drive it with Playwright | one smoke test of the real page; everything else is native |

## The ChipInventor problems

| Problem | Fix | Shown by |
| --- | --- | --- |
| Components huge compared to the workspace | symbols sized by pin count on a fixed grid; a bus is one line | a symbol with N pins a side is N + 1 grid units tall, tested for every starter block |
| Zoomed out, wire connections miss | snap radius in screen pixels; pins highlight before release; dangling ends drawn red | at 10% zoom, a release 8 pixels from a pin connects to it; 20 pixels away it does not and the end is marked dangling |
| No way to adjust a wire or bus path | orthogonal polylines with draggable segments, bends added and removed, rubber banding | dragging a segment moves it and stretches its neighbors; the net's connections are unchanged |
| Wires overlay other wires | not solved by routing until phase 6; in phase 2 the editor refuses to leave two nets collinear on top of each other, and marks it | drawing a wire along another net's segment is flagged, never silently accepted |
| Simulation needs the clock running | phase 3; nothing in phase 2 stands in its way | |

## The model and files at N1

`creda_schem` holds the schematic model, parameter expressions, the file reader and writer, the starter library and the lowering to the netlist. It reads no files and knows no browser.

| Check | Result |
| --- | --- |
| A counter written as starter blocks, `tests/projects/counter`, against the Icarus reference of the Verilog `tests/designs/counter` | matches on all 5 ports at all 523 instants, on the event and fast engines, in both power-up modes |
| Random modules, any text in any field | 2,000 cases: write, read gives the same module; a second write gives the same bytes |
| Renaming one net | changes exactly one line of the file |
| Random expressions | printing then parsing gives the same expression |
| `cargo xtask project` | runs the first check; part of `cargo xtask ci` |

A module file, in full:

```ron
Module(
  name: "counter",
  params: [
    Param(name: "WIDTH", default: 8),
  ],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1),
    Port(id: "p_q", name: "q", dir: Out, width: "WIDTH"),
  ],
  instances: [
    Inst(id: "u_inc", name: "inc", of: "add", params: {"WIDTH": "WIDTH"}, conn: {"A": "p_q", "B": "n_one", "Y": "n_next"}),
  ],
  nets: [
    Net(id: "n_next", name: "next", width: "WIDTH"),
  ],
  geometry: Geometry(
    places: [
      Place(of: "u_inc", x: 12, y: 8, rot: 0),
    ],
    wires: [
      Wire(id: "w_a", net: "n_next", path: [(16, 9), (24, 9), (24, 14)], hand: true),
    ],
  ),
)
```

### Where it differs from the sketch in the system plan

- **Connections name IDs, not names.** A pin is connected to `"p_q"` or `"n_next"`, the ID of a port or net. Renaming a net then changes its own line and nothing else; with names, every instance on it would change too.
- **Ports and parameters keep their declared order**, because it means something: the order of a symbol's pins and of a Verilog port list. Instances, nets, places and wires are written in order of ID.
- **A port is a signal as a net is.** Pins connect to either. There is no separate net behind a port.
- **Instances have a name and an ID.** The ID is for the files; the name is what a person reads, and what paths in waveforms are made of.
- **A note is plain text**, left out of the file when empty.

### Lowering

- A starter block becomes one Yosys cell with its parameters filled in. `reg` chooses among `$dff`, `$dffe`, `$sdff` and `$sdffe` by which of its optional `EN` and `RST` pins are connected.
- A module with parameters is lowered once for each set of values it is instantiated with, as `inverter` and `inverter#(W=4)`. This is in place now, though opening modules in the editor is phase 4, because the files and the simulator need it.
- Errors name the module, instance and pin: `module counter: instance inc: pin A is 4 bits wide and q is 8`.

### Added beyond the plan

- **`reduce_and` and `reduce_or`** in the starter library. The counter's `wrap` output needs one.
- **`creda fmt`**, which rewrites a project's files as creda writes them, and `creda fmt --check`, which CI runs on `tests/projects`. Useful while files are still written by hand.
- **`creda check` notes comments** in a module file, since a save will lose them.

## Editing at N2

Every change to a module is a command, and applying a command gives back the command that undoes it exactly. A document applies commands in groups, one group for one thing the user did. A group is all or nothing: after it the module must be well formed and its drawing must agree with its netlist, or the whole group is taken back and refused. So no sequence of edits can leave a drawing that shows a connection which is not there.

### What "the drawing agrees with the netlist" means

The netlist is the truth. The drawing must never show a connection the netlist does not have:

- where a wire has a corner or an end on a pin, that pin is connected to the wire's net;
- where a wire ends on another wire, both are of the same net;
- two pins on the same spot are connected to the same net.

Wires crossing in the middle of both are not connected. The other direction is allowed: a connection the netlist has and no wire shows is **unrouted**, listed for the editor to draw as a thin line between the pins, as a circuit board tool does, and for the router of phase 6 to route. A wire end that touches nothing of its net is **dangling**, also listed. Neither list is stored; both are worked out from the module.

### The commands

Add and remove a port, a net, an instance, a wire. Connect and disconnect a pin. Place, move, turn, or take off the sheet. Reshape a wire. Merge two nets, and split one. Rename; set a width, a direction, a parameter, a note. Nineteen in all. A gesture in the editor will be a group of them: drawing a wire from an open pin to a net is "connect the pin" and "add the wire" together.

### Checks

| Check | Result |
| --- | --- |
| Random edits of every kind on the counter project | 60 sequences of 300 steps; about four fifths accepted; every kind accepted at least 20 times |
| After every accepted edit | the module is well formed, the drawing agrees with the netlist, and the file reads back |
| After every refused edit | the module is unchanged |
| Undo to the start, a step at a time | every intermediate file reproduced, and the starting file byte for byte |
| Redo to the end, then 200 random undos and redos | the same |
| The agreement checked a second way | a separately written test gathers wires and pins into touching pieces and requires each piece to be of one net |
| Six deliberate breaks, three of the agreement check and three of commands and undo | all caught |

The second way of checking matters. The document refuses edits using the agreement check, so a test that asked the same check afterwards would agree with it whatever it did. The three breaks of the agreement check were caught only by the separately written one.

### Moved forward from N3

Where a symbol's pins are had to be known for the agreement check, so the shape of symbols is settled now: every symbol is 4 grid units wide, inputs down the left and outputs down the right one unit apart, in declared order, and a symbol with N pins on its busier side is N + 1 units tall. A symbol turns about its origin in quarter turns. How a symbol is drawn is still N3.

### Left for later

- Adding and removing a module's own parameters is not a command yet; it comes with the properties panel at N6.
- A wire passing straight over a pin, with no corner or end on it, is not a connection and is not flagged. It may deserve a warning once it can be seen.
- Checking a group costs time in proportion to the whole module. That is fine at the sizes tested and is measured at N7; the grid index of N3 is the remedy.

## Drawing at N3

A module is made into a **scene** once, when it changes: the things to draw, with the bounds of each in a grid index. Drawing a scene through a **view** gives a **display list** in screen pixels: lines, rectangles, text and markers, each with a style. The list is plain data, and `dump` writes it as text, an item to a line. The canvas backend in `creda_web` is a loop over it and a table from style to color.

### What is drawn

| Thing | How |
| --- | --- |
| Symbol | a body 3 units wide, a half unit stub to each pin, the instance name above and the block name below, pin names just inside the body; a constant has its value in the body (added after N7) |
| Port | a one unit line out from its point, and its name beyond |
| Wire | a line a segment; one bit thin, more than one bit thick, however many bits |
| Junction | a dot where a wire ends on the middle or a corner of another of its net, or where three ends meet; not where two wires carry on end to end, and not where wires cross |
| Dangling end | a red dot |
| Unrouted connection | a thin dashed line between the pieces of the net |
| A pin that must be connected and is not | its stub in another color; optional pins are not marked |
| Grid | a dot on every unit, or when those would be closer than 8 pixels, on every 8th, or every 64th |

### Detail follows the zoom

Text is left out when it would be under 7 pixels tall, and pins when a unit is under 3 pixels. So from far to near: bodies and wires; then pins; then instance and port names; then block names and pin names. The view zooms from half a pixel a unit to 200, about the pointer, and `fit` shows everything.

### What is off screen is left out

The grid index has cells of 8 units. A view asks it for what touches the visible part of the sheet and 8 units around. A question that covers more cells than there are things looks at every thing instead. On a sheet of 900 instances the list is from under 60 items close in to over 3,000 far out.

### Checks

| Check | Result |
| --- | --- |
| Golden display lists | every starter block at 2, 8, 16 and 40 pixels a unit, a register at each quarter turn, and the counter fitted: 547 lines kept in `tests/golden`, rewritten with `CREDA_BLESS=1` |
| ChipInventor row 1 | at the opening zoom every starter block is at most 64 pixels wide and 16 pixels a pin row; the fitted counter has every name readable and no symbol over a fiftieth of the screen; its buses draw the same at 8 bits and at 64 |
| Index | answers as a look at every thing does, for rectangles and for points with a radius, on random sets of up to 700 |
| Culling | 300 random views of a 900 instance sheet hold exactly what a look at every thing says, and nothing far off screen |
| View | screen and sheet are inverses; a pan follows the pointer; a zoom holds the point under the pointer, at the limits too |
| In the browser | the counter is drawn with the right color at four chosen places; the wheel, a drag and the fit button move the view by exactly what they should |
| Eight deliberate breaks | seven caught; the eighth only turns off a shortcut and changes no answer |

One break, a junction drawn where two wires merely meet end to end, was not caught at first. The junction test was added for it.

### Also at N3

- The counter project has its wires, nine of them, now that pins have positions. It has no unrouted connection and no dangling end.
- `creda check` reports a drawing that shows a connection the netlist lacks.
- The page shows the counter, pans with a drag, zooms with the wheel, and fits with a button or `F`. It cannot open a file or change anything yet.

### Left for later

- Colors are a table in `creda_web`, not yet chosen by the shell. A light theme is a second table.
- Text is not measured, so a long name can run over what is beside it.
- Painting is an item at a time, with no batching by style. It is measured at N7.
- A sheet shows one module with the starter library; instances of other modules of a project are drawn from N6, when a project can be opened.

## The editor at N4

The editor is a state machine in `creda_schem`. It is told what the pointer and keys did, in screen pixels, and answers with a display list and a short status. Everything it changes goes through the document in groups of commands, so each gesture is one undo step, and a gesture that would leave the drawing wrong is refused with a reason the page shows.

### Tools

| Tool | What it does |
| --- | --- |
| Select (`S`) | A press selects an instance, port or wire; with shift it adds or takes away. A drag on what is selected moves it all, wires too, to the grid. A drag that starts on nothing moves the sheet. `R` turns the selected instances, `Delete` removes the selection, `Escape` clears it. |
| Wire (`W`) | A press on a pin or a wire starts a wire. Each press in the open adds a corner; a press on a pin or wire ends it there. `Enter`, or a second press on the same spot, ends it in the open. A press, drag and release draws a wire in one go. `Escape` gives up the wire, and then the tool. |
| Place | Chosen from the palette. An outline with its pins follows the pointer; a press puts the instance down, selects it, and returns to Select. With Shift held the tool stays for another. `R` turns it first. The right button, pressed and let go, gives up the tool; it gives up a wire in hand the same way. (Changed after N7: the tool used to stay.) |
| Any tool | The middle or right button drags the sheet, the wheel zooms about the pointer, `F` fits, Ctrl+Z undoes, Ctrl+Shift+Z or Ctrl+Y redoes. |

### What a wire connects

A wire takes its net from what it starts and ends on, and the netlist is changed to match in the same step:

| Ends on | Result |
| --- | --- |
| a net and an unconnected pin | the pin is connected to the net |
| two unconnected pins | a new net, `n1`, `n2` and so on, as wide as the pin |
| two different nets | they become one; a port is kept and a net absorbed |
| two different ports | refused: a wire cannot join two ports |
| nothing at either end | refused: it would be of no net |

### Snapping is in screen pixels

A wire end goes to the nearest pin within 12 pixels of the pointer, or else the nearest wire within 12 pixels, or else the nearest grid point, and whatever is exactly on that grid point. A wire is picked for selection from within 6 pixels. The pin the pointer would connect to is marked before the button goes down or comes up. Because these are pixels, a pin is as easy to hit at 10% zoom, where a whole inverter is 6 pixels wide, as at 100%.

### Wires of two nets never lie one along the other

This is a fourth rule of agreement between drawing and netlist, checked by the document like the rest, so nothing can break it: not drawing, not moving, not a command from anywhere else. Crossing is allowed. In the wire tool the part of the wire that would break the rule is drawn red before the press, the press is refused with the name of the other net, and the wire stays in hand to go another way. A wire may run along its own net and along the net it ends on.

### Checks

| Check | Result |
| --- | --- |
| Gesture tests | select, shift select, move with preview, turn, delete, place with preview and turn, wire to a net, wire between open pins, merge of nets, port to port refused, corners, ending in the open three ways, pan and zoom under every tool, undo and redo keys |
| ChipInventor row 2 | at 1.6, 5, 16 and 30 pixels a unit, a wire let go 8 pixels from a pin connects to it and ends on it; let go 20 pixels away it does not, and its end is marked dangling |
| ChipInventor row 4 | a wire drawn along another net is shown red, refused, and changes nothing; the same from a command and from a move |
| Random gestures | 40 runs of 400 random presses, moves, releases, keys and tool changes: 2,609 edits and 1,475 refusals, the module sound after every one, and everything undone gives the starting file |
| In the browser | select and delete, Ctrl+Z, place from the palette, a wire by drag with the pin marked first, a refusal shown in the page, undo from the toolbar |
| Nine deliberate breaks of the editor | all caught |

### Found on the way

- Close in, a grid unit is more pixels than the snapping reach, so a release beside a pin landed on the pin's grid point without being taken for the pin, and was refused. A grid point now counts as whatever is exactly on it.
- A wire that ended on a net was refused for running along that net's own wire on the way in. It may now run along the net it ends on, since the two become one.

### Left for later

- Wires do not follow an instance that moves; they stay and end in the open. Rubber banding is N5.
- There is no box selection. A drag on nothing moves the sheet.
- A net left with nothing on it after a delete stays in the netlist.
- The toolbar is a row of buttons that runs out of room for the last block. The palette proper is N6.
- Each change rebuilds the whole scene, and each pointer move in the wire tool looks at every wire. Measured at N7.

## Wire editing at N5

### What the hand can do to a wire

| Gesture | Result |
| --- | --- |
| Drag a segment of a wire that alone is selected | the segment moves sideways and the segments on either side stretch; what is dragged along the segment is ignored |
| The same on a segment at an end of the wire | the end stays on its pin, and a new piece joins it to the moved segment |
| `B` with the pointer on a wire | a point is added there; each half can then be dragged by itself, which makes a step |
| `B` with the pointer on a bend | the bend and the one beside it become one corner, or none if what is on either side lines up |
| Move or turn an instance or port | the wires on its pins follow: the segment at the pin keeps its direction and the next one stretches; a straight wire gets a step in the middle |
| Move two things with a wire between them | the wire goes along whole |

A wire that alone is selected shows its points. A drag shows the whole wire as it would be before the button comes up. Whatever is left with corners that are not corners, points twice over, or a spike out and back is tidied, so a segment dragged away and back leaves the wire as it was. An instance now turns about its middle and not its corner.

The shape changes are plain functions on paths in `reshape.rs`, tested by themselves: 20,000 random wires, each dragged, moved by an end and unbent, always give an orthogonal wire with the ends it should have.

### When the wires cannot follow

Following is by a simple rule, as the plan said it would be, and it does not look at other wires. Where the result would break a rule of the drawing, most often two wires that would come to lie along each other, the move is still made, the wires are left where they were with loose ends marked red, and the message says why. If even that cannot be, because a pin would land on a wire of another net, the move is refused. The router of phase 6 is the remedy; until then the loose ends are plain to see and one undo away.

### A rule made whole

Until now a pin had to be of a wire's net only where the wire had a corner or an end on it. Dragging segments about makes it easy to lay a wire straight over a pin, where it looks connected. The rule now holds for the whole length of the wire: a wire that passes over a pin connects it, and is refused if the pin is of another net. A pin a wire passes over counts as routed.

### Checks

| Check | Result |
| --- | --- |
| ChipInventor row 3 | the top of the bus that carries `q` back is dragged up and a side of it sideways; the path is exactly as expected, every instance is connected as before, and nothing dangles or is unrouted |
| End segments, and back again | the ends stay on their pins; dragged back, the file is as it began |
| Bends | added, used to make a step, removed; the three ways it cannot be done each say so |
| Wires that follow | along the wire, across it with a sliding corner, a straight wire, a port, a turn, two things together; and the case where they cannot, with its message |
| Random gestures, now with segment drags and `B` | 40 runs of 400: 2,247 edits, the module sound after each, all undone to the starting file |
| In the browser | a segment dragged with the mouse is drawn where it went and not where it was; Ctrl+Z puts it back |
| Twelve deliberate breaks | eleven caught, two of them only after a test was added for a wire passing over a pin; the twelfth removes a check that can never matter in a sound module |

### Left for later

- A wire that ends on the middle of another does not follow when that other wire is reshaped.
- Following wires is decided a wire at a time. Phase 6 routes them properly.
- `B` is a key only. The page gets a way to do it with the pointer at N6.

## The shell at N6

The page around the canvas: a project of several modules, kept in a folder or a zip, with a palette, the properties of what is selected, and a list of what is unfinished or wrong.

### The page

| Part | What it does |
| --- | --- |
| Top bar | The project's name, which can be typed over, with a dot beside it when something is not saved. New, Open, Reopen, Save, Open zip, Save zip. The Select and Wire tools, Undo, Redo, Fit. |
| Modules | Every module of the project. A press shows one. `top` makes one the top; `×` removes one that is not the top and that nothing uses. A name and Add makes a new, empty one. Each module has its own view and its own undo. |
| Palette | Input and output ports, the starter blocks, and the other modules of the project. A press chooses what the next press on the sheet puts down. |
| Properties | Of the one thing selected: an instance's name, parameters, note and what each pin is on; a port's name, direction and width; a net's name, width and note, shown for any of its wires. With nothing selected, the module's note and its parameters, where one can be added, changed, or removed by emptying it. Each change is one undo step, and one that cannot be is refused with the reason. |
| Problems | What the drawing leaves unfinished or wrong, in sentences. A press on one that has a place brings the place to the middle. |
| Keys | The list of keys, folded away at the bottom right. |

A double click on a wire does what `B` does.

### Where a project is kept

| Way | How |
| --- | --- |
| A folder | Through the File System Access API, in browsers that have it. Open reads `creda.toml` and `modules/*.ron`. Save writes only the files that changed and removes the files of modules that were removed. The first save of a project that has no folder asks for one and writes every file; if that folder holds a project already, the page asks first, and then leaves none of the old project's modules behind. |
| The folder again | The folder last used is remembered in the browser's own database. After the page is loaded afresh, Reopen opens it; the browser may ask once more for leave. |
| A zip | Everywhere. Save zip downloads every file, inside a folder named for the project. Open zip reads one, whether packed here or by another program. Where there are no folders, Save and Ctrl+S do this. |

The zip is written and read in Rust, in `creda_web`, with `miniz_oxide` for deflate. The same files always give the same bytes.

A new project that has had nothing done to it counts as saved, so leaving it asks nothing. Leaving, opening or starting anew with unsaved changes asks first.

### What is listed as a problem

| Problem | Where it comes from |
| --- | --- |
| The drawing disagrees with the netlist | the four rules of N2 to N5; only in a module that was opened so, since no edit is let to make one |
| An instance of something that is not a block or a module | a module removed outside the editor |
| A wire end on nothing | allowed while drawing, and listed with its place |
| A connection that no wire draws | the same |
| The project is not yet a circuit | lowering the whole project from its top, as `creda sim` would; the first thing it stops at |
| A file had comments | they are lost on save; the note goes once the project is saved |

### Changes beneath

- **A module that disagrees can be opened.** Until now a module whose drawing disagreed with its netlist could not be edited at all, so a file changed by hand could not be put right. Now a module need only be well formed to open, what is wrong is listed, and an edit is refused only if it would add something wrong that was not wrong before. A module that starts sound stays sound, as before.
- **Modules as parts.** The editor draws from the library and from the other modules of the project. A module's symbol follows its ports: when they change, the symbol does the next time a module that uses it is shown. A pin that has moved or gone leaves its wires as loose ends, which the problems list shows.
- **Ports from the palette**, named `in1`, `out1` and so on, one bit wide.
- **A command for the module's own parameters**, which N2 left out.

### Checks

| Check | Result |
| --- | --- |
| The milestone, in the browser | a new project is named; two inverters, an input and an output are put down and wired; Save writes `creda.toml` and `modules/main.ron` to a folder; the page is loaded afresh and shows the sample; Reopen brings back two instances, three wires and one net under the name given, with nothing to save, which means that what would be written is what is on disk, byte for byte |
| The folder, in the browser | a headless browser has no dialog to choose a folder in, so the test hands the page a folder of the browser's private file system from the one function that would have shown the dialog; the page's own code reads, writes and removes real files in it |
| Only what changed is written | after a rename, Ctrl+S writes the one module file; a new module is one new file |
| A zip, in the browser | downloaded as `pair.zip`, opened over a new project: the same design, nothing to save; a file that is not a zip is refused in words and the project stays |
| Saving over another project | the page asks, writes every file, and removes the old project's other module |
| Properties, in the browser | the register renamed by typing; a name already taken refused and the field put back; a letter typed in a field does not change the tool |
| Problems, in the browser | a wire removed is listed as a connection not drawn; a press brings it to the middle |
| Modules, in the browser | added, shown, used as a part, kept while in use, removed once not |
| Zip against Python's `zipfile` | Python finds ours sound and lists the sizes and methods expected; ours reads one Python wrote, deflated and stored, with a folder entry and a name that is not ASCII |
| Zip damage | every single byte changed and every length cut off: an error or files, never a panic |
| Properties natively | thirteen changes to an instance, a net, a port and the module, each one step, the file as expected, all undone to the starting file; nine things that cannot be, each refused with its reason and nothing changed |
| A module as a part | placed, its parameters and pins those of the module, a net from its bus eight bits wide; ports removed from it, and then the module itself, each shown as a problem |
| A drawing that disagrees | does not open strictly; opens leniently with the problem listed; an unrelated edit is made, one that would add to it is refused, removing the wire puts it right |
| Random commands of N2 | now with the module's parameters among them |
| Seventeen deliberate breaks | sixteen caught; the seventeenth, a zip read without its checksum, caught after a test was added for one byte changed in a file stored as it is |

### Left for later

- A module cannot be renamed, nor a removal of one undone. Adding and removing modules is outside undo.
- Nothing is saved without being asked. There is no autosave and no recovery of unsaved work after a crash.
- A folder changed by another program while it is open is not noticed; a save writes over it.
- A net left with nothing on it after a delete still stays, and there is still no box selection.
- The state the page holds is a handful of values in one component. Pinia, which the plan named, was not needed and is not used.
- The palette is a list of names. Symbols drawn in it, search, and dragging from it wait for the full library of phase 5.
- Lowering the whole project for the problems list happens on every change. At 2,000 instances that is 16 ms, and the rest of the list 5 ms; see N7.

## End to end at N7

### Drawn in the browser, then simulated

`web/tests/draw.mjs` draws two designs in the real page with the mouse and the keyboard, as a person would: ports and blocks from the palette, names, widths and parameters typed into the properties panel, every wire pressed out corner by corner. Each is saved to a folder, the page is loaded afresh, the folder is opened again, and the files the browser wrote are handed to the command line.

| Design | Drawn | Opened again | Simulated |
| --- | --- | --- | --- |
| `counter`, the counter of `tests/designs/counter` | 5 ports, 4 instances, 9 wires, 2 nets, a parameter | the same counts, nothing to save, and a second save writes nothing and leaves the files as they were | matches the Icarus reference of the Verilog on all 5 signals at all 523 instants, on the event and fast engines, in both power-up modes |
| `mini_alu`, a new design of `tests/designs`: add, subtract, AND and XOR chosen by two bits, and a zero flag | 5 ports, 11 instances, 23 wires, 9 nets, a parameter | the same | matches on all 5 signals at all 801 instants, the same four ways |

The files are also in the form `creda fmt` writes, and `creda check` finds each a circuit. This runs in `cargo xtask web`, so in `cargo xtask ci`: what is drawn is what is simulated, every time.

### The ChipInventor table, gone through in the browser

The plan said by hand. It was done by the same script, on the counter just drawn, with a picture taken at each row and looked at. A person's hand on a real screen is still worth having.

| Problem | What was seen |
| --- | --- |
| Components huge compared to the workspace | The whole counter takes the middle third of an 820 by 652 pixel sheet at 100%; the register, the largest symbol, is 5 units tall. The ALU of 11 blocks fits the sheet at 80%. |
| Zoomed out, wire connections miss | At 10%, 1.6 pixels to a grid unit, two inverters 200 units apart: a wire started 8 pixels off one pin and let go 8 pixels off the other connects them, and the pin is marked and named before the button is let go. 20 pixels off, no pin is marked; a wire let go in the open is listed as ending on nothing. |
| No way to adjust a wire | The top of the wire that carries `q` back is dragged up; its sides stretch, nothing is unfinished or wrong after, and undo gives back the saved file. |
| Wires overlay other wires | A wire from `rst` straight up would lie on the upright part of `next`. The stretch is drawn red before the press, the press is refused with "a wire cannot run along a wire of `next`, from (18, 7) to (18, 9)", and nothing is drawn. Crossing `en` on the way is no fault. |
| Simulation needs the clock running | Phase 3. |

### 2,000 instances

`creda_schem::generate::grid` makes a sound, fully drawn module by rule: 50 by 40 gates, each fed by the one to its left and the one above. 2,000 instances, 3,990 wires, 1,960 nets, 80 ports. The page opens it with `?grid=50x40`. `cargo xtask perf` measures.

In the browser, 240 frames of each, an event sent to the canvas before every frame. Headless Chromium 156 in `rustvue`, a canvas of 820 by 652 pixels, drawn in software.

| What | Items drawn | Frames a second | Longest frame | Paint, median | Paint, longest |
| --- | --- | --- | --- | --- | --- |
| Zoom, from everything in view to four times closer and back | 14,029 | 60.0 | 16.7 ms | 3.7 ms | 8.6 ms |
| Pan, everything in view | 13,871 | 60.0 | 16.7 ms | 4.2 ms | 6.6 ms |
| Pan at 50% | 3,120 | 60.0 | 16.7 ms | 1.1 ms | 4.6 ms |
| Pan at 100% | 1,623 | 60.0 | 16.7 ms | 1.4 ms | 5.9 ms |
| The wire tool following the pointer, everything in view | 13,872 | 60.0 | 16.7 ms | 4.6 ms | 12.9 ms |

No frame of 1,200 was late. Paint is the time Rust takes to work out the display list and hand it to the canvas, a quarter of a frame at most in the median. What these numbers do not show: a headless browser has no screen, so its frames come on a fixed clock, and the time the browser itself takes to put the pixels up is not in the paint time. On a real screen the frame rate is the screen's, and the paint time is the part this project can change.

Natively, the same module, in release:

| What | Before N7 | Now |
| --- | --- | --- |
| Open: check the module and build the scene | 400 ms | 33 ms |
| A frame with everything in view, 13,871 items | 0.27 ms | 0.28 ms |
| A frame at 100%, 2,247 items | 0.04 ms | 0.04 ms |
| A frame of dragging one gate, with its wires shown following | 0.32 ms | 0.33 ms |
| Letting it go: the edit, checked twice since the first try is refused, and the scene again | 512 ms | 34 ms |
| Undo | 155 ms | 8 ms |
| The list of problems | 324 ms | 5 ms |
| Write the file | 2.4 ms | 2.4 ms |
| Lower the project to a netlist, as the problems list does after each edit | | 16 ms |
| The page opens the grid, from address to first frame | | 322 ms |

Frames were never the trouble. Edits were: half a second each at this size, because checking that the drawing agrees with the netlist compared every wire with every other, and so did finding junctions and loose ends. Segments are now looked up by the row or column they lie in, pins by their spot, wires by their net, and the library's blocks are made once and not once for every instance. The rules and the order of what they report are unchanged; every test of N2 to N6 passes as it was.

### Exit criteria

| | Criterion | Holds by |
| --- | --- | --- |
| 1 | A counter and a small ALU drawn in the browser, saved, closed and reopened unchanged | `web/tests/draw.mjs`, in CI |
| 2 | `creda sim` on the saved counter matches the Icarus reference on every port at every instant | the same run; and the ALU too |
| 3 | Saving twice gives identical files, and one edit changes only its lines | the property and rename tests of N1; in the browser, a second save writes nothing |
| 4 | Every edit undone and redone; random edits undone to the starting bytes | the property tests of N2, N4 and N5 |
| 5 | Each ChipInventor row has a test | rows 1 to 4 natively at N3 to N5, and in the browser above |
| 6 | 2,000 instances pan and zoom at a steady frame rate, measured and recorded | the tables above |
| 7 | `cargo xtask ci` builds the web app and runs a headless browser test of it | since N0 |

### What drawing two designs showed

- A module cannot be renamed. A new project's module is `main`, so the script adds one with the right name, makes it the top and removes `main`. Renaming belongs with hierarchy in phase 4.
- A new net is called `n1`, `n2` and so on. Naming one means selecting a wire of it and typing. Seven of the ALU's nine nets were left with the names they got.
- Pin names are left out below 7 pixels, so at 80% the ALU's symbols are bare boxes. The names of ports and instances stay.
- Routing by hand is most of the work: 23 wires for 11 blocks, each corner chosen so as not to lie on another wire. Phase 6.
- Nothing was refused that should have been allowed, and nothing allowed that the simulator then disagreed with.

## Crates

```
crates/
  creda_schem/     the schematic: model, file format, lowering to the IR
                   (all there since N1), then editing commands, undo, hit
                   testing. The view, the grid
                   index and the display list since N3, the
                   editor state machine since N4, wire
                   reshaping since N5, properties, problems and
                   modules as parts since N6.
                   No browser, no file access.
  creda_web/       gains the canvas backend and the editor's bindings,
                   and since N6 the project of several modules and
                   the zip
  creda_cli/       gains `check` and reads project folders
web/               the Vue 3 application
```

`creda_schem` depends on `creda_core` only. It builds for WebAssembly and natively, and its tests run natively.

## Design

### The model

A project is a set of modules. A module has three parts, kept apart in memory as in the file:

- **Interface.** Ports with name, direction and width; parameters with defaults.
- **Netlist.** Instances, each of a library cell or another module, with parameter values and a net for each pin; nets with name and width.
- **Geometry.** A place and rotation for each instance and port; wires as orthogonal paths on the integer grid, each belonging to a net; junctions; labels.

Widths and parameter values are expressions over the module's parameters, with the grammar the system plan fixes: integers, names, `+ - * /`, parentheses and `clog2()`.

### Lowering

A module lowers to the bit level IR of `creda_core`, where a net of width W is W wires, and from there phase 1 takes over unchanged: elaboration, the three engines, VCD. A starter block lowers to one or a few Yosys cells with their parameters filled in. Lowering is where width mismatches and unconnected pins become errors that name the instance and pin.

### Files

```
myproj/
  creda.toml             project name, top module, format version
  modules/counter.ron    one file per module
```

One record per line: a port, an instance, a net, a placement, a wire. Records are written in a fixed order, by ID within each list, so the same design always gives the same bytes. A format version in `creda.toml` lets later phases change the format and still read old projects.

### Editing

Every change to a module is a **command** that knows how to undo itself: place, move, rotate, delete, set a parameter, rename, add a wire, move a segment, add a bend. The user's gestures become commands, never direct edits. Undo and redo are a list of commands.

Commands keep three things true, and a property test applies thousands of random commands and checks them after each:

- every wire is orthogonal and lies on the grid;
- every wire end touches a pin or a junction of its own net, or is recorded as dangling;
- the geometry and the netlist agree about what is connected to what.

### The editor

A state machine. It takes input events in screen coordinates, pointer down, move and up, wheel, key, and the size of the view. It gives back a display list and a short description of state for the shell: the selection, the tool, what is under the pointer.

Tools: select and move, place, wire, pan. The view has a pan and a zoom; the document is on an integer grid; the snap radius is in screen pixels, so it does not shrink as the view zooms out.

Because it is plain Rust taking events and returning data, a test can play a gesture, press here, drag there, release, and examine the result, with no browser.

### Drawing

A display list of lines, rectangles, text and markers, each with a style name the shell maps to colors. The editor leaves out what is off screen. The Canvas2D backend in `creda_web` is a loop over the list.

A grid index over instances and wire segments answers "what is near this point" and "what is in this rectangle" without visiting everything.

### The shell

Vue 3 and TypeScript, built with Vite. It owns the page around the canvas and nothing about the design: a toolbar, the library palette, a module list, a properties panel for the selection, and a list of problems. It forwards pointer and key events to the editor and repaints when the display list changes. The little state it has is in one component. The development server sends the COOP and COEP headers phase 3 will need, so they are in place from the start.

### The starter library

Enough to draw a counter and a small ALU, each block a thin layer over cells phase 1 already has. The full library is phase 5.

| Block | Lowers to |
| --- | --- |
| input port, output port, constant | ports and constants |
| NOT, AND, OR, XOR, any width | `$not $and $or $xor` |
| adder, subtractor | `$add $sub` |
| equal, less than | `$eq $lt` |
| 2 to 1 mux | `$mux` |
| register with optional enable and synchronous reset | `$dff $dffe $sdff $sdffe` |
| slice, join | `$slice $concat` |
| reduce AND, reduce OR | `$reduce_and $reduce_or` |

## Milestones

Each ends in a check that either passes or does not.

| Milestone | Status |
| --- | --- |
| N0 | done Nov 27, 2026 |
| N1 | done Nov 27, 2026 |
| N2 | done Nov 27, 2026 |
| N3 | done Nov 27, 2026 |
| N4 | done Nov 27, 2026 |
| N5 | done Nov 27, 2026 |
| N6 | done Nov 27, 2026 |
| N7 | done Nov 27, 2026 |

**N0. Web toolchain.** The Vue application in `web/`, loading `creda_web` and drawing a test pattern on a canvas. `cargo xtask web` builds it. Chromium and Playwright installed; a smoke test opens the page and finds the canvas drawn. COOP and COEP headers on the development server.
*Done when* `cargo xtask ci` builds the application and the smoke test passes from a clean checkout.

**N1. Model, files, lowering.** `creda_schem` with the model, parameter expressions, the reader and writer, `creda.toml`, IDs, and lowering to the IR. `creda check <project>`, and `creda info`, `sim` and `compare` accepting a project folder.
*Done when* a counter written by hand as `counter.ron` matches the existing Icarus reference of `tests/designs/counter` on every port, and a property test shows that save, load, save gives identical bytes for random modules.

**N2. Commands and undo.** Every editing command with its inverse, the three invariants, undo and redo.
*Done when* the property test of random command sequences holds the invariants after every command, and undoing a whole sequence gives back the starting files byte for byte.

**N3. View and drawing.** The display list, how symbols are drawn (their size and pin positions were settled at N2), the grid, pan and zoom, culling, the grid index, and the Canvas2D backend.
*Done when* golden display lists match for the starter blocks at several zooms, and the first ChipInventor row has its test.

**N4. Placing and wiring.** The editor state machine: place from the palette, select, move, rotate, delete; draw an orthogonal wire with a preview; snapping by screen pixels, pins that highlight, junctions, dangling ends, and the collinear overlap check.
*Done when* gesture tests cover each of those, and the second and fourth ChipInventor rows have their tests.

**N5. Wire editing.** Drag a segment with its neighbors stretching, add and remove bends, rubber banding when an instance moves.
*Done when* gesture tests cover each, the invariants hold under random gestures, and the third ChipInventor row has its test.

**N6. The shell.** Palette, properties panel, module list, problems list, open and save through the File System Access API with the zip fallback, keyboard shortcuts.
*Done when* the Playwright test places two blocks, wires them, saves, reloads the page, reopens, and finds the same design.

**N7. End to end.** Draw the counter and a small ALU in the browser. Measure pan and zoom on a generated 2,000 instance schematic. Go through the editor against the ChipInventor table by hand.
*Done when* exit criteria 1, 2 and 6 hold and the numbers are in this document.

N1 and N0 are independent. N3 can start once N1's model exists. N2 comes before N4 and N5, which use its commands.

## Risks

| Risk | Handling |
| --- | --- |
| The editor feels wrong in ways tests do not catch | N7 is a hands on pass; expect a round of changes after it, and plan for you to try it at N4 and N6, not only at the end |
| Keeping geometry and netlist in step is where editors go wrong | one command changes both; the property test of N2 checks agreement after every command |
| Rubber banding has many cases | start with the simple rule, keep the wire's end on the pin and re-bend the last segment, and let phase 6's router improve it |
| Canvas2D is too slow for large schematics | measured at N7; the display list makes a WebGL backend a contained change |
| The File System Access API is Chromium only | the zip fallback works everywhere; the desktop build planned later has real files |
| The file format changes in later phases | a version in `creda.toml` from the first file written |
| A drawn design simulates differently from what it shows | exit criterion 2 compares a drawn counter with the Icarus reference of the Verilog one |

## What phase 2 needs that is not there yet

- A decision on the proposals in "Decisions this plan makes".
- The GitHub repository still does not exist; a web application is a good reason to create it, since reviewing changes to one is easier with a diff viewer.
