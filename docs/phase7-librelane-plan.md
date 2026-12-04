# Phase 7 (plan): from a schematic to a chip layout, with LibreLane

The aim: a design drawn in CReda goes through an open ASIC flow to a layout (GDS) on an
open PDK, and the result is shown to do what the schematic does.

The flow is [LibreLane](https://github.com/librelane/librelane), the successor to
OpenLane 2. It runs Yosys, OpenROAD, Magic, KLayout and Netgen through its `Classic`
flow, from a `config.json`:

    python3 -m librelane --pdk-root ~/.ciel path/to/config.json

PDKs come through Ciel (sky130A by default; gf180mcuD; IHP SG13G2 has shuttle
templates). This plan pins one LibreLane release and one PDK build, and records both
in the repository.

Status: L7.2 done (first, to try the server with the four-bit adder); F1 done (the runs in the page); F2 done (a run started from the page); F3 done (the layout in 2D); F4 done (the layout in 3D); the rest to come.

## Decided

- **PDK:** sky130A.
- **LibreLane** runs as a server of its own, in Docker on the host:
  `librelane_server`, from `ghcr.io/librelane/librelane:3.0.17`, reached from the
  container at `http://192.0.2.10:8080` (see `docs/librelane-server-api.md`). CReda sends
  it a job (the top's name, the Verilog files, the config, the PDK), follows its log, and
  takes back its archive: the GDS, the netlists, the metrics and a picture. Nothing of
  LibreLane is installed in the container.
- **Target:** the Caravel harness on sky130, as ChipInventor's chips are and as
  ChipFoundry's shuttles take: a design hardened as the user project, inside
  `user_project_wrapper`, on its Wishbone bus, logic analyzer probes and GPIOs.
- **Memories:** large `ram` and `rom` blocks become the SRAM macros of the PDK, placed as
  macros by the flow; small ones stay flip-flops.

## What exists, and what is missing

- A design is held as modules of blocks, and lowered to cells for simulation. Imported
  Verilog comes in through Yosys.
- **Missing: Verilog out.** Nothing writes a drawn design as Verilog, and LibreLane
  starts from Verilog. This is the first step.
- **Missing: the tools.** Yosys and Icarus are in the container; LibreLane, OpenROAD,
  Magic, KLayout, Netgen and a PDK are not.

## Milestones

| | What | Checked by |
| --- | --- | --- |
| L7.1 | **Verilog out.** `creda verilog <project>` writes each module as plain synthesizable Verilog: ports, wires, one `assign` or `always` per cell, instances of the project's modules, memories with their contents by `$readmemh`. Names kept from the drawing, so a path in the reports leads back to the sheet. Also "Save Verilog" in the page. | Every kept design and project, and the library, written out, read back by Icarus, and simulated with the same benches: the same VCD. Yosys `equiv_*` between the written Verilog and the cells, where it can prove it. |
| L7.2 | **The server.** A client of the LibreLane server in CReda: a job sent, its status and log followed, its archive taken and unpacked; `cargo xtask flow-doctor` says whether the server answers and which LibreLane and PDK it has. | A small design sent, run to GDS, and its archive read back, from the command line. |
| L7.3 | **A run from a project.** `creda harden <project>` writes `harden/<top>/config.json` (`DESIGN_NAME`, `VERILOG_FILES`, `CLOCK_PORT`, `CLOCK_PERIOD`, die size or utilisation, PDK) from the project and a few settings kept in `creda.toml`, runs the Classic flow, and keeps its run folder. | The ALU demo and the counter hardened on sky130A with no DRC, LVS or antenna errors, and timing met at the period asked. |
| L7.4 | **What came out, said plainly.** The run's metrics and reports read into a summary: area and cell count, worst slack and the path that has it (named by schematic instance), power, DRC, LVS and antenna counts. Shown by the command line, and kept as JSON for the page. | Reports of known runs read back to known numbers; a run made to fail timing names its path in the sheet's names. |
| L7.5 | **The chip does what the drawing does.** The netlists after synthesis and after routing, with the PDK's cell models, simulated in Icarus with the bench of the project; the VCD compared with CReda's, as for every design now. | The demo and the counter matched at gate level after routing. |
| L7.6 | **In the page.** The page cannot run the flow, so it shows a run's results: the summary, the worst path lit on the schematic, and the layout drawn from the GDS (read in Rust, drawn by layer on the canvas, panned and zoomed like the sheet). | A browser test opens a kept run, shows its summary, lights its path, and draws its layout. |
| L7.7 | **Memories as macros.** A `ram` or `rom` past a size becomes a sky130 SRAM macro in the Verilog written out, with the flow told to place it; its behaviour in CReda is unchanged. | A design with a large memory hardened with the macro in it, and matched at gate level with the macro's own model. |
| L7.8 | **The target: Caravel.** `creda caravel <project>` puts the design in `user_project_wrapper`: its ports to the Wishbone bus, the logic analyzer probes and the GPIOs as the project says; hardened to the wrapper's size and pins; checked as ChipFoundry's precheck checks. | The demo in the wrapper, hardened, passing the precheck locally, and matched at gate level. |

Each milestone ends with deliberate breaks, `cargo xtask ci`, and a commit. Flow runs
take minutes, so the hardening checks (L7.3, L7.5) run behind their own command, as the
Icarus suites run behind `cargo xtask blocks`.

## Decided earlier, kept for the record

1. **PDK.** sky130A is LibreLane's default, and what Tiny Tapeout and most examples
   use. gf180mcuD and IHP SG13G2 can follow; for LibreLane that is mostly configuration.
2. **How LibreLane is installed.** Nix inside the incus container is recommended by
   LibreLane, and needs no Docker. The other way is Docker with `--dockerized`, which
   inside incus needs nesting turned on and a non-root docker group. Pip alone is
   "not recommended": it brings none of the tools.
3. **Tiny Tapeout as the goal (L7.7).** It makes "a chip" concrete and affordable to
   fabricate, but ties the top's ports to the tile's 8 inputs, 8 outputs and 8
   bidirectional pins.
4. **Memories.** Small `ram` and `rom` blocks become flip-flops in the flow. Large ones
   would need SRAM macros (DFFRAM or OpenRAM); left out unless you want them.

## Not in this plan

- Analog, mixed-signal, or custom cells.
- Running the flow in the browser.
- Floorplanning by hand: the flow's own floorplan is used, with die size or utilisation
  as the only knobs.
- LibreLane's `Chip` flow (pads and a full chip top); `Classic` hardens a macro, which
  is what a Tiny Tapeout tile or a block of a larger chip is.

## L7.2: done, the server

Done before L7.1, to try the server with Verilog as it is: the four-bit adder of
`tests/flow/adder4` (`adder4.v`, and `job.json`, a job as the server takes it).

`creda_flow`, a crate of its own: plain HTTP/1.1 over a socket (chunked or not; the log a
line at a time as it comes), the server's calls (health, jobs, a job sent, its status, its
log followed to its `end` event, its archive), and the archive read: gzip by `miniz_oxide`,
tar by hand, with ustar's prefix and pax's and GNU's long names. A path in an archive that
would leave its folder is refused. No other new dependency.

    creda flow doctor
    creda flow run [FILES...] [--job JOB.json] [--top NAME] [--set KEY=VALUE]... [--pdk PDK]
                   [--out DIR] [--quiet]

The server is `CREDA_FLOW_SERVER` if set, with `CREDA_FLOW_TOKEN` for a server that asks
for one (as a bearer token, and on the log's URL), from the environment or `.env`; else
`http://localhost:8080`. `run`
sends the job, prints the log (with `--quiet` only the flow's steps, `Running '...'`, and
errors), unpacks the results into `DIR/<id>`, prints the metrics a run is judged by, and
fails unless the run is clean: no DRC, LVS or antenna errors, and setup and hold met.

| Check | Where |
| --- | --- |
| The client against a server of its own: a job sent, its log in chunks broken mid-line read to its end and no further, its status in chunks, its archive unpacked; an error said as the server says it; an archive's path outside its folder refused; gzip with a file name, tar with a prefix and with a pax name; the summary and the verdict on a run | `cargo test -p creda_flow`, in `ci` |
| The adder sent to the real server as its job file has it: hardened on sky130A in about 30 seconds, clean, 124 cells, setup slack 1.888 ns, its GDS, netlist, picture and metrics taken back | `cargo xtask flow` (needs the server; not in `ci`) |

Deliberate breaks: 15. Twelve caught at once; a chunked response read whole was not tested
(two missed), and is now; one, a log read that went round for ever, was caught by its
time, which the runner had counted as passing.

## Plan: the flow in the page (L7.6, brought forward)

From the user's list (item 2), as the user laid it out. A plan only; nothing built yet.

### The view

A "Flow" view in the page, with these parts:

- **Runs.** The server's runs, newest first: name, design, PDK, status, run time, size,
  and the headline numbers. Filter by design, name, status. A run is picked here, and
  everything below is of the picked run. Several runs can be on the server at once.
- **Start.** The flow's type (**LibreLane** or **FPGA**), the top, the files, the
  config (clock port and period, die size or utilisation), the PDK, and a name. Start
  sends it; the log then scrolls past as it runs, and the run joins the list.
- **Log.** The run's log, live while it runs (following to the end), whole after. Steps
  (`Running '...'`) to jump between; warnings and errors marked.
- **Summary.** Clean or not, and why: cells, area, die, setup and hold slack (worst, and
  the nine corners), power, DRC, LVS, antenna. The reports (synthesis, floorplan,
  signoff, timing, run time) to open.
- **Files.** The run's file index as a tree of folders and files, with sizes. Any file
  can be opened as text in the page (logs, reports, Verilog, DEF, SDC, JSON) or saved.
- **2D.** The layout drawn by layer, from the GDS, with the list of its layers by name
  and purpose (`nwell.drawing`, `tap.pin`, `met1.drawing`, `met1.label`, ...), each one
  hidden or shown, with its colour. Panned and zoomed like the sheet. The 2D image (the
  run's `top.svg`, in `results/` or at the top; for a LibreLane run without one,
  `final/render/top.png`) shown beside it.
- **3D.** The same layers stacked at their heights and thicknesses, the camera turned,
  moved and zoomed to see from any angle; layers hidden and shown as in 2D.
- **Download.** The picked run's archive, or one file.

### The API, mapped to what asks for it

Seven calls are the server's own (`docs/librelane-server-api.md`); the rest (`/healthz`,
`/storage`, `/outputs`, `/reports`, `/netlist`, `/sdf`, `/archive`) are shortcuts.
**Decided: the seven, and three shortcuts** for what the server knows that CReda should
not have to work out: `/outputs` says where the key results are (the GDS, DEF, netlist,
render, metrics, and the SDF, lib and SPEF of each corner), not searched for among 1200
paths; `/netlist` gives the final netlist whatever the design is called; `/sdf?rc=&process=`
gives a corner's SDF without CReda making up its folder's name. The rest
(`/healthz`, `/storage`, `/reports`, `/archive`) are not used: everything else a run made
is a file in its index, read the one generic way. In the adder's index: `flow.log`, `job.json`, `status.json`,
`project/src/...`, `reports/...` (synthesis, floorplan, signoff, timing per corner, run
time, warnings, errors), every step's folder under `project/runs/run/`, and the results
under `project/runs/run/final/`.

| Part of the view | Request |
| --- | --- |
| Runs list; server alive (the list answers) | `GET /api/runs?design=&user=&status=&name=&limit=&offset=` |
| Start (LibreLane or FPGA) | `POST /api/runs` `{design_name, name, files:{name:source}, config:{...}, pdk}`. Files flat, `.v .sv .vh .svh .sdc .cfg`. The FPGA type is **not in the API yet**: it needs a field (`flow: "librelane" \| "fpga"`). |
| Status, summary, corners | `GET /api/runs/{id}`: status, metrics, timing per corner, run time, size. Polled while running, until the log ends. |
| Log, live and after | `GET /api/runs/{id}/log` (SSE, to `event: end`); the same call gives a finished run's whole log. |
| File index | `GET /api/runs/{id}/files?prefix=`, drawn as a tree; `?prefix=reports/` for the reports. |
| Any file opened or saved | `GET /api/runs/{id}/files/{path}`: shown as text if it is text, else offered to save. |
| Reports | `files/reports/{path}`, e.g. `reports/synthesis/stat.rpt`, `reports/timing/summary.rpt`. |
| Where the key results are | `GET /api/runs/{id}/outputs` |
| 2D and 3D | `files/{outputs.gds}`, and `files/{outputs.def}` for names. |
| 2D image | `files/results/top.svg` or `files/top.svg` if the index has one (none in the adder's LibreLane run; presumably the FPGA flow's), else `files/{outputs.render}`. |
| Netlist, SDF (later, L7.5) | `GET /api/runs/{id}/netlist?powered=`, `GET /api/runs/{id}/sdf?rc=&process=` |
| Download | A run picked, then files or folders picked in its index (all of it, `final/`, `reports/`), fetched one by one and zipped in the page (`creda_web` has a zip writer). |
| Delete a run | `DELETE /api/runs/{id}`: finished runs only; asks first. |

The command line moves to the same calls: `creda flow doctor` asks for the runs list,
`creda flow run` fetches `final/` and `reports/` file by file in place of the archive
and names the key results from `/outputs`,
and `/api/jobs` becomes `/api/runs`. The archive code (gzip, tar) is dropped, and
`miniz_oxide` with it from `creda_flow`.

Auth, when on: `Authorization: Bearer <token>` on `fetch`; `?token=` on the log's
`EventSource`, which cannot send headers. The server's address and token are settings of
the page (default `VITE_FLOW_SERVER` from `.env`, else `http://localhost:8080`).
The server already sends CORS and `Cross-Origin-Resource-Policy: cross-origin`, so the
page, under COOP and COEP, can call it directly.

### What the page needs that the server does not give

- **Layer names.** A GDS has numbers (layer 68, datatype 20); `met1.drawing` comes from
  the PDK's layer map. sky130A's map (and colours from its KLayout `.lyp`) kept in CReda.
- **Layer heights.** 3D needs each layer's height and thickness: sky130A's stack
  (wells and diffusion, poly, li1, met1 to met5, and the vias between) kept in CReda as
  a table. Layers with no height (labels, pins, boundaries) drawn flat on their metal.
- **The FPGA flow** on the server (see Start above).

### Milestones, as proposed

| | What | Checked by |
| --- | --- | --- |
| F1 | The calls in Rust (`creda_flow`, the command line moved to them) and in the page: the runs list, a run picked, its summary, reports, log, file index and any file opened; download. | `cargo test -p creda_flow` against the stand-in server, grown to the new API; a browser test against it; the adder's run by hand. |
| F2 | Start from the page: LibreLane now, FPGA when the server has it; the log scrolling past live; the run joining the list. | A browser test with the stand-in server's log in pieces; the adder started by hand on the real one. |
| F3 | 2D: the GDS read in Rust, drawn by layer, the layer list with names and hiding; the 2D image beside it; names from the DEF under the mouse. | The adder's GDS: polygons by layer as KLayout counts them; every DEF component found; a layer hidden is gone from the canvas. |
| F4 | 3D: the layers stacked, the camera turned, moved and zoomed; layers hidden. | A browser test: the camera moved, a layer hidden; the adder's stack checked against the table. |

The worst path lit on the layout and the schematic (the old R4) follows, now the reports
come from the server.

## F1: done, the runs in the page

`creda_flow` moved to the server's `/api/runs` calls and the three shortcuts; the archive
and its gzip and tar reading dropped, with `miniz_oxide` from the crate. The command line:

    creda flow doctor                      the server answers, and its runs counted
    creda flow runs [--design] [--status] [--name] [--limit]
    creda flow files ID [--prefix P]
    creda flow get ID PATH [--out FILE]
    creda flow delete ID
    creda flow run ... [--name NAME]       results as files: final/ and reports/

The page: a **Flow** button over the sheet (or `?flow=URL`), the server and token kept in
the browser. Runs listed and filtered (by the server), one picked:

- **Summary:** clean or not and why (`creda_flow`'s own verdict, through WASM), the
  numbers as the command line says them, timing at every corner, the picture, the
  reports to open, and all the metrics, filtered by name.
- **Log:** followed with `EventSource` to its `end` and closed then (left open, it would
  connect again and send the whole log twice); by steps (`Running '...'`), the last step
  and any with an error open, a closed step's lines not drawn; errors and warnings
  counted and marked; kept to its end as it comes.
- **Files:** the index as a tree with sizes; a file opened as text, a picture shown, other
  bytes offered to save; folders and files ticked and downloaded as one zip, fetched four
  at a time and zipped by `creda_web`'s writer.
- **Delete,** for a finished run, after asking.

The real server's `metrics.json` is written by Python, with bare `Infinity` for a slack
with no path: not JSON. Read leniently, as the strings they are. ABC's "Error: The
network is combinational" is not an error of the run: errors are counted as LibreLane and
OpenROAD write them, in capitals.

| Check | Where |
| --- | --- |
| The client against a stand-in server: a run sent with its name, its log in chunks to its end, its status with its name, design, PDK, run time and size, the runs filtered, the files listed, a binary file and a chunked one read, the outputs, the netlist with and without power, an SDF by corner, a run deleted and one refused, errors as the server says them | `cargo test -p creda_flow`, in `ci` |
| The verdict and the zip through WASM | `cargo test -p creda_web`, in `ci` |
| The view in a browser against a stand-in in Node, cross-origin with CORS and CORP: runs listed, filtered by asking, a run's verdict, numbers, corners, reports, picture, all metrics with `Infinity`; the log by steps to its end, asked for once, errors and warnings marked, a step opened; the tree, a text, a picture, bytes; three files zipped and read back by Python byte for byte; a failed run said, deleted after asking; a server not answering said | `web/tests/flow.mjs`, in `ci` |
| The adder sent to the real server and taken back file by file, in the run list, one file read alone the same | `cargo xtask flow` (needs the server) |
| By hand against the real server: 6 runs, the adder clean, 300 metrics, 9 corners, 191 reports, a log of 8798 lines in 79 steps read in a tenth of a second, 1226 files | |

Deliberate breaks: 22. Twenty-one caught at once. The log left open when it ended was
missed: a browser connects again only after some seconds, and the test waited less. The
stand-in now asks for a retry within 50 ms (`retry: 50`, as SSE allows), and it is caught.

## F2: done, a run started from the page

**New run** beside the runs list opens a form:

- **Flow:** LibreLane, or FPGA, which stays greyed out until the server's `POST /api/runs`
  has a field to say which flow.
- **Files:** added from the disk (only the kinds the server takes: `.v .sv .vh .svh .sdc
  .cfg`; others named and left out), the project's Verilog blocks, or a whole job file as
  `creda flow run` takes it (`design_name`, `name`, `files`, `config`, `pdk`). Each file is
  listed with its size and modules.
- **Top module:** found as the one module no other names, or typed (the modules offered).
- **Name, PDK** (sky130A), and **config** as JSON, kept in the browser for next time.

What the server would refuse is said before sending: no top, no Verilog, a file of the
wrong kind, `DESIGN_NAME` or `VERILOG_FILES` in the config (the server sets them), a top
that is no module of the files, a name over 100 characters, over 5 MB, the config not a
JSON object. What it refuses anyway is said as it says it.

Sent, the run joins the list, is picked, and its log is followed as it comes, kept to its
end. When the log ends the run is asked after at once, not at the next poll; its place in
the list, its summary, picture and metrics follow, and its files are listed again. A run's
results are not asked for while it runs (the server answers 409).

| Check | Where |
| --- | --- |
| In a browser against the stand-in: the form says what is missing; a `.txt` left out and said; the top found among two modules; the config not JSON, `DESIGN_NAME`, a top not there, each said; a job file loaded whole; a PDK refused by the server, said as it says it; sent as JSON, the job as the file has it; first in the list, picked, its log seen growing while it runs, 82 lines in three steps, kept to its end; succeeded within a second of the log's end, in the list too; its verdict; its outputs asked for once, when done; its log asked for once | `web/tests/flow.mjs`, in `ci` |
| By hand against the real server: the adder's job file loaded and sent from the page; queued, then running, its log followed live from 9 to 8798 lines in 79 steps over 30 s; clean, 124 cells, succeeded in the list | |

Deliberate breaks: 16. Fourteen caught at once. Two were missed:

- **The run left to the next poll when its log ended** was missed: the poll caught up
  inside the test's 2.5 s. The test now wants it within a second.
- **Results asked for while the run ran** was missed: the stand-in answered with nothing
  where the server says 409. It now says 409, and the outputs must be asked for once.

Both are caught now. The test was also made to wait a frame for the log's scroll to its
end, which it had read a frame early, now and then.

## F3: done, the layout in 2D

A new crate, `creda_layout`, with no dependencies:

- **GDS** read record by record and flattened from the top cell (the cell no other
  places). Cells are placed as GDS places them: mirrored, scaled, turned, then moved; arrays
  by column and row. Paths become one outline each: flush, out by half their width, or out
  as they say, with mitred corners. Boxes and boundaries are kept as polygons, each turned
  anticlockwise so overlapping ones fill as one; texts are kept where they land.
- **DEF:** units, die, components (place and orientation), pins (each port's shapes,
  placed).
- **sky130's layers:** each layer and datatype with its name as KLayout shows it
  (`met1.drawing`, `tap.pin`, `pwell.pin`...), its fill and frame colours and its dither
  pattern. Generated from open_pdks' `sky130/klayout/sky130.lyp` (Apache-2.0) by
  `crates/creda_layout/sky130_from_lyp.py`: 427 layers, 55 patterns. (Since then no process
  is built in: the server keeps every PDK's `.lyp` and stack and the page asks it for them,
  `GET /api/tech/<pdk>`; the `.lyp` read gives the same 427 layers.)
- **The DEF found in the GDS:** a component's cell box is its `areaid.standardc` shape
  (81/4), the cell's own area. A component is found if the top cell places its cell turned
  and mirrored as the DEF's orientation says, with the box's lower left where the DEF says.

The page has a **Layout** tab:

- **Canvas:** the GDS is read in WASM, and each layer becomes one `Path2D`, built once.
  Each layer is drawn in its colour through its dither pattern, held to the screen's
  pixels as KLayout holds it, with its outline over it. Drag to move, the wheel zooms
  about the mouse, and a double click fits. It stays fitted as the window changes until
  moved by hand.
- **Layer list:** by layer and datatype, with name, swatch, numbers, and polygons or
  texts counted. Each layer can be shown or hidden; All, None, and a double click shows
  one alone.
- **Under the mouse:** the component or pin the DEF names there (name, cell or net,
  kind), its box outlined, and where the pointer is, in microns. Texts are drawn once a
  micron is six pixels wide.
- **Picture:** the run's own picture beside the layout: `results/top.svg` or `top.svg`
  where the flow made one, else LibreLane's render.

The adder: 38 layers, 30 with polygons, 61,175 polygons; read and drawn in 1.7 s from the
server; a whole redraw takes about 56 ms, which is what to make quicker if bigger designs
need it.

| Check | Where |
| --- | --- |
| The adder's GDS as magic wrote it and as KLayout wrote it: on every layer, as many polygons as KLayout counted in each file (its XOR log, kept beside them); no layer KLayout did not list | `cargo test -p creda_layout`, in `ci` |
| The two files cover the same on every layer (KLayout's XOR found them the same), though their shapes are split differently: an area by sweep, each place counted once | same |
| Every layer in the adder named; met1, pwell, tap.pin, OUTLINE as the .lyp names them | same |
| Every one of the DEF's 1864 components where each GDS places its cell, turned as it says; every standard cell placed is one of them (KLayout's file also places its vias as cells); the die; the 16 pins, on its edge; a component's box its cell's size, 2.72 µm high | same |
| Written here, record by record: a cell placed as it is, mirrored and turned, scaled and turned, and in an array of three by two; reals; paths flush, extended and custom, an L and a slant; a box; a text; a cell placing itself; not GDS; DEF orientations N, S, FS, FN, W, E; a pin placed | same |
| Through WASM: the layers, met1's colour and hatch, the cells' area hollow, polygons as the page takes them, the DEF found, a component named at its middle | `cargo test -p creda_web`, in `ci` |
| In a browser, the adder's own GDS and DEF from the stand-in: 38 layers, 30 drawn, 61,175 polygons; names; the DEF said found; the SVG preferred to the render; the die's middle at 50, 50 µm; a component named there, and off the diagonal the one whose box holds the pointer; all hidden, the canvas empty; met2 alone, its 70 polygons, in its colour only; hidden, gone; nwell's lit pixels on its pattern's dots; one layer shown by a double click | `web/tests/flow.mjs`, in `ci` |
| By hand against the real server: the adder from F2 drawn, named under the mouse | |

Deliberate breaks: 22. Twenty caught at once. Two were missed:

- **The fill pattern not held to the screen** was missed, as nothing looked at the pattern.
  Now nwell, shown alone and zoomed in, must have its lit pixels on its pattern's dots: 0.68
  of them are, with its outlines making the rest, against 0.37 at the next best shift of the
  pattern.
- **x and y swapped when asking what is under the mouse** was missed: the test pointed at
  the die's middle, where they are the same. It now also points off the diagonal, and the
  cell named must hold the pointer.

Both are caught now. KLayout's own counts come from the run's XOR step, so KLayout is
not needed to check CReda against it.

## F4: done, the layout in 3D

The same GDS, flattened once for 2D, raised into a stack. A **2D / 3D** switch over the
layout; the layer list is the one 2D has, and what is hidden in one is hidden in the other.

- **The stack in CReda.** sky130A's heights and thicknesses, as magic's extraction has them
  (open_pdks, `sky130/magic/sky130-extract.tech`, Apache-2.0; sky130A has no ReRAM, so its
  second set): nwell 0 to 0.2062 µm, diff and tap 0.2062 + 0.12, poly 0.3262 + 0.18, licon
  0.3262 + 0.61, li1 0.9361 + 0.10, mcon 1.0361 + 0.34, met1 1.3761 + 0.36, via 1.7361 +
  0.27, met2 2.0061 + 0.36, via2 2.3661 + 0.42, met3 2.7861 + 0.845, via3 3.6311 + 0.39,
  met4 4.0211 + 0.845, via4 4.8661 + 0.505, met5 5.3711 + 1.26. A layer's pins and
  labels (`met1.pin`, `tap.label`, ...) a sheet on the top of its drawing. Layers with no
  height (implants, area markers, boundaries) listed as such and not drawn in 3D.
- **Solids in Rust.** Each polygon cut into triangles (ear clipping; sky130's are small,
  the adder's largest 28 points), a top and a bottom, and a wall on every edge; given to
  the page a layer at a time.
- **Drawn with WebGL2:** each layer in its colour, lit by the face's own slope, depth
  tested. The heights stretched by a factor (shown, 1 to 20), as the stack is a few
  microns on a die of a hundred.
- **The camera:** dragged to turn about the middle, right- or shift-dragged to move, the
  wheel to zoom; Top, Side and a three-quarter view as presets, a double click back to the
  three-quarter. Perspective, or orthographic to measure by.

| Check | Where |
| --- | --- |
| The stack: every metal, via and contact as the tech file has it; a pin on its metal's top; implants and markers with no height | `cargo test -p creda_layout` |
| Every polygon of the adder, both files, cut into triangles of exactly its area; walls one per edge | same |
| Through WASM: the layers with their heights, a layer's solid as many triangles as it should have | `cargo test -p creda_web` |
| In a browser, the adder: 3D drawn; the camera turned, moved and zoomed by the mouse, each changing what is drawn; a layer hidden gone from the canvas, and hidden in 2D too; seen from the side, orthographic, li1, mcon, met1 and met2 each alone at the heights the tech file gives, to a pixel or so | `web/tests/flow.mjs` |
| By hand: the adder from the real server, turned about | |

As built: a **2D / 3D** switch over the layout, the layer list shared (in 3D, layers with
no height in grey italics, their heights in each row's tooltip). The presets fit what they
show and are kept to as the view changes size until the camera is moved; the wheel zooms
about the mouse, as in 2D. The adder: 23 layers raised, 669,742 triangles, made and sent
to the GPU in about half a second from the real server.

Deliberate breaks: 24. Twenty caught at once; four missed, each a gap in the test:

- **The die's middle not taken off** (drawn off to one side): nothing looked at where the
  die was. Now, from above, all of it must be in the middle and fill the view.
- **The orthographic depth turned around**, and (found while adding the next check)
  **depth testing off**: one layer at a time from the side cannot show it. Now li1 and met1
  are seen from below, where li1 must hide most of met1 though it is drawn first: 1,080 of
  39,964 met1 pixels are seen, against 22,176 with no depth test.
- **Moving up and down the wrong way:** the move was tried only sideways. Now also
  downward, the target going up the screen by as far as dragged.
- **No lighting:** met1 alone was checked for its colour only. Now its faces must be lit
  apart: six blues of a twentieth of its pixels or more, against two unlit.

All four are caught now. From the side, the four layers measured (li1, mcon, met1, met2)
are within about half a pixel of the tech file, at ten pixels to a stretched micron.

