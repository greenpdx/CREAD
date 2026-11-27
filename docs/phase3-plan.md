# CReda Phase 3: Live Simulation and Waveforms

Nov 27, 2026 · detailed plan for phase 3 of `system-plan.md`

## Outcome

What is drawn can be run where it is drawn. An input is flipped and the logic after it changes at once, with no clock. A clock is stepped an edge at a time, or run. Values are shown on the wires, and the signals that are probed are drawn as waveforms under the schematic, with the two views tied together.

Phase 3 is done when all of these hold:

1. In the browser, an input of the small ALU is changed with no clock anywhere, and its outputs on the schematic show the new values by the next frame. This is the fifth row of the ChipInventor table.
2. The counter's clock is stepped one edge at a time from the page, and `q` goes up by one on each rising edge, on the schematic and in the waveform.
3. The counter is driven from the page through the sequence of `tests/designs/counter/tb.v`, the history is exported as a VCD, and it matches the Icarus reference on every port at every instant.
4. The same stimulus, saved as a file and given to `creda sim` on the command line, writes the same VCD as the browser, byte for byte.
5. A probe added after a run shows the whole of that run, not only what comes after.
6. Probes are saved with the design; a project saved, closed and reopened shows the same rows in the same order.
7. Selecting a row of the waveform marks its wire on the schematic, and selecting a wire marks its row. Moving the time cursor shows on the schematic the values of that instant.
8. While the simulator runs flat out, the page keeps a steady frame rate, and a waveform of a million clock cycles pans and zooms at a steady frame rate. Both measured and recorded.
9. Every edit made while a simulation is open has a defined result, with a test: the drawing alone changed, or the circuit changed.
10. `cargo xtask ci` runs a browser test of all of the above.

Values inside the blocks of a hierarchy are phase 4. Switches, LEDs and clock sources as blocks on the sheet are phase 5. Checkpoints, compressed history and FST are phase 8.

## What phase 3 starts from

Already there, from phases 1 and 2:

| Piece | State |
| --- | --- |
| The simulator | `creda_sim::Sim`: `poke`, `settle`, `advance`, `peek`, `snapshot` and `restore`, three engines that agree, 4-state values, power-up as X or zero. The fast engine runs PicoRV32 at 217,000 cycles a second as WebAssembly. |
| A design that never settles | reported as an error naming the cells still changing, not a hang |
| From drawing to simulator | `creda_schem::lower` then `creda_core::elab::elaborate`; a drawn counter and ALU match Icarus in CI |
| VCD | `creda_wave` reads and writes it, and replays a reference against a design |
| The page | cross-origin isolated since N0, so a worker may share memory if that is ever wanted |
| The display list | plain data made in Rust and tested natively; the canvas backend is a loop over it |

Not there: anything that keeps history, anything that maps a net of the drawing to a signal of the simulator, a worker, and any way to hold stimulus.

## Confirmed at P0

Run in `rustvue` on Nov 27, 2026.

| Question | Answer |
| --- | --- |
| Does Vite 8 bundle a module worker that loads the same `creda_web` package as the page? | Yes, with `worker: { format: "es" }`. The worker is 11 kB of its own; the one WebAssembly file is fetched once and instantiated twice. |
| How long does a message of a few kilobytes take from worker to page? | 4 kB handed to the worker and back, not copied: 0.03 ms in the middle of 51 trips, in headless Chromium 156. A frame is 16.7 ms, so messages every frame cost nothing that matters. |
| How much history is a million cycles of the counter? | 4,007,823 changes: the clock 2,000,004, `q` and `next` 1,000,001 each, `wrap` 7,813, and four between `rst` and `en`. At 16 bytes a change that is 64 MB. **A cap alone is too little.** Two things for P2, both cheap: a clock's history is not stored, since its period says all of it, which halves this; and a time is stored as its distance from the one before, in 4 bytes. That gives about 24 MB for a million cycles of the counter. |
| Does every net of the drawing stay a named signal after lowering and elaboration? | Yes: for the counter and for a generated grid of 108 gates, every port and net is exactly one public signal with the drawing's own name and width. A test holds it so. |
| Do timers in a worker keep running when the tab is in the background? | **Not tested**: a headless browser has no background. The design does not depend on it: the run loop of P4 will give way between slices by posting itself a message, not by a timer, and a run stops when the page is hidden. To be looked at by hand at P4. |

Seen on the way, and not asked:

- A thousand and two cycles of the drawn counter take 11 ms in the worker, lowering and elaboration included.
- An output that nothing drives is not refused by lowering. Its bits read Z, which is right for four-state logic, but the problems list says nothing about it. It should, by P3, when values are shown.
- A design that is not a circuit is refused with the sentence the problems list already shows.

## Decisions this plan makes

Each is a proposal until confirmed.

