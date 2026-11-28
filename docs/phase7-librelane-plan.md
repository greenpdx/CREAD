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

Status: a plan. Nothing here is started.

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
| L7.2 | **LibreLane in the container.** Installed by Nix, LibreLane's recommended way, at a pinned release; the sky130A PDK by Ciel, pinned to the open_pdks build LibreLane was tested with. A `cargo xtask flow-doctor` that says what is there and what is not. | LibreLane's own smoke test, and its example design run to GDS, inside the container. |
| L7.3 | **A run from a project.** `creda harden <project>` writes `harden/<top>/config.json` (`DESIGN_NAME`, `VERILOG_FILES`, `CLOCK_PORT`, `CLOCK_PERIOD`, die size or utilisation, PDK) from the project and a few settings kept in `creda.toml`, runs the Classic flow, and keeps its run folder. | The ALU demo and the counter hardened on sky130A with no DRC, LVS or antenna errors, and timing met at the period asked. |
| L7.4 | **What came out, said plainly.** The run's metrics and reports read into a summary: area and cell count, worst slack and the path that has it (named by schematic instance), power, DRC, LVS and antenna counts. Shown by the command line, and kept as JSON for the page. | Reports of known runs read back to known numbers; a run made to fail timing names its path in the sheet's names. |
| L7.5 | **The chip does what the drawing does.** The netlists after synthesis and after routing, with the PDK's cell models, simulated in Icarus with the bench of the project; the VCD compared with CReda's, as for every design now. | The demo and the counter matched at gate level after routing. |
| L7.6 | **In the page.** The page cannot run the flow, so it shows a run's results: the summary, the worst path lit on the schematic, and the layout drawn from the GDS (read in Rust, drawn by layer on the canvas, panned and zoomed like the sheet). | A browser test opens a kept run, shows its summary, lights its path, and draws its layout. |
| L7.7 | **A real target: Tiny Tapeout.** `creda tinytapeout <project>` makes the repository a Tiny Tapeout tile needs (`info.yaml`, the Verilog under the tile's wrapper, its pins mapped from the project's ports), and checks the design fits a tile. | The demo made into a tile that passes Tiny Tapeout's own checks locally. |

Each milestone ends with deliberate breaks, `cargo xtask ci`, and a commit. Flow runs
take minutes, so the hardening checks (L7.3, L7.5) run behind their own command, as the
Icarus suites run behind `cargo xtask blocks`.

## Decisions for you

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
