// Verilog imported in the page, in a headless browser, made into a block
// by CReda itself, without Yosys: on the project kept with the
// application (`?project=vblock`), its memory block, imported by
// `creda import` with Yosys, is imported again from the page. It is
// still marked as Verilog, the project has changes to save, and the
// design does what it did with Yosys's netlist; undone, nothing is left to
// save. Verilog that cannot be made into a block is refused, saying where,
// and nothing changes.
//
//   node tests/import_verilog.mjs      after `npm run build`

import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=vblock`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const box = await page.locator("#schematic").boundingBox();

  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const point = async (x, y) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (x - Number(originX)) * Number(zoom), box.y + (y - Number(originY)) * Number(zoom)];
  };
  // An entry of the palette is dragged onto the sheet: after `tool`
  // names one, the next press is where it is let go.
  let carried = null;
  const tool = async (name) => {
    if (name === "select" || name === "wire") {
      await page.click(`#tools [data-tool="${name}"]`);
    } else {
      carried = name;
    }
  };
  const click = async (px, py, options) => {
    if (carried === null) {
      await page.mouse.click(px, py, options);
      return;
    }
    const entry = page.locator(`#palette [data-tool="${carried}"]`);
    carried = null;
    await entry.scrollIntoViewIfNeeded();
    const from = await entry.boundingBox();
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(px, py, { steps: 6 });
    await page.mouse.up();
  };
  const press = async (x, y) => {
    await click(...(await point(x, y)));
    await settled();
  };
  const texts = (selector) => page.locator(selector).allTextContents();
  const problems = () => texts("#problems li:not(.none)");
  const accepted = async (what) => {
    const now = await status();
    if (now.message) {
      failures.push(`${what}: refused: ${now.message}`);
    }
  };
  const set = async (fields) => {
    for (const [key, value] of Object.entries(fields)) {
      const input = page.locator(`#properties [data-field="${key}"] :is(input, select)`);
      await input.fill(String(value));
      await input.press("Enter");
      await settled();
      await accepted(`${key} = ${value}`);
    }
  };
  const port = async (dir, x, y, fields) => {
    await tool(`port:${dir}`);
    await press(x, y);
    await accepted(`a port at ${x}, ${y}`);
    await tool("select");
    await press(dir === "in" ? x - 0.8 : x + 0.8, y);
    await set(fields);
  };
  const wire = async (points) => {
    await tool("wire");
    for (const [x, y] of points) {
      await press(x, y);
    }
    const now = await status();
    if (now.message || now.wiring) {
      failures.push(`the wire from ${points[0]} to ${points.at(-1)}: ${now.message ?? "not ended"}`);
      await page.keyboard.press("Escape");
    }
  };
  const nothing = async () => {
    await tool("select");
    await page.keyboard.press("Escape");
    await settled();
  };

  // ---- Simulating ----

  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const turn = async (name, to) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(button);
    await page.waitForFunction(([button, to]) => document.querySelector(button).textContent === to, [button, to], { timeout: 5000 }).catch(() => {});
  };
  const type = async (name, value) => {
    const input = page.locator(`#sim [data-input="${name}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  /// Starts simulating, writes a word to a place, reads it back a
  /// cycle later, and gives what the outputs named show. Then stops.
  const store = async (word, place, outputs) => {
    await page.click("#sim-toggle");
    await timeIs(0);
    expect("it is a circuit", await texts("#sim-error"), []);
    await page.click('#sim [data-input="clk"] [data-act="clock"]');
    await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
    await turn("we", "1");
    await type("waddr", String(place));
    await type("wdata", word);
    await page.click("#sim-cycle");
    await timeIs(10);
    await turn("we", "0");
    await type("raddr", String(place));
    await page.click("#sim-cycle");
    await timeIs(20);
    const shown = [];
    for (const name of outputs) {
      shown.push(await output(name));
    }
    await page.click("#sim-toggle");
    await settled();
    return shown;
  };

  // ---- Imported in the page ----

  const word = ["16", "e9"];
  expect("with Yosys's block: a word written to both and read back", await store("0x16", 1, ["first", "second"]), word);
  expect("before importing, nothing to save", await page.getAttribute("#project-name", "data-dirty"), "false");
  // As the project has it: eight bits wide.
  const source = readFileSync(new URL("../../tests/designs/vblock/store.v", import.meta.url), "utf8").replace("parameter W = 4", "parameter W = 8");
  const give = async (name, text) => {
    await page.setInputFiles("#verilog-input", { name, mimeType: "text/plain", buffer: Buffer.from(text) });
    await settled();
    await page.waitForTimeout(200);
    return [await page.textContent("#hint"), await page.getAttribute("#hint", "class")];
  };
  const [said, bad] = await give("store.v", source);
  expect("it says what it made", [said.startsWith("imported `store` as the block `store`"), said.includes("wdata[8]"), bad], [true, true, ""]);
  expect("still the block, marked as Verilog", [await texts("#modules li .name"), await texts("#modules [data-verilog]")], [["store", "vblock"], ["verilog"]]);
  expect("there is something to save", await page.getAttribute("#project-name", "data-dirty"), "true");
  expect("nothing unfinished", await problems(), []);

  // ---- The block designer: opened by the import, its pins arranged ----
  const designer = "#block-designer";
  const pins = async () => ({
    left: await page.locator(`${designer} .pin[data-side="left"]`).evaluateAll((all) => all.map((pin) => pin.dataset.pin)),
    right: await page.locator(`${designer} .pin[data-side="right"]`).evaluateAll((all) => all.map((pin) => pin.dataset.pin)),
  });
  const pick = async (name) => {
    await page.click(`${designer} .pin[data-pin="${name}"]`);
    await settled();
  };
  const key = async (name) => {
    await page.focus(designer);
    await page.keyboard.press(name);
    await settled();
  };
  await page.waitForSelector(`${designer}[data-block="store"]`, { timeout: 5000 }).catch(() => {});
  expect("the designer opens on the block", await page.getAttribute(designer, "data-block"), "store");
  expect("inputs on the left, outputs on the right, in the order declared", await pins(), { left: ["clk", "we", "waddr", "wdata", "raddr"], right: ["rdata"] });
  expect("each with its width", await page.textContent(`${designer} .pin[data-pin="wdata"]`), "wdata[8]");
  expect("nothing picked, nothing to move", await page.isDisabled("#block-up"), true);
  await pick("rdata");
  expect("picked", await page.textContent("#block-picked"), "rdata[8], an output:");
  await page.click("#block-left");
  await settled();
  expect("an output put on the left, last", await pins(), { left: ["clk", "we", "waddr", "wdata", "raddr", "rdata"], right: [] });
  await key("ArrowUp");
  await key("ArrowUp");
  expect("moved up its side by the keys", (await pins()).left, ["clk", "we", "waddr", "rdata", "wdata", "raddr"]);
  expect("nothing unfinished: the wires followed the pins", await problems(), []);
  // A move the wires where it is placed cannot follow: the pins put all
  // the same, the wires left to draw again, said and marked.
  await pick("waddr");
  await key("ArrowRight");
  expect("an input put on the right", await pins(), { left: ["clk", "we", "rdata", "wdata", "raddr"], right: ["waddr"] });
  expect("said what to draw again", [(await page.textContent("#hint")).startsWith("the pins of `store` are put, but not all the wires on them in `vblock` could follow"), await page.getAttribute("#hint", "class")], [true, "refused"]);
  expect("and marked", (await problems()).length > 0, true);
  // Each move a step: undone one at a time, to the block as imported.
  await page.keyboard.press("Control+z");
  await settled();
  expect("one move undone", await pins(), { left: ["clk", "we", "waddr", "rdata", "wdata", "raddr"], right: [] });
  for (let more = 0; more < 3; more += 1) {
    await page.keyboard.press("Control+z");
    await settled();
  }
  expect("all undone, as imported", await pins(), { left: ["clk", "we", "waddr", "wdata", "raddr"], right: ["rdata"] });
  expect("its wires as they were", await problems(), []);
  // Placed from it: the next click puts it down; Escape gives it up.
  await page.click("#block-place");
  await settled();
  expect("closed, the block in hand", [await page.locator(designer).count(), (await status()).tool], [0, "store"]);
  await page.keyboard.press("Escape");
  await settled();
  // Opened again from the modules, closed again.
  await page.click('#modules li[data-module="store"] .name');
  await settled();
  expect("opened from its name", await page.getAttribute(designer, "data-block"), "store");
  await page.click("#block-close");
  await settled();
  expect("closed", await page.locator(designer).count(), 0);

  // Undone at once, as it was; done again.
  await page.click("#undo");
  await settled();
  expect("undone, nothing to save", await page.getAttribute("#project-name", "data-dirty"), "false");
  await page.click("#redo");
  await settled();
  expect("done again, something to save", await page.getAttribute("#project-name", "data-dirty"), "true");
  expect("with CReda's block: the same", await store("0x16", 1, ["first", "second"]), word);
  expect("and another word", await store("0xa5", 3, ["first", "second"]), ["a5", "5a"]);

  // Refused: what cannot be made into a block.
  const [broken, refused] = await give("broken.v", "module m (input a);\n  assign = a;\nendmodule\n");
  expect("Verilog that does not read is refused, saying where", [broken.startsWith("broken.v:2:10: expected"), refused], [true, "refused"]);
  const [library, refusedToo] = await give("add.v", "module add (input a, output y);\n  assign y = a;\nendmodule\n");
  expect("a name of the library is refused", [library, refusedToo], ["`add` is a block of the library", "refused"]);
  expect("and nothing changes", await texts("#modules li .name"), ["store", "vblock"]);

  // Long names: the block drawn wide enough that a row's two never meet.
  await give("wide.v", "module wide (input [7:0] a_rather_long_input_name, input clock_enable_for_it, output [15:0] an_even_longer_output_name_here);\n  assign an_even_longer_output_name_here = {8'b0, a_rather_long_input_name};\nendmodule\n");
  await page.waitForSelector('#block-designer[data-block="wide"]', { timeout: 5000 }).catch(() => {});
  const overlaps = await page.evaluate(() => {
    const sides = (side) => [...document.querySelectorAll(`#block-designer .pin[data-side="${side}"]`)];
    const left = sides("left").map((pin) => pin.querySelectorAll("text")[1].getBoundingClientRect());
    const right = sides("right").map((pin) => pin.querySelectorAll("text")[0].getBoundingClientRect());
    const body = document.querySelector("#block-designer .body").getBoundingClientRect();
    return {
      meet: left.some((a, at) => right[at] && a.right > right[at].left - 4),
      inside: [...left, ...right].every((label) => label.left >= body.left && label.right <= body.right),
    };
  });
  expect("long pin names: a row's two never meet, all inside the block", overlaps, { meet: false, inside: true });
  await page.click("#block-close");
  await settled();

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("import_verilog: Verilog made into a block in the page, without Yosys, does what Yosys's did; the block designer opened on it, its pins moved by buttons and keys, undone, placed; refusals say why");