| Question | Decision | Why |
| --- | --- | --- |
| Where the simulator runs | in a Web Worker, with its own instance of the WebAssembly package | the page must never wait for it; the system plan says so |
| How values and history reach the page | messages, with buffers handed over and not copied; no shared memory yet | the system plan's choice (b): it stays on stable Rust, and the viewer needs only a few values per pixel column |
| Where the logic lives | a session in Rust with no browser in it, as the editor is; the worker is a thin shell round it | so stepping, history and stimulus are tested natively and with property tests |
| What a session simulates | the project's top module, lowered and elaborated, on the fast engine with zero delay | the engine that runs designs; unit delay and the other engines stay on the command line for now |
| Which module shows values | the top module only | which instance of a lower module is meant is a phase 4 question |
| Stimulus | the inputs of the top module. Each is a value the person sets, or a clock with a period. Kept in a file of the project, `bench.ron`, which is the log of a run: each thing done to an input, and when | the I/O blocks of the system plan are phase 5; inputs are already there and already drawn. One file is both the settings and the run, since settings are steps at time zero |
| Time | whole units, zero delay. A clock's period is in units, 10 unless set. A change made by hand happens now, and does not move time: only stepping, running and waiting do. Where no input is a clock, the page moves time on one unit after each change, so that the next is a separate instant (changed at P1) | every change must be somewhere in the waveform; and a testbench that sets two inputs in one instant could not be played if each set moved time |
| What is recorded | every port and net of the top module, always; probes only choose what is displayed | the system plan's rule: a probe added later still shows everything |
| How history is kept | per signal, a list of times and values, in the worker; a time as its distance from the one before, and a clock not at all, since its period gives every edge. A cap on memory; past it, the oldest history is dropped and the page says so | compression and checkpoints are phase 8. Measured at P0: without these two savings a million cycles of the counter would be 64 MB |
| What the page asks history for | a window of time and a number of pixel columns; it gets, per signal and column, the value and whether it changed within the column | the page never holds the history, only what it draws |
| Probes | records in the module's file, in display order, each naming a port or net and how its value is written; drawn as a small mark on the net | saved with the design and travelling with it, as the system plan asks. Placing a probe as an object with its own position is left until it is wanted |
| File format | version 2, since version 1 readers refuse fields they do not know. Version 1 files open unchanged | the version in `creda.toml` was put there for this |
| The waveform canvas | a display list made in Rust, drawn by the same Canvas2D backend | tested without a browser, as the schematic is |
| An edit while a simulation is open | if only the drawing changed, nothing happens to the run. If the circuit changed, the session is rebuilt, the inputs keep their values, time returns to zero and history is cleared, and the page says so | keeping state across a changed circuit is a research problem; a clear rule is not |
| A design that is not a circuit, or does not settle | no session; the reason is in the problems list, which already shows the first | nothing new to invent |
| Step sizes | one clock edge, one cycle, N cycles, run and pause | delta cycles, single events and run until a condition come later; they need the event engine in the session |

## The session at P1

`creda_live` holds a project's top module in the simulator, what drives each input, and the log of what was done.

| What | How |
| --- | --- |
| An input | zero until set. Set to a value, of 0, 1, X and Z bits, from text: `12`, `0x1f`, `0b1x0z`, `x`. Or made a clock |
| A clock | one bit, with an even period in time units. Low when it is made one, rising half a period later. Set to a value, it stops |
| Time | moves by waiting a number of units, by stepping to the next edge of any clock, or by running cycles of the fastest clock. Every clock edge on the way is applied in order |
| Reset | time zero, registers powered up as X or as zero, inputs keeping what drives them |
| The map | every port and net of the top module, by its ID in the drawing, to its value. Found by name: lowering keeps each name, and a test holds that. No table from lowering was needed |
| The log | each set and each clock, with its time. Written as `bench.ron`, one step to a line |
| Replay | a log played on the same project, natively or in the browser |

`creda play <project> <bench> [--vcd <file>]` plays a bench from the command line, prints the final values, and writes a VCD of the top module if asked. The plan had this as an option of `creda sim`; that command needs a reference VCD to drive from, so a command of its own is cleaner.

A bench file, in full:

```ron
Bench(
  power_up: X,
  until: 2610,
  steps: [
    Step(at: 0, input: "clk", clock: 10),
    Step(at: 0, input: "rst", value: "1"),
    Step(at: 0, input: "en", value: "0"),
    Step(at: 20, input: "rst", value: "0"),
    Step(at: 20, input: "en", value: "1"),
    Step(at: 70, input: "en", value: "0"),
    Step(at: 100, input: "en", value: "1"),
  ],
)
```

This is the sequence of `tests/designs/counter/tb.v`, kept as `tests/projects/counter/bench.ron`.

### Checks

| Check | Result |
| --- | --- |
| The counter driven a step at a time as its testbench drives it | matches the Icarus reference on all 5 ports at all 523 instants, with power-up as X and as zero |
| The small ALU the same way, 400 sets of inputs, starting from X | matches on all 5 ports at all 801 instants, both power-ups. The project is the one the browser drew at N7, now kept as `tests/projects/mini_alu` |
| A log written to its file, read, and played | the same values at every instant as the run it came from, for both designs and both power-ups; and the replay's own log is the same file |
| The kept bench played to a VCD | the VCD reads back as what Icarus has; written twice it is the same bytes; it holds only what changed |
| Stepping | an edge at a time the count goes on at each rising edge and not at the falling; cycles; time between edges; a clock stopped and started with another period; reset |
| What cannot be done | an input that is not there, a value too wide, a clock of several bits or of an odd period, a bench for another design, a project that is not a circuit: each refused with its reason, nothing changed and nothing logged |
| `creda play` | run on the kept bench by `cargo xtask project`, so in CI |
| Sixteen deliberate breaks | fourteen caught. The other two change nothing that can be seen: the simulator's own clock, which zero delay never reads, and a guard that another already makes |

### Left for later

- An input that is both in and out cannot be driven.
- A clock has no phase of its own; it starts low when it is made one.
- A design that stops settling leaves the session where it failed. The page will have to say so and offer a reset, at P4.

## History at P2

A session records what every port and net of the top module is at every time of its run, and answers the three questions the page will ask.

### How it is kept

