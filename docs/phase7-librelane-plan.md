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

Status: L7.2 done (first, to try the server with the four-bit adder); the rest to come.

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
for one (as a bearer token, and on the log's URL); else `http://192.0.2.10:8080`. `run`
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
