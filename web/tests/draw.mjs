// Draws a counter and a small ALU in the browser with the mouse and the
// keyboard, as a person would, saves each to a folder, loads the page
// afresh, opens each again and finds it unchanged. The files the browser
// saved are then written to disk for `cargo xtask web` to simulate
// against the Verilog they were drawn from. On the counter it also goes
// through the rows of the ChipInventor table that the editor answers.
//
//   node tests/draw.mjs <folder> [screenshots]      after `npm run build`
//
// <folder> gets a folder for each project. With [screenshots], a folder
// too, pictures are taken along the way.

import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const [out, shots] = process.argv.slice(2);
if (!out) {
  console.error("usage: node tests/draw.mjs <folder> [screenshots]");
  process.exit(2);
}
const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  // The folder dialog cannot be shown without a head. The function that
  // would show it gives a folder of the browser's private file system
  // instead: the one this script last named.
  await page.addInitScript(() => {
    window.showDirectoryPicker = async () => (await navigator.storage.getDirectory()).getDirectoryHandle(localStorage.getItem("folder") ?? "none", { create: true });
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => {
    errors.push(`asked: ${dialog.message()}`);
    void dialog.accept();
  });
  await page.goto(`${url}?project=counter`);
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

  const problems = () => page.locator("#problems li").allTextContents();
  const shot = async (name) => {
    if (shots) {
      await mkdir(shots, { recursive: true });
      await page.screenshot({ path: join(shots, `${name}.png`) });
    }
  };
  // Whatever the editor refuses, it says; nothing here should be.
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
  /// Puts a block down with its corner at a place, and sets its fields.
  const block = async (of, x, y, fields) => {
    await tool(of);
    await press(x + 2, y + 1);
    await accepted(`placing ${of}`);
    await tool("select");
    await press(x + 2, y + 1);
    await set(fields);
  };
  /// Puts a port down, and sets its fields.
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

  /// A new project of one module with the project's name.
  const begin = async (name) => {
    await page.evaluate((name) => localStorage.setItem("folder", name), name);
    await page.click("#file-menu").then(() => page.click("#new"));
    // The new project's name is in its field before another is typed.
    await page.waitForFunction(() => document.querySelector("#project-name")?.value === "untitled", null, { timeout: 5000 });
    await page.fill("#project-name", name);
    await page.press("#project-name", "Enter");
    await page.fill("#new-module", name);
    await page.click("#add-module");
    await page.hover(`#modules [data-module="${name}"]`);
    await page.click(`#modules [data-module="${name}"] [data-act="top"]`);
    await page.hover('#modules [data-module="main"]');
    await page.click('#modules [data-module="main"] [data-act="remove"]');
    await settled();
    expect(`${name}: its one module`, await page.locator("#modules li .name").allTextContents(), [name]);
  };
  /// The files of a folder of the browser's file system.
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
  /// Writes a project's files to disk, in place of any there.
  const writeOut = async (name, saved) => {
    await rm(join(out, name), { recursive: true, force: true });
    for (const [path, text] of Object.entries(saved)) {
      await mkdir(dirname(join(out, name, path)), { recursive: true });
      await writeFile(join(out, name, path), text);
    }
  };
  /// Saves the project, loads the page afresh, opens the project again
  /// and sees that it is as it was. Writes the saved files to disk.
  const keep = async (name, counts) => {
    expect(`${name}: nothing unfinished or wrong`, await problems(), ["nothing unfinished or wrong"]);
    const drawn = await status();
    expect(`${name}: what was drawn`, [drawn.instances, drawn.wires, drawn.nets], counts);
    await page.click("#fit");
    await settled();
    await shot(name);
    await page.keyboard.press("Control+s");
    await page.waitForFunction(() => document.querySelector("#hint").textContent.startsWith("saved to the folder"), null, { timeout: 5000 });
    const saved = await files(name);
    expect(`${name}: the files saved`, Object.keys(saved).sort(), ["creda.toml", `modules/${name}.ron`]);

    await page.reload();
    await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
    await page.click("#file-menu").then(() => page.click("#reopen"));
    await page.waitForFunction((name) => JSON.parse(document.querySelector("#schematic").dataset.status).module === name, name, { timeout: 5000 });
    await settled();
    const again = await status();
    expect(`${name}: opened again`, [again.instances, again.wires, again.nets], counts);
    // Nothing to save: what would be written is what was read.
    expect(`${name}: unchanged`, await page.getAttribute("#project-name", "data-dirty"), "false");
    expect(`${name}: still nothing wrong`, await problems(), ["nothing unfinished or wrong"]);
    // And a save writes nothing.
    await page.keyboard.press("Control+s");
    await page.waitForFunction(() => document.querySelector("#hint").textContent === "nothing had changed", null, { timeout: 5000 }).catch(() => {});
    expect(`${name}: a second save`, await page.textContent("#hint"), "nothing had changed");
    expect(`${name}: the files after it`, await files(name), saved);

    await writeOut(name, saved);
  };

  // ---- The counter of tests/designs/counter ----

  await begin("counter");
  await set({ note: "Drawn in the browser by tests/draw.mjs.", "new-param": "WIDTH" });
  await set({ "default:WIDTH": 8 });
  await port("in", 2, 10, { name: "clk" });
  await port("in", 2, 14, { name: "rst" });
  await port("in", 2, 12, { name: "en" });
  await port("out", 40, 8, { name: "q", width: "WIDTH" });
  await port("out", 40, 16, { name: "wrap" });
  await block("const", 4, 7, { name: "step", "param:WIDTH": "WIDTH", "param:VALUE": 1 });
  await block("add", 12, 6, { name: "inc", "param:WIDTH": "WIDTH" });
  await block("reg", 22, 7, { name: "count", "param:WIDTH": "WIDTH", note: "reset wins over enable" });
  await block("reduce_and", 30, 15, { name: "all_ones", "param:WIDTH": "WIDTH" });
  await wire([[8, 8], [12, 8]], "one");
  await wire([[16, 7], [18, 7], [18, 9], [22, 9]], "next");
  await wire([[2, 10], [19, 10], [19, 8], [22, 8]]);
  await wire([[2, 12], [20, 12], [20, 10], [22, 10]]);
  await wire([[2, 14], [21, 14], [21, 11], [22, 11]]);
  await wire([[26, 8], [40, 8]]);
  await wire([[28, 8], [28, 16], [30, 16]]);
  await wire([[28, 8], [28, 4], [10, 4], [10, 7], [12, 7]]);
  await wire([[34, 16], [40, 16]]);
  await keep("counter", [4, 9, 2]);

  // ---- The table of ChipInventor's problems, on the counter ----

  // Row 1, components huge compared to the workspace: the whole counter
  // takes a part of the sheet, and a symbol is as tall as its pins need.
  const fitted = await view();
  expect("row 1: the register, four pins a side at most, is five units tall", Math.round(5 * fitted.zoom) < box.height / 6, true);

  // Row 4, wires on top of other wires: a wire from `rst` straight up
  // would run along the upright part of `next`. It is refused, and the
  // page says why. Crossing `en` on the way is no fault.
  await tool("wire");
  await press(18, 14);
  await page.mouse.move(...(await point(18, 5.4)));
  await settled();
  await shot("row4-refused");
  await press(18, 5.4);
  expect("row 4: a wire along another net", await page.textContent("#hint"), "a wire cannot run along a wire of `next`, from (18, 7) to (18, 9)");
  expect("row 4: and nothing was drawn", (await status()).wires, 9);
  await page.keyboard.press("Escape");

  // Row 3, no way to adjust a wire: the top of the wire that carries q
  // back is dragged up one, and its sides stretch; nothing else changes.
  await tool("select");
  await page.mouse.move(...(await point(20, 4)));
  await page.mouse.down();
  await page.mouse.move(...(await point(20, 3.5)), { steps: 3 });
  await page.mouse.move(...(await point(20, 3)), { steps: 3 });
  await page.mouse.up();
  await settled();
  await accepted("row 3: dragging a segment");
  await shot("row3-dragged");
  expect("row 3: still nothing unfinished or wrong", await problems(), ["nothing unfinished or wrong"]);
  expect("row 3: the file has changed", await page.getAttribute("#project-name", "data-dirty"), "true");
  await page.keyboard.press("Control+z");
  await settled();
  expect("row 3: undone, as saved", await page.getAttribute("#project-name", "data-dirty"), "false");

  // Row 2, zoomed out, connections miss: at a tenth of the usual size,
  // 1.6 pixels to a grid unit, two inverters are put down far apart. A
  // wire let go 8 pixels from a pin connects to it; one let go 20
  // pixels away does not, and its end is listed as loose.
  await page.mouse.move(box.x + 300, box.y + 300);
  await page.mouse.wheel(0, Math.log(fitted.zoom / 1.6) / 0.002);
  await settled();
  const far = (await view()).zoom;
  expect("row 2: a tenth of the usual size", Math.abs(far - 1.6) < 0.01, true);
  await tool("not");
  await press(102, 100);
  await tool("not");
  await press(302, 100);
  await tool("wire");
  const from = await point(104, 100);
  const to = await point(300, 100);
  await page.mouse.move(from[0] + 5, from[1] - 6);
  await page.mouse.down();
  await page.mouse.move(to[0] - 60, to[1] + 30, { steps: 4 });
  await page.mouse.move(to[0] - 6, to[1] + 5, { steps: 4 });
  await settled();
  expect("row 2: the pin is marked before the button is let go", (await status()).hover, "not_1.A");
  await shot("row2-zoomed-out");
  await page.mouse.up();
  await settled();
  const joined = await status();
  // All that is left to say is that the first inverter has no input.
  expect("row 2: let go 8 pixels off, connected", [joined.wires, joined.nets, joined.message, await problems()], [10, 3, null, ["not yet a circuit: module `counter`: instance `not_0`: input pin `A` is not connected"]]);
  const loose = await point(304, 100);
  await page.mouse.move(loose[0], loose[1]);
  await page.mouse.down();
  await page.mouse.move(loose[0] + 60, loose[1] + 12, { steps: 4 });
  await page.mouse.move(loose[0] + 100, loose[1] + 20, { steps: 4 });
  await page.mouse.up();
  await settled();
  const listed = await problems();
  expect("row 2: let go in the open, the end is loose", listed.filter((text) => text.includes("ends on nothing")).length, 1);
  await page.mouse.move(to[0] - 14, to[1] + 14);
  await settled();
  expect("row 2: 20 pixels off, no pin is marked", (await status()).hover, null);
  for (let step = 0; step < 4; step += 1) {
    await page.keyboard.press("Control+z");
  }
  await settled();
  expect("the counter is as saved again", [(await status()).wires, await page.getAttribute("#project-name", "data-dirty")], [9, "false"]);

  // ---- The small ALU of tests/designs/mini_alu ----

  await begin("mini_alu");
  await set({ note: "Drawn in the browser by tests/draw.mjs.", "new-param": "WIDTH" });
  await set({ "default:WIDTH": 8 });
  await port("in", 2, 5, { name: "a", width: "WIDTH" });
  await port("in", 2, 6, { name: "b", width: "WIDTH" });
  await port("in", 2, 27, { name: "op", width: 2 });
  await port("out", 50, 11, { name: "y", width: "WIDTH" });
  await port("out", 50, 15, { name: "zero" });
  const word = { "param:WIDTH": "WIDTH" };
  await block("add", 12, 4, { name: "sum", ...word });
  await block("sub", 12, 9, { name: "difference", ...word });
  await block("and", 12, 14, { name: "both", ...word });
  await block("xor", 12, 19, { name: "either", ...word });
  await block("mux", 24, 6, { name: "arith", ...word });
  await block("mux", 24, 16, { name: "bitwise", ...word });
  await block("mux", 34, 10, { name: "result", ...word });
  await block("slice", 12, 26, { name: "op0", "param:IN_WIDTH": 2 });
  await block("slice", 12, 30, { name: "op1", "param:IN_WIDTH": 2, "param:OFFSET": 1 });
  await block("const", 34, 18, { name: "nothing", ...word });
  await block("eq", 42, 14, { name: "is_zero", ...word });
  // The inputs, each to four blocks.
  await wire([[2, 5], [12, 5]]);
  await wire([[6, 5], [6, 10], [12, 10]]);
  await wire([[6, 10], [6, 15], [12, 15]]);
  await wire([[6, 15], [6, 20], [12, 20]]);
  await wire([[2, 6], [12, 6]]);
  await wire([[8, 6], [8, 11], [12, 11]]);
  await wire([[8, 11], [8, 16], [12, 16]]);
  await wire([[8, 16], [8, 21], [12, 21]]);
  // The four results into the first two muxes, and those into the last.
  await wire([[16, 5], [20, 5], [20, 7], [24, 7]]);
  await wire([[16, 10], [21, 10], [21, 8], [24, 8]]);
  await wire([[16, 15], [20, 15], [20, 17], [24, 17]]);
  await wire([[16, 20], [21, 20], [21, 18], [24, 18]]);
  await wire([[28, 7], [31, 7], [31, 11], [34, 11]]);
  await wire([[28, 17], [31, 17], [31, 12], [34, 12]]);
  // The two bits of the operation.
  await wire([[2, 27], [12, 27]]);
  await wire([[6, 27], [6, 31], [12, 31]]);
  await wire([[16, 27], [22, 27], [22, 19], [24, 19]], "subtract_or_xor");
  await wire([[22, 19], [22, 9], [24, 9]]);
  await wire([[16, 31], [32, 31], [32, 13], [34, 13]], "bitwise_not_arith");
  // The result, and whether it is zero.
  await wire([[38, 11], [50, 11]]);
  await wire([[40, 11], [40, 15], [42, 15]]);
  await wire([[38, 19], [40, 19], [40, 16], [42, 16]]);
  await wire([[46, 15], [50, 15]]);
  await keep("mini_alu", [11, 23, 9]);

  // ---- The ALU, live: the fifth row of ChipInventor's table ----

  // Simulation needed the clock running. Here there is no clock at all:
  // an input is typed, and the result is on the sheet by the next frame.
  const ONE = [0x56, 0xd3, 0x64];
  const ZERO = [0x1f, 0x6f, 0x37];
  const pixel = async (x, y) => {
    const now = await view();
    return page.evaluate(
      ([px, py]) => Array.from(document.querySelector("#schematic").getContext("2d").getImageData(px, py, 1, 1).data.slice(0, 3)),
      [Math.floor((x - now.x) * now.zoom), Math.floor((y - now.y) * now.zoom)],
    );
  };
  const give = async (name, value) => {
    const field = page.locator(`#sim [data-input="${name}"] input`);
    await field.fill(String(value));
    await field.press("Enter");
  };
  // What the panel and the sheet show once the worker has answered for
  // time `time`: the outputs as written, and the color of the wire to
  // `zero`.
  const result = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
    const out = (name) => page.textContent(`#sim [data-output="${name}"] output`);
    return [await out("y"), await out("zero"), await pixel(48, 15)];
  };
  await page.click("#sim-toggle");
  expect("row 5: nothing given yet, 0 + 0", await result(0), ["00", "1", ONE]);
  await give("a", 3);
  await give("b", "0x05");
  expect("row 5: 3 + 5, with no clock", await result(2), ["08", "0", ZERO]);
  await shot("row5-live");
  await give("op", 1);
  expect("row 5: 3 - 5", await result(3), ["fe", "0", ZERO]);
  await give("op", 3);
  expect("row 5: 3 ^ 5", await result(4), ["06", "0", ZERO]);
  await give("b", 3);
  expect("row 5: 3 ^ 3 is zero, and the wire says so", await result(5), ["00", "1", ONE]);
  const lag = Number(await page.getAttribute("#sim", "data-lag"));
  expect("row 5: on the sheet within 50 ms of the key", lag > 0 && lag < 50, true);
  // What does not fit is refused in words, and the field put back.
  await give("a", 256);
  await page.waitForFunction(() => document.querySelector("#hint").textContent.includes("does not fit"), null, { timeout: 5000 }).catch(() => {});
  expect("row 5: a value too wide", [await page.textContent("#hint"), await page.inputValue('#sim [data-input="a"] input')], ["`256` does not fit in 8 bits", "3"]);
  // An unknown input makes an unknown result, drawn as one.
  await give("a", "x");
  const unknown = await result(6);
  expect("row 5: X in, X out", [unknown[0], unknown[1], unknown[2]], ["xx", "x", [0xf8, 0x51, 0x49]]);
  await page.click("#sim-toggle");
  await settled();
  expect("simulating changed nothing in the files", await page.getAttribute("#project-name", "data-dirty"), "false");
  console.log(`live: an input typed is on the sheet ${lag.toFixed(1)} ms later`);

  // ---- Probes are kept with the design ----

  // Two probes, on the result and on the flag, the first written in
  // decimal. Saved, the project is in format 2, which is the format that
  // has probes; opened again after the page is loaded afresh, the
  // waveform has the same rows, written the same way.
  const rows = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.map((row) => [row.name, row.radix]));
  const rowsAre = (count) => page.waitForFunction((count) => JSON.parse(document.querySelector("#waveform")?.dataset.status ?? "null")?.rows.length === count, count, { timeout: 5000 }).catch(() => {});
  await page.click("#sim-toggle");
  await page.waitForSelector("#waveform", { timeout: 5000 });
  await page.click("#fit");
  await tool("select");
  for (const [x, y] of [[45, 11], [48, 15]]) {
    await press(x, y);
    await page.keyboard.press("p");
  }
  await rowsAre(2);
  const waveBox = await page.locator("#waveform").boundingBox();
  await page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 11);
  await page.selectOption("#wave-radix", "decimal");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0].radix === "decimal", null, { timeout: 5000 }).catch(() => {});
  expect("probes: two rows", await rows(), [["y", "decimal"], ["zero", "hex"]]);
  await shot("probes");
  await page.click("#sim-toggle");
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => document.querySelector("#hint").textContent.startsWith("saved to the folder"), null, { timeout: 5000 }).catch(() => {});
  expect("probes: both files are written, the project's for its format", await page.textContent("#hint"), "saved to the folder mini_alu: creda.toml, modules/mini_alu.ron");
  const probed = await files("mini_alu");
  expect("probes: format 2", probed["creda.toml"], 'name = "mini_alu"\ntop = "mini_alu"\nformat = 2\n');
  const module = probed["modules/mini_alu.ron"];
  expect("probes: in the file, in order, with how they are written", [module.match(/^    Probe\(/gm)?.length, /Probe\(id: "b_[a-z0-9]{4}", of: "p_[a-z0-9]{4}", radix: Dec\),\n    Probe\(id: "b_[a-z0-9]{4}", of: "p_[a-z0-9]{4}", radix: Hex\),/.test(module)], [2, true]);
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.click("#file-menu").then(() => page.click("#reopen"));
  await page.waitForFunction(() => JSON.parse(document.querySelector("#schematic").dataset.status).module === "mini_alu", null, { timeout: 5000 });
  expect("probes: opened again, nothing to save", await page.getAttribute("#project-name", "data-dirty"), "false");
  await page.click("#sim-toggle");
  await rowsAre(2);
  expect("probes: the same rows after opening again", await rows(), [["y", "decimal"], ["zero", "hex"]]);
  await page.click("#sim-toggle");
  // The command line gets the project with its probes, in format 2.
  await writeOut("mini_alu", probed);

  expect("errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`drawing failed:\n  ${failures.join("\n  ")}`);
  process.exit(1);
}
console.log(`drawing passed: a counter and a small ALU drawn in the browser, saved, opened again unchanged, and written to ${out}`);