| What | How |
| --- | --- |
| A signal | the list of its changes, in chunks of up to 1,024 |
| A time | its distance from the first change of its chunk, in 4 bytes; a change further on than that starts a chunk |
| A value | as many bytes as it is wide: one for a signal of up to 8 bits. The X and Z bits, a second plane, only for the values that have any |
| A clock | not at all. The time it became one and its period give every edge, however long it runs |
| An instant | keeps what it ends with: a second change in it replaces the first, and one that goes back to what was leaves nothing |
| The cap | 256 MB unless set. Past it, the chunk that ends first goes, from whichever signal has it, until three quarters is left. The history then starts later than the run did, and says from when |

A change of an eight bit signal takes 5 bytes. P0 reckoned 16 as plainly kept and 12 with the two savings it proposed; packing values by width was the third.

### The questions

| Question | Answer |
| --- | --- |
| The value of a signal at a time | the level of a clock, or what the last change at or before the time left; nothing before the history starts |
| The values of all signals at a time | the same for each; this is what colors the schematic under the cursor |
| A window of time in N columns | for each column, the value at its start and how many changes fall inside it. A count is a difference of two positions in the list, so a column is cheap however much happens in it |
| Every change in order | by time and, within an instant, by signal; this is the VCD |

### Measured

A million cycles of the counter, natively, in release:

| | |
| --- | --- |
| Run and record | 1.2 s |
| The history | 10.0 MB: `q` and `next` 5 MB each, the clock nothing |
| A window of all of it in 1,000 columns | 0.14 ms |
| A window of a thousandth of it in 1,000 columns | 0.13 ms |
| Every signal at a time | under a microsecond |
| Export as VCD | 0.46 s, 47.8 MB of text |

So the cap of 256 MB holds about 25 million cycles of the counter before anything is dropped.

### Checks

| Check | Result |
| --- | --- |
| Against lists looked through from the start every time | 300 random runs: signals 1 to 130 bits wide, values with X and Z, several changes in an instant, jumps further than 4 bytes count, one bit signals made clocks and stopped. Every value, every column of every window and the whole order of changes agree: over 30,000 values and 200,000 columns |
| It found a fault | an input made a clock goes low then, and that was not counted as a change, so an export missed the first rising edge after it. Put right before anything else was built on it |
| The cap | 60,000 changes into a cap of 40,000 bytes: never over, most of the run dropped, and from where the history then starts every value and count is still right. Before that, nothing is said. A cap too small to meet is not met, and nothing breaks. With one signal busy early and another late, it is the early one that goes |
| An instant | set twice, set to the same, away and back, two changes: each leaves what it should, to the byte |
| The session's history against the run | for the counter and the ALU, both power-ups: at every instant of the run and just before the next, every signal is what it was. A signal looked at only afterwards has all of it, which is what a probe added late needs |
| Export | what a session exports is, byte for byte, what its log played again exports, which is the file `creda play --vcd` writes; and that file reads back as what Icarus has |
| Twenty two deliberate breaks | seventeen caught at first. Of the five that were not: two showed code that did nothing, a value kept for a case that cannot arise and a condition wider than it needed to be, and both are gone; two showed tests that were missing, for a clock stopped by hand and for which part goes past the cap, and both are written and now catch them; the last changes a count that nothing can ask for |

### Left for later

- The session reads every signal after every instant to see what changed. That is most of the 1.2 s. The simulator knows what changed; asking it is for P7, with a number.
- A clock that runs over a very long time is that many lines of VCD. Nothing stops an export of it.
- What is dropped past the cap is gone. Getting it back by running again from a checkpoint is phase 8.

## Live values at P3

The Simulate button runs the project's top module in the worker and draws what it carries on the sheet. There is no clock yet; that is P4.

### On the sheet

| What | How it shows |
| --- | --- |
| A one bit wire, and the line of a one bit port | in the color of its value: bright green and thicker for 1, dim green for 0, red for unknown, pale blue for driven by nothing |
| A bus | its own color, as before. Its value is written in hex where it leaves the pin that drives it |
| A port | its value above it: a bit, or hex |
| A hex digit with unknown bits | `x` if all four are unknown, `z` if all are undriven, `X` if they are mixed |
| With Simulate off | the sheet as it always was; the golden display lists have not changed |

### In the page

| What | How |
| --- | --- |
| Simulate | a button at the top right. On, a panel on the right lists every input and output of the top module, and the time |
| An input of one bit | a button in the panel that turns it over; or a press on its port on the sheet |
| An input of several bits | a field in the panel: a number, `0x` hex, `0b` binary with `x` and `z`, or `x`. A press on its port on the sheet goes to the field |
| Time | with no clock, each change by hand moves time on one unit, so each is its own instant in the history |
| An edit to the drawing alone | the simulation goes on untouched |
| An edit to the circuit | the simulation starts again from time zero, each input keeping its value if it is still there and the value still fits |
| A project that is not a circuit | the panel says why, in the sentence the problems list has, and the sheet shows no values; the next edit is tried again |
| Another module on screen | values are on the top module only, and the panel says so |

The worker holds one simulation. The page sends it the project's files, or an input and a value, and gets back the time and what every port and net carries; that answer is the next frame. What counts as the circuit is the modules without their drawing and notes, and which is the top.

An undriven output, seen at P0, is now in the problems list: "8 bits are read and driven by nothing; simulated, they are Z".

### Checks

