# Test data: two open processes, as their files

The page and the command line know no process of their own. The server a run
came from hands them each PDK's KLayout layer properties and stack
(`GET /api/tech/<pdk>`), private ones only to clients with its token.

These copies are only for testing the drawing against real processes:

| File | From |
| --- | --- |
| `sky130.lyp` | open_pdks, `sky130/klayout/sky130.lyp` (Apache-2.0) |
| `sky130A.stack` | magic's extraction heights, `sky130/magic/sky130-extract.tech`, sky130A (no ReRAM) |
| `gf180mcu.lyp` | open_pdks, `gf180mcu/klayout/tech/gf180mcu.lyp` (Apache-2.0) |
| `gf180mcuD.stack` | magic's extraction heights, `gf180mcu/magic/gf180mcu-extract.tech`, METALS5 |
