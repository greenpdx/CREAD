// Runs the benchmark program on PicoRV32 in the WebAssembly build of
// CReda under Node, and prints what `creda bench` prints.
//
//   node wasm_bench.mjs <pkg dir> <netlist.json> <program.hex> <loops> [engine]

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const [pkg, netlist, program, loops, engine = "fast"] = process.argv.slice(2);
if (!loops) {
  console.error("usage: wasm_bench.mjs <pkg dir> <netlist.json> <program.hex> <loops> [engine]");
  process.exit(2);
}

// wasm-pack's Node target is a CommonJS package.
const creda = createRequire(import.meta.url)(resolve(pkg));
const json = readFileSync(netlist, "utf8");
const hex = readFileSync(program, "utf8");

try {
  const start = performance.now();
  const report = creda.bench_picorv32(json, hex, Number(loops), engine);
  const seconds = (performance.now() - start) / 1000;
  const cycles = Number(/CYCLES (\d+)/.exec(report)[1]);
  process.stdout.write(report);
  console.log(`${seconds.toFixed(3)} s, ${(cycles / seconds).toFixed(0)} cycles per second`);
} catch (error) {
  console.error(`creda (wasm): ${error.message ?? error}`);
  process.exit(1);
}