| Check | Result |
| --- | --- |
| The fifth row of ChipInventor's table, in the browser | on the ALU drawn at N7, with no clock anywhere: `a` and `b` typed, and `y` reads 08; the operation changed, fe, then 06; `b` made 3 and `y` is 00, the output `zero` reads 1 and its wire turns bright green. Read from the panel and from the pixels of the wire |
| How soon | from the key to the frame that shows the result: 18 to 30 ms in headless Chromium, which is the worker's answer and the next frame |
| Unknown in, unknown out | `a` set to `x`: `y` reads xx and the wire to `zero` is red |
| The counter, in the browser | before any clock `q` reads xx and the wire to `wrap` is red; a press on the port `en` on the sheet turns it over and its wire goes from dim to bright; `rst` from the panel the same |
| Edits while simulating, in the browser | a wire removed: the run goes on at the same time. An inverter with nothing on its input: not a circuit, said in the panel, no values on the sheet. Taken back: from time zero, the inputs as they were |
| Simulate off | the sheet and the files are as they were |
| The colors natively | a scene given 1, 0, X and Z draws each one bit wire and port line in its style, leaves buses as they were, writes the eight values where they belong, and with the values taken away is the display list it was |
| A press on an input natively | reported once, only while simulating, only for an input, and not when the port was dragged |
| The session behind the worker, natively | the ALU answers each change at once, X goes through as it should, inputs are kept when a session is opened again, and what cannot be set says why |
| It found a fault | an answer from the worker redrew the panel and wiped a field that was being typed in. A field in use is now left alone |
| Seventeen deliberate breaks | fifteen caught at first. The colors of 0 and 1 swapped was not, since the test counted as many of one as of the other; it now names which wire is which, and catches it. The last asks the module on screen for a pressed input and not the top module, which comes to the same, since only the top module is ever given values |

### Left for later

- Registers power up as X. The choice of zero is in the session and the worker; the page gets it with reset, at P4.
- The values of every signal are sent as text and parsed twice on the way to the sheet. Nothing shows it is slow; P7 measures it with a clock running.
- A net that is one bit wide but whose width could not be worked out is drawn as a bus and gets no color.
- An instance of another module shows nothing inside it. Phase 4.

## Clocks and running at P4

### In the panel

| Control | What it does |
| --- | --- |
| `clock`, beside each one bit input | makes it a clock of period 10, low now; pressed again, a plain input at 0. The period is a field beside it, an even number of time units |
| Edge | to the next edge of any clock |
| Cycle | one period of the fastest clock |
| Cycles, with a number | that many |
| Run, then Pause | until paused, at the speed chosen: 1, 10 or 100 cycles a second, or flat out. The panel shows the cycles a second it is making |
| Reset | time zero, registers as they power up, every input and clock as it is |
| Power up X, or 0 | what registers hold before anything is stored. Changing it resets |

With a clock, a change to an input by hand does not move time. Without one, the stepping controls are off and the panel says what to do.

### How a run goes

The worker runs cycles in slices of about 8 ms, finding by timing how many fit, and gives way between slices by a message to itself, so a request is never kept waiting more than a slice. About once a frame it tells the page where it has got to, and the page draws that. Any request ends a run in hand: a pause, a step, an input changed, a reset. A design that stops settling ends it too, with the reason shown.

A run does not go on behind a page that is not looked at: when the page is hidden it is paused. That takes the place of the limit in cycles the plan gave it; the history's cap is what bounds memory.

### Edits while simulating

| Edit | What happens |
| --- | --- |
| To the drawing alone: a wire, a place, a note | nothing; a run in hand goes on |
| To the circuit | the simulation starts again at time zero and is not running. Each input keeps its value and each clock stays a clock of its period, if it is still there |
| That leaves no circuit | no values, the reason in the panel, tried again at the next edit |

### Checks

| Check | Result |
| --- | --- |
| Stepping the counter, in the browser | a cycle under reset clears it; an edge up counts and the clock's wire is bright, an edge down does not and the wire is dim; a cycle; five cycles: `q` is 00, 01, 01, 02, 07 at times 10, 15, 20, 30, 80 |
| Running while the sheet is moved | flat out, with a pointer event before each of 120 frames: the longest frame 16.7 ms, none late, and the worker made 505,000 cycles a second meanwhile, history and all |
| Pause | the time stops on a whole cycle and stays; `q` is what that many cycles make it, after some millions |
| At a hundred a second | measured between 50 and 150 |
| An edit of each kind during a run | a wire removed and put back: still running, time going on. An inverter with no input: the run ends. Taken back: time zero, not running, the clock still a clock of 10 and `en` still 1 |
| Reset and power-up | as X with no reset, three cycles leave `q` unknown; as zero, 03; Reset returns to time zero |
| What cannot be | a period of 7 is refused in words and the field put back |
| Natively | the same steps on the session behind the worker, with clocks kept across opening again |
| Eight deliberate breaks of that | all caught |

### Left for later

- The worker's run loop, its speeds and the pause on hiding are tested only through the browser test; they have no deliberate breaks against them.
- Whether a browser holds a worker back when its tab is not in front was not tested, as at P0; the run is paused then, so nothing depends on it.
- Speeds are four fixed choices.
- There is no key for stepping.

## Probes and the waveform at P5

### Probes

A probe is a record of the module: an ID, the port or net it is on, and how its value is written. The module's probes are in the order of their rows.

```ron
  probes: [
    Probe(id: "b_k3f9", of: "p_q", radix: Dec),
    Probe(id: "b_m2ae", of: "n_next", radix: Hex),
  ],
```

