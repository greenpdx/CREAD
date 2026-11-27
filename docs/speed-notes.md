# Notes on making the simulator faster

Written at the end of phase 1, for whoever takes speed further. Nothing here is planned work; it is what was learned and what looked promising.

## Where things stand

PicoRV32 running the benchmark program, on the machine the project is developed on:

| Simulator | Clock cycles per second | Against CReda fast |
| --- | --- | --- |
| CReda fast engine, native | 310,000 | 1 |
| CReda fast engine, WebAssembly in Node 24 | 217,000 | 0.70 |
| CReda level engine | 12,700 | 0.04 |
| CReda event engine | 11,800 | 0.04 |
| Icarus Verilog on the RTL | 108,000 | 0.35 |
| Icarus Verilog on the cell netlist | 13,000 | 0.04 |
| Verilator | 15,200,000 | 49 |

`cargo xtask bench` reproduces the table and checks that every simulator writes the same checksum in the same number of cycles.

The fast engine is an interpreter with change tracking. Verilator compiles the design to C++. A factor of about 50 between the two is what that difference in kind usually costs; closing most of it needs code generation, described last.

## Where the fast engine's time goes

One clock cycle of PicoRV32 costs about 3.2 microseconds and about 234 cell evaluations: all 105 flops on the rising edge, and about 130 logic cells. That is roughly 14 nanoseconds an evaluation, for operations that are themselves a few instructions. The rest is overhead around each one:

- Finding the cell: a large enum per cell, matched at run time, with its operands behind a second pointer when they are assembled from pieces.
- Bounds checks on every read and write of the value array. About 15% of instructions.
- Recording what changed: for each changed output, a walk over its readers, setting a bit for each.
- Flops: each one is looked at on every active clock edge, though most hold their value.
- Three settles per clock cycle in the benchmark: rising edge, inputs, falling edge.

There is no single hot spot left. Three earlier ones were found with a profiler and removed, which is how the engine went from 117,000 to 310,000 cycles per second:

| Change | Cycles per second after |
| --- | --- |
| First version | 117,000 |
| Flops evaluated only on their active clock edge, the memory compiled, small results compared in registers | 224,000 |
| The flops of a clock handled as a group | 224,000 |
| Operands read from their source signals, so most slices and joins are never evaluated | 310,000 |

The second row is worth remembering. Grouping flops by clock cut a large share of the instructions the profiler counted, and changed the measured speed not at all. Instruction counts from `callgrind` showed where work was being done, not where time was going. Measure wall time before and after every change.

## Ideas, roughly by return for effort

### 1. Compact operations

Replace the per-cell enum with fixed size records of 24 to 32 bytes in one array, in evaluation order: an operation code, and the offsets of its operands and result in the value array. Decide at compile time everything that is decided at run time now: width class, signedness, whether an operand is a whole signal or a field of one. A signed 32 bit less-than and an unsigned 8 bit one become different operation codes, not one code with flags.

Expected: perhaps 2 times on logic. This is the natural next step, and it is also the intermediate form that code generation would start from.

### 2. A two state lane

After reset a working design has no unknown bits. Keep a count of signals with any unknown bit; while it is zero, run operations on the value plane alone and never read or write the unknown plane. When an unknown value enters, from an input or an uninitialized memory word, drop back to the four state path until the count returns to zero.

Expected: up to 2 times on top of compact operations, since it halves the memory traffic and removes a test from every operation.

### 3. Cheaper flops

- Group flops by clock and enable signal, and test the enable once for the group. Most of PicoRV32's flops sit behind a handful of enables and are idle on most edges.
- Compare a flop's data with its output before staging it; an unchanged flop then costs one comparison.
- Give each flop a fixed place in the staging area, so nothing is appended to a list.

### 4. Fewer settles

The benchmark settles three times per clock cycle. An entry point that takes the input changes and performs a whole clock cycle would let the engine order the work itself. The waveform viewer needs the same thing for other reasons.

### 5. Fusing and folding

- A `case` statement arrives as a row of equality tests against constants feeding a `$pmux`. Recognize it and use one table lookup.
- Fold constants through logic at compile time, and bake constant operands into the operation.
- Trees of `$logic_and` and `$logic_or` on single bits can become one test on a gathered word.

### 6. A straight pass where activity is high

Change tracking costs something for every cell that changes, and saves something for every cell that does not. Where most of a region changes every cycle, evaluating it straight through with no bookkeeping is cheaper, which is what Verilator does. Measure the fraction of cells evaluated per cycle in each region and choose per region.

### 7. Unchecked indexing

The workspace forbids `unsafe`. Every offset into the value array is computed once at compile time and could be validated there, after which unchecked reads would be sound. About 15% for a policy change; not worth it before the ideas above.

### 8. Flat memories

Memory contents are a list of separately allocated values. Put them in the value array, or one array per memory, as plain words.

### 9. Two word values

Operands of 65 to 128 bits go to the reference kernels. A two word fast path would cover a 64 by 64 multiply and so RV64.

### 10. `wasm-opt`

The WebAssembly build is not passed through `wasm-opt`. Expect 10 to 20%, for one more build dependency.

### 11. Code generation

The step that changes the class of the result. Two forms:

- **In the browser.** Emit a WebAssembly module for the design, one function for the logic and one for each clock, and let the browser's compiler optimize it. Operations become instructions, operands become locals or memory offsets, and change tracking becomes coarse or disappears. Expected within a small factor of Verilator.
- **Natively.** Emit Rust or C and compile it, for the command line tool and for regression runs.

Both start from the compact operations of idea 1, and both keep the current engines as the reference they are fuzzed against. The cost is a compile step before simulation starts and a second implementation of every operation, which is why the fuzzers matter.

### 12. Parallelism

Not for PicoRV32: 80% of its logic is one connected partition. A design with many loosely coupled blocks, a multi-core system or a large out-of-order core, could split by clock domain or module. Decide with partition numbers from such a design, which `creda info` prints.

## For designs far larger than PicoRV32

Nothing above has been tried beyond a few hundred cells. Expect other limits to appear first:

- **Memory per cell.** The netlist keeps names, source locations and parameters as strings and maps for every cell. Fine for thousands of cells, heavy for millions.
- **Elaboration.** Reading Yosys JSON and turning bits into words is not tuned; some steps look things up by scanning.
- **Locality.** Signals are laid out in netlist order. Laying them out in evaluation order would keep a pass inside the cache.
- **Kernel construction.** Every cell builds a reference kernel even when the fast engine never calls it.

## How to check any of it

- `cargo xtask bench` for speed. Run it before and after, more than once.
- `cargo xtask fuzz 20000` for correctness. The fast engine is compared with the event engine on every netlist, and with Icarus on the strict ones.
- Break the new code on purpose and confirm the fuzzer notices. Every fast path in the engine today was checked that way, and one hole in the tests was found by it.
- For a profile: `valgrind --tool=callgrind target/release/creda bench <design.json> --hex <program.hex> --loops 1500`, then `callgrind_annotate` on the output, with the caution above.
