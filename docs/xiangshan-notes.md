# Trying CReda on XiangShan: notes

Nov 27, 2026 · saved for later, not scheduled

XiangShan (https://github.com/OpenXiangShan/XiangShan) is an open source out-of-order RISC-V core written in Chisel. Running it would be the first test of CReda on a design far larger than PicoRV32. Nothing below has been checked against the repository; stage 0 exists to do that.

## Why it is worth doing

Everything in phase 1 was measured on designs of at most a few hundred cells. XiangShan is likely millions. It will break things, and what breaks first is the result: it tells phase 8 where the limits are.

## What to expect

- **It may not load.** `docs/speed-notes.md` lists what is likely to give out first: memory per cell, elaboration time, and the size of the Yosys JSON.
- **It will be slow.** The fast engine spends about 14 nanoseconds an evaluation. If a third of two million cells change each cycle, that is on the order of a hundred clock cycles per second. A short bare metal program would take many minutes. Booting an operating system is out of reach.
- **Icarus cannot be the reference** at this size. Verilator can, but it is two state, so the comparison has to use zero power-up and cannot check X behavior.

## Stages

Each ends in numbers and a decision to go on or stop.

0. **Scout, read only.** Clone the repository. Read the build requirements and the configurations. Find how large the generated Verilog is for the smallest configuration, and whether it is in a form Yosys 0.52 reads.
1. **Generate Verilog** for the smallest configuration, believed to be `MinimalConfig`, without the difftest and DPI parts, and with assertions and prints stripped. CReda refuses `$print` and `$check` cells, which is what those become.
2. **Run `scripts/elab.ys`.** Record time, memory, cell count by type, and JSON size. If Yosys cannot read the Verilog or runs out of memory, try a converter, sv2v or the Yosys slang plugin. If that fails too, fall back to one large block of XiangShan.
3. **`creda info`.** Expect the first CReda failures here. Fix what is cheap, record what is not.
4. **Simulate** reset and a tiny bare metal program on the fast engine, and compare with Verilator on the same Verilog: outputs, cycle count, and a set of signals over the first cycles.
5. **Write up** capacity and speed, and what they mean for phase 8.

## Things to watch for

- **SystemVerilog.** The CIRCT tools write SystemVerilog. They have options that keep to what Yosys accepts; which are needed is a stage 0 question.
- **Memories.** XiangShan uses SRAM wrappers. They need to become plain arrays for Yosys to turn into `$mem_v2`.
- **Clock gating cells and latches** written for a particular technology would need behavioral versions.
- **Build weight.** Chisel elaboration of XiangShan is known to want a lot of memory and time, and needs a JDK, mill and the CIRCT tools.

## Decisions to make before starting

| Question | Suggestion |
| --- | --- |
| Which configuration | the smallest first; the full core as a stretch |
| Where to build | a new incus container, so `rustvue` stays as it is; `~/bin/homeshare` can make one |
| What counts as success | loads, and matches Verilator for the first N cycles after reset; a program run to completion as a stretch |
| A stepping stone | if XiangShan proves too much at once, a mid sized Chisel core would show the same limits sooner |