| What | How |
| --- | --- |
| Put on, taken off | `P` with a wire or a port selected; or the `probe` field of its properties, which also sets how the value is written |
| On the sheet | a small mark on the port, or in the middle of the first stretch of the net's first wire |
| The file | a list after the nets, written only when there are probes. A module without probes is written byte for byte as before there were any |
| The format | `creda.toml` says 2 when any module has a probe, and 1 otherwise: the lowest that holds what the project has. So a version 1 project opens, is edited and is saved as version 1, and the last probe removed makes a project version 1 again |
| Two nets made one | a probe on the net that goes moves to the one that stays, in the same row, unless that has one already |
| A port deleted | its probe goes with it, in the same step |
| The circuit | does not include probes: putting one on does not disturb a simulation |

Four commands: add, remove, move, and set how it is written. Each undoes.

### The waveform

Under the sheet while simulating, with a bar to drag between them.

| What | How |
| --- | --- |
| A row | a probe of the top module: its name, its value at the cursor, and its signal against time |
| One bit | a line high or low, in the colors the wires have; a red box for unknown, a pale line in the middle for undriven |
| A bus | a box for each value it holds, the value written in it where there is room: hex, binary, decimal or signed. A red box where it is all unknown |
| Too much to draw | a filled band. A value held for under three pixels beside another as brief is part of the band, so a clock seen from far off is a band and not a comb |
| A bus opened | by the mark beside its name: its bits under it, one row each |
| The time axis | ticks at round numbers, no closer than 80 pixels |
| The wheel, a drag | zoom time about the pointer; move it |
| Fit | the whole run, and keep up with it as it goes on. Any zoom or drag stops the keeping up |
| A press on the plot | the cursor, on the nearest time unit. With Shift, a marker; the bar shows how far apart they are |
| A press on a name | selects the row. The bar then has how it is written and Remove; Delete does the same |
| A name dragged | to another row: the probe is moved there in the file |

The history is the worker's. The wave says what it needs: these signals, this span, this many columns, the cursor. The worker answers with each signal as stretches of columns that hold the same, and its value at the cursor. Five rows over any length of run are a few kilobytes. The wave is drawn at once with what it has when the view moves, and again when the answer comes. A request for a window does not end a run.

### Checks

| Check | Result |
| --- | --- |
| Golden display lists | the counter's run, five rows, at three zooms: as it opens, every clock edge and every count written; the whole run, the clock a band; close in on the start with a cursor and a marker, where the count is unknown, then zero, then counts |
| Version 1 projects | the counter with probes, and the list taken out of the text, is the counter's file to the byte; the random modules of N1 now have probes among them and still survive their files; a project whose last probe is removed has nothing to save |
| A probe added after a run, in the browser | the counter is run to time 80 with no probes; three are put on; the cursor at 15 reads next 02, q 01, clk 1, and at 8, under reset, q 00. The clock's row is bright high after 15 and dim low after 20, by its pixels |
| Saved and opened again, in the browser | two probes on the ALU, one in decimal: `creda.toml` says format 2 and the module has them in order; the page loaded afresh and the folder opened, the waveform has the same two rows written the same way, and nothing to save. The command line then checks that project and simulates it against Icarus |
| The view, in the browser | the wheel zooms about the pointer, a drag moves time and leaves the cursor, Fit returns |
| Rows, in the browser | written in decimal from the bar; dragged to the top; removed by the button and by Delete; undone; a bus opened |
| Leaving with unsaved probes | the browser asks |
| The pointer, natively | zoom, drag, cursor and marker, select, open, drag to reorder, and what rows keep when they are set again |
| Probes natively | put on three ways, in the file, marked on the sheet, changed, moved, removed, undone to the starting file; following a net; going with a port; files whose probes make no sense refused |
| Random commands of N2 | now with the four probe commands among them |
| Twenty three deliberate breaks | eighteen caught at first. The five that were not each showed a test that was missing: a probe on the net that goes when two are joined, a port taken from under its probe, a view that should stay when the run goes on, and a value at the cursor read an instant late. Each is written, and all twenty three are caught |

### Left for later

- Probes are of the top module only, as values are.
- The rows do not scroll. More than fit in the height are cut off; the bar can be dragged up.
- A row cannot be dragged among the bits of an open bus, only among rows.
- The waveform asks the worker again on every change of view. Measured at P7.
- There are no named sets of probes.

## Cross-probing at P6

The sheet and the waveform are two views of one thing, and each shows what is chosen in the other.

| From | To | What happens |
| --- | --- | --- |
| A press on a row's name | the sheet | the row's net is selected there: every wire of it, and its port if it is a port's. The properties panel is then about that net |
| A wire or port selected on the sheet | the waveform | its row is selected, if it has one: the name in the selection's color and a bar down the edge of the row. A wire with no probe, or nothing selected, selects no row |
| The cursor, anywhere but the present | the sheet | the sheet shows what every signal carried at the cursor's time, wires and written values alike. The simulation panel says so, with the time, and its own values stay those of the present |
| Now, in the panel | both | the cursor goes and the sheet is live again |

Several wires of one net, selected together, count as that net: the properties are the net's and `P` puts a probe on it. Wires of two nets do not.

The sheet's past comes from the worker, which is asked for every signal at a time; that does not end a run. So a run can go on while the sheet stays at the cursor. A cursor put at the very end of the run is the present.

### Checks

