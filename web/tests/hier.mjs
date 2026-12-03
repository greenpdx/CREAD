// Draws the design of tests/designs/levels in the browser twice, with
// the mouse and the keyboard, and writes what the browser saved of each
// to disk, for `cargo xtask web` to check against Icarus Verilog.
//
// Once from the bottom up: the module `step`, then `acc` which holds
// one, then `levels` which holds two of `acc`, of 8 bits and of 4.
//
// Once flat, and then by making blocks: everything in one module, the
// logic of each accumulator selected and made a block, and inside each
// of those the three blocks of its step made a block again.
//
// Then, on a design of 2,000 blocks in three levels made by rule, it
// measures going into and out of instances, while simulating.
//
//   node tests/hier.mjs <folder> [screenshots]      after `npm run build`

import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const [out, shots] = process.argv.slice(2);
if (!out) {
  console.error("usage: node tests/hier.mjs <folder> [screenshots]");
  process.exit(2);
}
const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  await page.addInitScript(() => {
    window.showDirectoryPicker = async () => (await navigator.storage.getDirectory()).getDirectoryHandle(localStorage.getItem("folder") ?? "none", { create: true });
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(`${base}?project=counter`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const box = await page.locator("#schematic").boundingBox();

  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const view = () =>
    page.evaluate(() => {
      const { zoom, originX, originY } = document.querySelector("#schematic").dataset;
      return { zoom: Number(zoom), x: Number(originX), y: Number(originY) };
    });
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const point = async (x, y) => {
    const now = await view();
    return [box.x + (x - now.x) * now.zoom, box.y + (y - now.y) * now.zoom];
  };
  /// A press on a point of the sheet. What is off the canvas is brought
  /// onto it first: the sheet is dragged by the middle button.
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
  const press = async (x, y, options = {}) => {
    let [px, py] = await point(x, y);
    const margin = 30;
    const inside = px > box.x + margin && px < box.x + box.width - margin && py > box.y + margin && py < box.y + box.height - margin;
    if (!inside) {
      const [cx, cy] = [box.x + box.width / 2, box.y + box.height / 2];
      await page.mouse.move(cx, cy);
      await page.mouse.down({ button: "middle" });
      await page.mouse.move(cx + (cx - px), cy + (cy - py), { steps: 2 });
      await page.mouse.up({ button: "middle" });
      await settled();
      [px, py] = await point(x, y);
    }
    if (options.shift) {
      await page.keyboard.down("Shift");
    }
    if (options.twice) {
      await page.mouse.dblclick(px, py);
    } else {
      await click(px, py);
    }
    if (options.shift) {
      await page.keyboard.up("Shift");
    }
    await settled();
  };
  const problems = () => page.locator("#problems li").allTextContents();
  const shot = async (name) => {
    if (shots) {
      await mkdir(shots, { recursive: true });
      await page.click("#fit");
      await settled();
      await page.screenshot({ path: join(shots, `${name}.png`) });
    }
  };
  const accepted = async (what) => {
    const now = await status();
    if (now.message) {
      failures.push(`${what}: refused: ${now.message}`);
    }
  };
  /// Types into fields of the properties panel, for what is selected.
  const set = async (fields) => {
    for (const [key, value] of Object.entries(fields)) {
      const input = page.locator(`#properties [data-field="${key}"] :is(input, select)`);
      if ((await input.evaluate((element) => element.tagName)) === "SELECT") {
        await input.selectOption(value);
      } else {
        await input.fill(String(value));
        await input.press("Enter");
      }
      await settled();
      await accepted(`${key} = ${value}`);
    }
  };
  /// Puts a block or a module down with its corner at a place, and
  /// sets its fields.
  const block = async (of, x, y, fields) => {
    await tool(of);
    await press(x + 2, y + 1);
    await accepted(`placing ${of}`);
    await tool("select");
    await press(x + 2, y + 1);
    await set(fields);
  };
  const port = async (dir, x, y, fields) => {
    await tool(`port:${dir}`);
    await press(x, y);
    await accepted(`a port at ${x}, ${y}`);
    await tool("select");
    await press(dir === "in" ? x - 0.8 : x + 0.8, y);
    await set(fields);
  };
  /// Draws a wire through points; the first and last are on pins or
  /// wires. Then, perhaps, names its net.
  const wire = async (points, name) => {
    await tool("wire");
    for (const [x, y] of points) {
      await press(x, y);
    }
    const now = await status();
    if (now.message || now.wiring) {
      failures.push(`the wire from ${points[0]} to ${points.at(-1)}: ${now.message ?? "not ended"}`);
      await page.keyboard.press("Escape");
    }
    if (name) {
      await tool("select");
      const [[x0, y0], [x1, y1]] = points;
      await press((x0 + x1) / 2, (y0 + y1) / 2);
      await set({ name });
    }
  };
  const nothing = async () => {
    await tool("select");
    await page.keyboard.press("Escape");
    await settled();
  };
  const showModule = async (name) => {
    await page.click(`#modules [data-module="${name}"] .name`);
    await settled();
    await nothing();
  };
  /// A new project with these modules, the last the top and on screen.
  const begin = async (name, modules) => {
    await page.evaluate((name) => localStorage.setItem("folder", name), name);
    await page.click("#file-menu").then(() => page.click("#new"));
    await settled();
    await page.fill("#project-name", name);
    await page.press("#project-name", "Enter");
    await settled();
    expect(`${name}: the project's name`, await page.inputValue("#project-name"), name);
    for (const module of modules) {
      await page.fill("#new-module", module);
      await page.click("#add-module");
      await settled();
    }
    const top = modules.at(-1);
    await page.hover(`#modules [data-module="${top}"]`);
    await page.click(`#modules [data-module="${top}"] [data-act="top"]`);
    await page.hover('#modules [data-module="main"]');
    await page.click('#modules [data-module="main"] [data-act="remove"]');
    await settled();
    expect(`${name}: its modules`, await page.locator("#modules li .name").allTextContents(), [...modules].sort());
  };
  const files = (name) =>
    page.evaluate(async (name) => {
      const found = {};
      const walk = async (folder, prefix) => {
        for await (const [entry, handle] of folder.entries()) {
          if (handle.kind === "file") {
            found[prefix + entry] = await (await handle.getFile()).text();
          } else {
            await walk(handle, `${prefix}${entry}/`);
          }
        }
      };
      await walk(await (await navigator.storage.getDirectory()).getDirectoryHandle(name), "");
      return found;
    }, name);
  /// Saves the project to its folder and writes those files to disk.
  const keep = async (name, modules) => {
    await page.keyboard.press("Control+s");
    await page.waitForFunction(() => document.querySelector("#hint").textContent.startsWith("saved to the folder"), null, { timeout: 5000 }).catch(() => {});
    const saved = await files(name);
    expect(`${name}: the files saved`, Object.keys(saved).sort(), ["creda.toml", ...modules.map((module) => `modules/${module}.ron`)].sort());
    await rm(join(out, name), { recursive: true, force: true });
    for (const [path, text] of Object.entries(saved)) {
      await mkdir(dirname(join(out, name, path)), { recursive: true });
      await writeFile(join(out, name, path), text);
    }
    expect(`${name}: nothing unsaved`, await page.getAttribute("#project-name", "data-dirty"), "false");
  };
  const whole = async (what) => {
    expect(`${what}: nothing unfinished or wrong`, await problems(), ["nothing unfinished or wrong"]);
  };

  // ---- From the bottom up ----

  await begin("levels_up", ["step", "acc", "levels"]);

  // `step`: a + b, or a - b when sub is 1, W bits wide.
  await showModule("step");
  await set({ note: "Drawn in the browser by tests/hier.mjs.", "new-param": "W" });
  await set({ "default:W": 4 });
  await port("in", 2, 4, { name: "a", width: "W" });
  await port("in", 2, 8, { name: "b", width: "W" });
  await port("in", 2, 14, { name: "sub" });
  await port("out", 30, 7, { name: "y", width: "W" });
  await block("add", 10, 3, { name: "plus", "param:WIDTH": "W" });
  await block("sub", 10, 9, { name: "minus", "param:WIDTH": "W" });
  await block("mux", 20, 6, { name: "pick", "param:WIDTH": "W" });
  await wire([[2, 4], [10, 4]]);
  await wire([[6, 4], [6, 10], [10, 10]]);
  await wire([[2, 8], [8, 8], [8, 5], [10, 5]]);
  await wire([[8, 8], [8, 11], [10, 11]]);
  await wire([[14, 4], [17, 4], [17, 7], [20, 7]], "sum");
  await wire([[14, 10], [17, 10], [17, 8], [20, 8]], "diff");
  await wire([[2, 14], [19, 14], [19, 9], [20, 9]]);
  await wire([[24, 7], [30, 7]]);
  await nothing();
  await whole("step, drawn");
  await shot("up-step");

  // `acc`: a register that adds d to itself, through a `step`.
  await showModule("acc");
  await set({ note: "Drawn in the browser by tests/hier.mjs.", "new-param": "W" });
  await set({ "default:W": 4 });
  await port("in", 2, 12, { name: "clk" });
  await port("in", 2, 15, { name: "rst" });
  await port("in", 2, 5, { name: "d", width: "W" });
  await port("in", 2, 7, { name: "sub" });
  await port("out", 44, 10, { name: "q", width: "W" });
  await port("out", 44, 18, { name: "zero" });
  await block("step", 12, 3, { name: "calc", "param:W": "W" });
  await block("reg", 24, 9, { name: "hold", "param:WIDTH": "W" });
  await block("reduce_or", 30, 17, { name: "some", "param:WIDTH": "W" });
  await block("not", 36, 17, { name: "none" });
  await wire([[2, 5], [12, 5]]);
  await wire([[2, 7], [10, 7], [10, 6], [12, 6]]);
  await wire([[16, 4], [20, 4], [20, 11], [24, 11]], "next");
  await wire([[2, 12], [22, 12], [22, 10], [24, 10]]);
  await wire([[2, 15], [22, 15], [22, 13], [24, 13]]);
  await wire([[28, 10], [44, 10]]);
  await wire([[29, 10], [29, 1], [8, 1], [8, 4], [12, 4]]);
  await wire([[29, 10], [29, 18], [30, 18]]);
  await wire([[34, 18], [36, 18]], "any");
  await wire([[40, 18], [44, 18]]);
  await nothing();
  await whole("acc, drawn");
  await shot("up-acc");

  // `levels`: two of `acc`, the second on the low half of d.
  await showModule("levels");
  await set({ note: "Drawn in the browser by tests/hier.mjs, from the bottom up." });
  await port("in", 2, 4, { name: "clk" });
  await port("in", 2, 6, { name: "rst" });
  await port("in", 2, 8, { name: "d", width: 8 });
  await port("in", 2, 10, { name: "sub" });
  await port("out", 40, 4, { name: "wide", width: 8 });
  await port("out", 40, 14, { name: "narrow", width: 4 });
  await port("out", 40, 9, { name: "both" });
  await block("acc", 20, 3, { name: "big", "param:W": 8 });
  await block("slice", 10, 14, { name: "low_half", "param:IN_WIDTH": 8, "param:WIDTH": 4 });
  await block("acc", 20, 13, { name: "little" });
  await block("and", 30, 8, { name: "and_both" });
  await wire([[2, 4], [20, 4]]);
  await wire([[16, 4], [16, 14], [20, 14]]);
  await wire([[2, 6], [18, 6], [18, 5], [20, 5]]);
  await wire([[17, 6], [17, 15], [20, 15]]);
  await wire([[2, 8], [19, 8], [19, 6], [20, 6]]);
  await wire([[6, 8], [6, 15], [10, 15]]);
  await wire([[14, 15], [15, 15], [15, 16], [20, 16]], "low");
  await wire([[2, 10], [12, 10], [12, 7], [20, 7]]);
  await wire([[12, 10], [12, 17], [20, 17]]);
  await wire([[24, 4], [40, 4]]);
  await wire([[24, 5], [27, 5], [27, 9], [30, 9]], "zero8");
  await wire([[24, 14], [40, 14]]);
  await wire([[24, 15], [27, 15], [27, 10], [30, 10]], "zero4");
  await wire([[34, 9], [40, 9]]);
  await nothing();
  await whole("levels, drawn");
  const up = await status();
  expect("levels, from the bottom up: what was drawn", [up.instances, up.wires, up.nets], [4, 14, 3]);
  // The two are in the order of the IDs they were given, which is not
  // told here; each has its step under it.
  const treeUp = await page.locator("#tree li .name").allTextContents();
  expect("and the tree of it", [treeUp[0], [treeUp[1], treeUp[3]].sort(), treeUp[2], treeUp[4]], ["levels", ["big", "little"], "calc", "calc"]);
  await shot("up-levels");
  await keep("levels_up", ["step", "acc", "levels"]);
  console.log("hier: the three modules of levels drawn from the bottom up: 11 instances, 32 wires");

  // ---- Flat, and then by making blocks ----

  await begin("levels_blocks", ["levels"]);
  await set({ note: "Drawn flat in the browser by tests/hier.mjs, and then made into blocks." });
  await port("in", 2, 16, { name: "clk" });
  await port("in", 2, 18, { name: "rst" });
  await port("in", 2, 5, { name: "d", width: 8 });
  await port("in", 2, 13, { name: "sub" });
  /// The logic of one accumulator, `bits` wide, `down` the sheet.
  const group = async (bits, down) => {
    const y = (row) => row + down;
    await block("add", 12, y(3), { name: `plus${bits}`, "param:WIDTH": bits });
    await block("sub", 12, y(9), { name: `minus${bits}`, "param:WIDTH": bits });
    await block("mux", 22, y(6), { name: `pick${bits}`, "param:WIDTH": bits });
    await block("reg", 32, y(6), { name: `hold${bits}`, "param:WIDTH": bits });
    await block("reduce_or", 40, y(13), { name: `some${bits}`, "param:WIDTH": bits });
    await block("not", 46, y(13), { name: `none${bits}` });
    await wire([[16, y(4)], [19, y(4)], [19, y(7)], [22, y(7)]], `sum${bits}`);
    await wire([[16, y(10)], [19, y(10)], [19, y(8)], [22, y(8)]], `diff${bits}`);
    await wire([[26, y(7)], [29, y(7)], [29, y(8)], [32, y(8)]], `next${bits}`);
    await wire([[44, y(14)], [46, y(14)]], `any${bits}`);
  };
  /// The count out of a group to its port, and back to its adder, its
  /// subtractor and its test for zero.
  const count = async (down) => {
    const y = (row) => row + down;
    await wire([[36, y(7)], [54, y(7)]]);
    await wire([[38, y(7)], [38, y(1)], [10, y(1)], [10, y(4)], [12, y(4)]]);
    await wire([[10, y(4)], [10, y(10)], [12, y(10)]]);
    await wire([[38, y(7)], [38, y(14)], [40, y(14)]]);
  };
  await group(8, 0);
  await port("out", 54, 7, { name: "wide", width: 8 });
  await count(0);
  await wire([[2, 5], [12, 5]]);
  await wire([[8, 5], [8, 11], [12, 11]]);
  await wire([[2, 13], [21, 13], [21, 9], [22, 9]]);
  await wire([[2, 16], [30, 16], [30, 7], [32, 7]]);
  await wire([[2, 18], [31, 18], [31, 10], [32, 10]]);

  await group(4, 24);
  await port("out", 54, 31, { name: "narrow", width: 4 });
  await count(24);
  await wire([[7, 13], [7, 37], [21, 37], [21, 33], [22, 33]]);
  await wire([[4, 16], [4, 40], [30, 40], [30, 31], [32, 31]]);
  await wire([[5, 18], [5, 42], [31, 42], [31, 34], [32, 34]]);
  // The low half of d, to the second group.
  await block("slice", 12, 46, { name: "low_half", "param:IN_WIDTH": 8, "param:WIDTH": 4 });
  await wire([[3, 5], [3, 47], [12, 47]]);
  await wire([[16, 47], [18, 47], [18, 44], [9, 44], [9, 29], [12, 29]], "low");
  await wire([[9, 35], [12, 35]]);
  // Both zero.
  await block("and", 58, 20, { name: "and_both" });
  await port("out", 68, 21, { name: "both" });
  await wire([[50, 14], [56, 14], [56, 21], [58, 21]], "zero8");
  await wire([[50, 38], [56, 38], [56, 22], [58, 22]], "zero4");
  await wire([[62, 21], [68, 21]]);
  await nothing();
  await whole("levels, drawn flat");
  const flat = await status();
  expect("levels, flat: what was drawn", [flat.instances, flat.wires, flat.nets], [14, 30, 11]);
  await shot("flat");

  /// Makes a block of the blocks at these places, named `module`, and
  /// names the instance that stands for them.
  const makeBlock = async (places, module, name) => {
    await nothing();
    for (const [number, [x, y]] of places.entries()) {
      await press(x + 2, y + 1, { shift: number > 0 });
    }
    expect(`${module}: what is selected to make it of`, (await status()).selection.length, places.length);
    await set({ "make-block": module });
    expect(`${module}: made, and its instance selected`, [(await status()).selection.length, await page.locator("#properties h2").textContent()], [1, `instance ${module}`]);
    await set({ name });
  };
  /// The names of what is selected one after another, by a press on
  /// each: `[x, y, name]`.
  const rename = async (things) => {
    for (const [x, y, name] of things) {
      await nothing();
      await press(x, y);
      await set({ name });
    }
  };
  for (const [bits, down, name] of [
    [8, 0, "big"],
    [4, 24, "little"],
  ]) {
    const y = (row) => row + down;
    // The six of one accumulator; then, inside it, the three of its
    // step. What is inside keeps the place it had.
    await makeBlock([[12, y(3)], [12, y(9)], [22, y(6)], [32, y(6)], [40, y(13)], [46, y(13)]], `acc${bits}`, name);
    await page.click(`#tree li:has(.name:text-is("${name}")) .name`);
    await settled();
    expect(`inside ${name}`, [(await status()).module, (await status()).instances], [`acc${bits}`, 6]);
    await makeBlock([[12, y(3)], [12, y(9)], [22, y(6)]], `step${bits}`, "calc");
    expect(`${name}: three of its six are in its step`, (await status()).instances, 4);
    // The names the Verilog has for what is inside each.
    await rename([
      [27.5, y(7), "next"],
      [45, y(14), "any"],
      [34, y(8), "hold"],
      [42, y(14), "some"],
      [48, y(14), "none"],
    ]);
    await page.click(`#tree li[data-path$="/${await page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status).selection[0] ?? "")}"] .name`).catch(() => {});
    await nothing();
    // Into the step: it is the one instance of a module inside here.
    const inner = await page.locator("#tree li.on + li .name").first();
    await inner.click();
    await settled();
    expect(`inside the step of ${name}`, [(await status()).module, (await status()).instances, (await status()).path.length], [`step${bits}`, 3, 2]);
    await rename([
      [17.5, y(4), "sum"],
      [17.5, y(10), "diff"],
      [14, y(4.4), "plus"],
      [14, y(10.4), "minus"],
      [24, y(7.4), "pick"],
    ]);
    await nothing();
    await page.click("#tree li:first-child .name");
    await settled();
  }
  await nothing();
  expect("levels, in blocks: the modules", await page.locator("#modules li .name").allTextContents(), ["acc4", "acc8", "levels", "step4", "step8"]);
  // The two are in the order of the IDs they were given, which is not
  // told here; each has its step under it.
  const tree = await page.locator("#tree li .name").allTextContents();
  expect("and the tree of it", [tree[0], [tree[1], tree[3]].sort(), tree[2], tree[4]], ["levels", ["big", "little"], "calc", "calc"]);
  const blocks = await status();
  expect("levels, in blocks: what is left at the top", [blocks.module, blocks.instances], ["levels", 4]);
  await shot("blocks");
  await keep("levels_blocks", ["acc4", "acc8", "levels", "step4", "step8"]);
  console.log("hier: levels drawn flat, 14 instances and 30 wires, and made into four blocks in two levels");

  // ---- Going in and out of a large design ----

  // 2,000 blocks: four groups of five leaves of a hundred, simulated,
  // with every net of every leaf changing every cycle.
  await page.goto(`${base}?nested=4x5`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 60000 });
  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 20000 });
  await page.selectOption("#sim-powerup", "zero");
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 });
  await page.click("#sim-cycle");
  await settled();
  const rows = await page.locator("#tree li").count();
  expect("the tree: the top, four groups, twenty leaves", rows, 25);
  /// Presses one row of the tree after another, a frame apart, and
  /// times each: from the press to the frame that shows that level,
  /// and to that level's values being on its wires.
  const moves = await page.evaluate(async () => {
    const frame = () => new Promise((done) => requestAnimationFrame(done));
    const rows = [...document.querySelectorAll("#tree li")];
    const canvas = document.querySelector("#schematic");
    const sim = document.querySelector("#sim");
    const where = () => (JSON.parse(canvas.dataset.status).path ?? ["-"]).join("/");
    const taken = [];
    // Down into a leaf, across to a leaf of another group, up to its
    // group, up to the top, over and over.
    const order = [1, 2, 8, 7, 0, 13, 14, 20, 19, 0];
    for (let round = 0; round < 6; round += 1) {
      for (const number of order) {
        const row = rows[number];
        const wanted = row.dataset.path ?? "";
        const began = performance.now();
        row.querySelector(".name").click();
        let shown = 0;
        let frames = 0;
        // The sheet shows the level on the next frame; its values come
        // from the worker a moment later. What the page says of itself
        // is written just after the frame is drawn, so it is read then,
        // and the time is that of the frame.
        while (performance.now() - began < 2000) {
          const drawn = await frame();
          await new Promise((done) => setTimeout(done, 0));
          frames += 1;
          if (shown === 0 && where() === wanted) {
            shown = drawn - began;
          }
          if (shown > 0 && sim.dataset.look === wanted) {
            break;
          }
        }
        taken.push({ shown, values: performance.now() - began, frames, paint: Number(canvas.dataset.paint), items: Number(canvas.dataset.items) });
        await frame();
      }
    }
    return taken;
  });
  const sorted = (values) => [...values].sort((a, b) => a - b);
  const middle = (values) => sorted(values)[Math.floor(values.length / 2)];
  const most = (values) => sorted(values).at(-1);
  const of = (key) => moves.map((move) => move[key]);
  console.log("");
  console.log("| Going into and out of instances, 2,000 blocks in three levels, simulating | Moves | To the frame that shows the level, median ms | Longest | To its values on the wires, median ms | Longest | Paint, median ms | Longest | Items at most |");
  console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
  console.log(`| by the tree, down to leaves, across and up | ${moves.length} | ${middle(of("shown")).toFixed(1)} | ${most(of("shown")).toFixed(1)} | ${middle(of("values")).toFixed(1)} | ${most(of("values")).toFixed(1)} | ${middle(of("paint")).toFixed(2)} | ${most(of("paint")).toFixed(2)} | ${most(of("items"))} |`);
  expect("every move was shown", moves.every((move) => move.shown > 0), true);
  expect("the level is on the sheet at the next frame after the press", most(of("shown")) < 25, true);
  expect("and drawing it takes a small part of a frame", most(of("paint")) < 8, true);
  expect("and its values within a tenth of a second", most(of("values")) < 100, true);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`hier: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("");
console.log("hier test passed: levels drawn from the bottom up, and flat and then made into blocks; and going in and out of a large design is within a frame or two");
