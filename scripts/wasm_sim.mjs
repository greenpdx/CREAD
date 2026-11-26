// Runs the WebAssembly build of CReda under Node: simulates a netlist
// against a reference VCD and writes the waveforms.
//
//   node wasm_sim.mjs <pkg dir> <netlist.json> <reference.vcd> <out.vcd>
//        [engine] [power-up] [delay] [rewinds]
//
// Prints how long the simulation took, not counting reading the files.

import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const [pkg, netlist, reference, out, engine = "event", powerUp = "x", delay = "zero", rewinds = "0"] =
  process.argv.slice(2);
if (!out) {
  console.error("usage: wasm_sim.mjs <pkg dir> <netlist.json> <reference.vcd> <out.vcd> [engine] [power-up] [delay] [rewinds]");
  process.exit(2);
}

// wasm-pack's Node target is a CommonJS package.
const creda = createRequire(import.meta.url)(resolve(pkg));
const json = readFileSync(netlist, "utf8");
const vcd = readFileSync(reference, "utf8");

try {
  const start = performance.now();
  const waves = creda.simulate(json, vcd, "tb.dut", engine, powerUp, delay, Number(rewinds));
  const elapsed = performance.now() - start;
  writeFileSync(out, waves);
  console.log(`${elapsed.toFixed(1)}`);
} catch (error) {
  console.error(`creda (wasm): ${error.message ?? error}`);
  process.exit(1);
}