| Check | Result |
| --- | --- |
| Row to sheet, in the browser | the name of `next` pressed: its wire is in the selection's color on the sheet, by its pixels, and the panel is about net next. The name of `q`: its port and all three of its wires |
| Sheet to row, in the browser | the clock's wire pressed on the sheet: the bar at the edge of the row `clk` is in the selection's color, by its pixels, and no other row's is. A wire with no probe: no bar |
| Cursor to sheet, in the browser | now, at 80, the wires of `clk` and `rst` are dim. With the cursor at 17 the clock's wire is bright; at 8 so is `rst`, which was held then. The panel says which time the sheet shows, and still reads time 80 and `q` 07 itself |
| A step while looking at the past | the run goes on to 90 and `q` to 08; the sheet stays at 8 |
| Now | both wires dim again, the note gone, no cursor |
| The cursor at the end | is the present: no note |
| Natively | a signal selected whole; what a selection is, for one wire, several of one net, wires of two nets, a wire and an instance; values at a time, past the end, at the instant of a change |
| Nine deliberate breaks | eight caught at first. The ninth drew the bar on every bit of an open bus as well as on its row; a test now holds that it is on the row only |

### Left for later

- A row's name pressed leaves whatever tool was in hand for Select.
- The sheet is not scrolled to bring the selected net into view.
- While the sheet shows the past, a press on an input still changes it now, which the sheet does not then show.

## End to end at P7

### The run, out of the page

Two buttons in the simulation panel hand the run over as files.

| Button | The file | What it is |
| --- | --- | --- |
| Save VCD | `<top>.vcd` | every port and net of the top module from time zero to now, as `creda play` writes it; GTKWave and Surfer read it |
| Save bench | `bench.ron` | what was done to the inputs and when, the power-up, and the time reached: the stimulus of the run, which `creda play <project> bench.ron --vcd <file>` plays again |

Both read the worker's session and end nothing: a run in hand goes on.

`creda same <project> <vcd> --ref <reference> [--scope tb.dut]` is new. It compares two VCD files on every port of the project's top module, at every instant at which either file has a change to one of them. The two may count time in different units and name the design by different scopes. It fails at the first difference and says what it is. (`creda compare` could not do this: it runs a simulation of its own, driven from the reference.)

### The exit criteria

`cargo xtask ci` does this each time, in `web/tests/end.mjs` and after it:

| Criterion | How it is checked | Result |
| --- | --- | --- |
| 3 | A headless browser opens the page on the counter, makes `clk` a clock, and goes through the sequence of `tb.v` with the panel's buttons: `rst` held for two cycles, counting for five, idle for three, counting for 250, one more. It reads `q` and `wrap` at each point the testbench prints them, and they are what `expect.log` has. It presses Save VCD. `creda same` then compares that file with Icarus Verilog's | the same: 5 ports at 523 instants, to 2,610 ns |
| 4 | The browser presses Save bench. `creda play` plays that file on the project from the command line and writes a VCD | the same file as the page saved, byte for byte |
| 8 | The browser measures frames while a simulation runs flat out, and while a waveform of a million cycles is zoomed and panned; the tables below. The test fails if any frame is as long as two, or more than one in a hundred is over 25 ms | 60 frames a second throughout, no frame over 16.7 ms |

The bench the page saves has six steps where the one kept in `tests/projects/counter` has seven: the kept one sets `en` to 0 at the start, which in the page it already is. They play to the same VCD.

### The session, made faster

Measuring the 2,000 block design showed the simulator was not what took the time. After every instant the session read every signal of the top module as a value, to see which had changed, and the history built two more values for each change it recorded. Now a signal that is the whole of one of the simulator's, of 64 bits or fewer, is looked at as two words, with no value built, and recorded from those words.

Natively, in release, a clock and nothing else driven (`cargo run --release -p creda_live --example perf`):

| Design | Before, cycles a second | After | The simulator alone |
| --- | --- | --- | --- |
| The counter, counting | 900,000 | 6,700,000 | 6,550,000 |
| 2,000 blocks with registers, every net changing every cycle | 3,100 | 19,800 | 40,300 |

What is recorded is the same, to the byte. A million cycles of the counter now take 0.15 s to run and record, where P2 measured 1.2 s.

### The designs measured

- **The counter** of `tests/projects`, reset and then counting: 7 signals, 2 of them 8 bits wide and changing every cycle.
- **2,000 blocks with registers**, made by rule (`creda_schem::generate::registers`, and `?registers=50x40` in the page): 40 rows of 50 blocks, every fourth a register on one clock and the rest inverters, the first register of each row fed its own output inverted. 520 registers, 1,480 inverters, 2,001 signals. Every net changes on every rising edge, which is the most a design of that size can do: 2,000 changes a cycle. It has no reset, and is run powered up as zero.

### Measured in the browser

Headless Chromium in the `rustvue` container, a viewport of 1280 by 720, frames at 60 a second. Each row is 300 frames, with a pointer event sent before each.

While running flat out, the sheet dragged round a circle the while:

| Design | Frames a second | Frame, median ms | Longest | Frames over 25 ms | Cycles a second in the worker |
| --- | --- | --- | --- | --- | --- |
| The counter | 60.0 | 16.7 | 16.7 | 0 | 4,450,000 |
| 2,000 blocks with registers | 60.0 | 16.7 | 16.7 | 0 | 13,200 |

P4 measured 505,000 cycles a second on the counter; the difference is the session, above. On the 2,000 blocks the page is sent all 2,001 values every frame and draws them, and still makes every frame.

A waveform of a million cycles of the counter, three rows (`clk`, `q`, `next`). The run took 0.4 s in the worker. For each frame the waveform is drawn at once where the hand has put it, the worker is asked for what is now in view, and it is drawn again with the answer:

| What | Frames a second | Longest frame, ms | The worker's answers in 300 frames | Answer, median ms | Longest | Drawing, median ms | Longest |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Zoom, from all of it to single cycles and back | 60.0 | 16.7 | 301 | 2.6 | 7.2 | 0.22 | 0.74 |
| Pan, all of it in view | 60.0 | 16.7 | 302 | 3.0 | 3.7 | 0.17 | 0.75 |
| Pan, 2,000 cycles in view | 60.0 | 16.7 | 301 | 2.3 | 3.0 | 0.14 | 0.34 |
| Pan, 16 cycles in view | 60.0 | 16.7 | 301 | 2.8 | 3.8 | 0.28 | 0.84 |

An answer is from the request leaving the page to the waveform drawn with it: every frame's request is answered within that frame.

### Memory

| | The history | The worker in all |
| --- | --- | --- |
| A million cycles of the counter | 9.6 MB | 11 MB |
| The counter left running flat out | 256 MB at most, reached after about 27 million cycles, 6 seconds | 226 MB at 220 MB of history |
| The 2,000 blocks left running flat out | 256 MB at most, reached after about 27,000 cycles, 2 seconds | 276 MB |

Past the cap the oldest of the history goes, and the panel says from what time it now starts. So a long run of a busy design keeps only its last stretch: about 27,000 cycles of the 2,000 blocks. That is the limit phase 8's compressed history is for. A WebAssembly memory does not shrink, so the worker keeps what it took until Simulate is turned off and on.

The simulation's state says what the history takes, where it starts and what the worker has taken; the page shows the second when it is not zero.

### Also changed

- A value typed as hex may be as wide as the input. It was held to 64 bits; binary was not.

### Checks

| What | Where |
| --- | --- |
| The generated registers are sound, drawn whole and a circuit, at four sizes; every net changes on every rising edge and on no other, and powered up as X stays X | `generate.rs`, `tests/session.rs` |
| A signal of 100 bits has its history as a narrow one does, X among its values, set twice in an instant and set to what it was | `tests/session.rs` |
| Two taps of one bus each have the history of their own bits, and a change to a bit outside is no change to them | `tests/session.rs` |
| Two VCD files in different units and scopes are found the same; the first difference is told, a change one instant late among them; a name missing or of another width is refused | `creda_wave/src/same.rs` |
| The run as the page hands it over: the VCD's scope and last lines, the bench's steps, and the bench played writes the same bytes | `creda_web/src/live.rs` |
| All of the table of exit criteria | `web/tests/end.mjs`, `cargo xtask web` |

Deliberate breaks: 19, each made, the tests run, and undone. 16 were caught at first.

- Two took away the handling of a signal that is some bits of a wider one, in the quick look at a signal. No drawn design makes such a signal: a tap is a block with an output of its own. The handling is gone; only a whole signal is looked at quickly, and anything else is read as before.
- One made the state say the history takes nothing. A test now holds that it says what it takes.
- One, in the browser, swapped the two files the worker hands over; `end.mjs` failed on both.

### Left for later

- The page has no way to load a bench and play it; the command line has.
- Save VCD writes the whole history as one text in memory. A history at its cap is over a gigabyte of VCD, more than a page can hand over; a range to save, or a compact format, is phase 8.
- Frames were measured in a headless browser with no display. On a real screen the drawing costs the same, but compositing does not, and that is not measured here.
- Running in a tab that is behind another is still not tested: a run is paused when the page is hidden.

## Design

### The session

A new crate, `creda_live`, with no browser in it. A session is built from a project and holds the simulator, the map from the drawing to it, the stimulus and the history.

- **The map.** For each port and net of the top module, by ID, the simulator's signal. Built during lowering, which already names every net; lowering gains a table of what it named.
- **Stimulus.** For each input: a value, or a clock with a period and a phase. Setting a value pokes it and settles. A clock is not free running: it moves only when the session is told to step or run.
- **Stepping.** One edge moves time to the next change of any clock, applies it and settles. A cycle is two edges of the fastest clock. Run does edges until told to stop or until a count is reached, in slices short enough that the worker can answer a message between them.
- **The log.** Every change made by hand is kept with its time. The log and the clocks together are the whole stimulus of a run; saved, they replay it exactly, natively or in the browser.
- **Reset.** Back to time zero with power-up as X or as zero, inputs kept, history cleared.

### History

Per recorded signal, the times at which it changed and the values it took. Three questions are asked of it:

- the value of a signal at a time, by binary search;
- the values of every recorded signal at a time, for coloring the schematic under the cursor;
- a window drawn into N columns: per column, the value at its start and whether anything changed inside it. A column where something changed is drawn as a filled band, which is what makes a million cycles drawable.

Export writes a VCD through the writer `creda_wave` has.

### The worker and its protocol

The worker owns one session. The page sends it small messages and it answers; nothing blocks.

| Page to worker | Worker to page |
| --- | --- |
| open these project files | opened, or why not |
| set an input, make it a clock | the values of every recorded signal now, and the time |
| step an edge, a cycle, N cycles; run; pause; reset | the same, at most once a frame while running, with cycles a second |
| a window of history, for these signals and this many columns | the columns |
| the values at a time | the values |
| export | the VCD, and the stimulus log |

The page holds only the latest values, the latest window and the run state. Vue holds the run state, the time and the cursor, as the system plan says.

### Values on the schematic

The scene takes an optional set of values and draws with them:

- a one bit wire is colored by its value: green 1, dark 0, red X, blue Z, as the system plan fixes;
- a bus keeps its color and gets its value written beside the pin that drives it, in hex unless its probe says otherwise;
- an input port of the top module can be pressed: one bit toggles, a bus opens a field to type in;
- an input made a clock is marked as one.

With no session there are no values and the schematic draws as it does now. The golden display lists of phase 2 do not change.

### The waveform view

A second canvas under the schematic, with a divider to drag. One row per probe, in the file's order.

- One bit signals as a line at two levels, with X and Z drawn so they cannot be mistaken for either.
- Buses as a band with the value written where there is room, in hex, binary, decimal or signed.
- A bus opens into its bits.
- The wheel zooms time about the pointer; a drag moves it. A time axis along the top.
- A cursor that follows a press, and a second marker with the time between them.
- Rows are reordered by dragging and removed with Delete; both are edits to the module, undone like any other.

Names for values, such as an ALU's operations, wait for the blocks that give them in phase 5.

### Cross-probing

- A press on a row selects its net: the wires of that net are drawn selected on the schematic.
- A wire selected on the schematic marks its row, if it has one. A key or a button adds a probe for what is selected.
- While the cursor is anywhere but the present, the schematic shows the values of the cursor's instant and says so, since it is no longer live.

## Crates

```
crates/
  creda_live/      new: the session, stimulus, the log, history and its
                   queries. Depends on creda_schem, creda_core, creda_sim
                   and creda_wave. No browser.
  creda_schem/     lowering gains the table from the drawing's IDs to
                   signal names; the scene takes values; probes in the
                   model and the file; the waveform display list
  creda_web/       gains the worker's entry points and the waveform
                   bindings
  creda_cli/       `creda sim <project> --bench <file>` replays a
                   stimulus log
web/               a worker, run controls, the waveform canvas
```

## Milestones

Each ends in a check that either passes or does not.

| Milestone | Status |
| --- | --- |
| P0 | done Nov 27, 2026 |
| P1 | done Nov 27, 2026 |
| P2 | done Nov 27, 2026 |
| P3 | done Nov 27, 2026 |
| P4 | done Nov 27, 2026 |
| P5 | done Nov 27, 2026 |
| P6 | done Nov 27, 2026 |
| P7 | done Nov 27, 2026 |

**P0. A worker.** The simulator loaded in a Web Worker by the page, a message there and back. The questions under "To confirm" answered and written into this document.
*Done when* `cargo xtask ci` runs a browser test in which the worker simulates the counter of `tests/projects` for a thousand cycles and the page shows the value of `q` it reports.

**P1. The session.** `creda_live` with the map, stimulus, stepping, the log and reset. `creda sim` on a project with a bench file.
*Done when* a native test drives the counter through the sequence of its testbench and matches the Icarus reference on every port at every instant; the same for the small ALU; and a log saved and replayed gives the same values at every instant.

**P2. History.** Recording, the three queries, the memory cap, VCD export.
*Done when* a property test finds the windowed query equal to a plain scan for random histories and windows; the VCD a session exports equals the one `creda sim` writes, byte for byte; and a million cycles of the counter are recorded inside the cap, with the size written here.

**P3. Live values.** The worker protocol for opening, setting inputs and reading values. Values in the scene. Inputs that can be pressed.
*Done when* a browser test changes the inputs of the small ALU with no clock and reads the new result from the pixels and labels of the schematic by the next frame, and a native test shows the scene's colors for 0, 1, X and Z.

**P4. Clocks and running.** An input made a clock. Step an edge, a cycle, N cycles. Run, pause, reset, power-up as X or zero. The rule for edits during a run.
*Done when* a browser test steps the counter and sees `q` count; runs it while panning the schematic with no late frame, measured; pauses and finds the time the worker reports; and makes one edit of each kind and sees the run kept or restarted as the rule says.

**P5. Probes and the waveform.** Probes in the model, the file at version 2, the waveform display list, rows, radix, zoom and pan in time, the cursor.
*Done when* golden display lists match for a known history at several zooms; version 1 projects open unchanged; a probe added after a run shows all of it; and a project saved and reopened has the same rows.

**P6. Cross-probing.** Row to wire, wire to row, the cursor to the schematic.
*Done when* a browser test does each and reads the result from the pixels of the other view.

**P7. End to end.** The counter driven from the page through its testbench's sequence, exported, and compared with Icarus and with the command line. Measurements: cycles a second in the worker on the counter and on a generated design of 2,000 instances with registers; frames while running; frames panning a waveform of a million cycles; memory.
*Done when* exit criteria 3, 4 and 8 hold and the numbers are in this document.

P1 and P2 need no browser and can go before or beside P0. P3 needs P0 and P1. P5 needs P2. P6 needs P3 and P5.

## Risks

| Risk | What limits it |
| --- | --- |
| Lowering or elaboration merges or drops nets, so some wires have no signal | asked before P0; if so, the table maps a wire to whatever signal carries its value, and a test checks every net of every test project has one |
| History of a long run fills memory | the cap, and the measurement at P2; blocks and compression are already planned for phase 8 and can come forward |
| Messages every frame are too slow | only the values of one module are sent, a few kilobytes; measured at P0. Shared memory is the fallback, and the page is already isolated for it |
| Restarting on every circuit edit is annoying | it is at least predictable; the inputs and the probes survive, and a replay of the log to the old time can be added if wanted |
| A run started and forgotten burns a core | a run has a limit in cycles unless the person lifts it, and stops when the tab is hidden |
| Format version 2 | version 1 still reads; `creda fmt` rewrites a project in the new form only when asked |
| The fast engine has no unit delay | glitches are not shown in phase 3; the event engine can be put behind the same session later |

## Not in phase 3

- Stepping by delta cycle or by event, and running until a condition.
- Unit and cell delays in the page.
- Values inside the blocks of a hierarchy, and probes on them.
- Named sets of probes.
- Names for values, disassembly, decoders.
- Checkpoints, rerunning to recover what was not recorded, compressed blocks, FST.
- Switch, LED, display and clock blocks on the sheet.
