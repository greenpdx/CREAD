// A Verilog block, in a headless browser, on the project kept with the
// application (`?project=vblock`): a memory written in Verilog, brought
// in by `creda import`, and a module that places it twice.
//
// The kept design is simulated. Then the block is placed from the
// palette in a new module and wired by hand, simulated, saved to a zip
// and opened again, and simulated again.
//
//   node tests/verilog.mjs [screenshot.png]      after `npm run build`

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const screenshot = process.argv[2];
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

  // ---- The kept design ----

  expect("the modules: the block, marked as Verilog, and the one that is drawn", [await texts("#modules li .name"), await texts("#modules [data-verilog]")], [["store", "vblock"], ["verilog"]]);
  expect("the block is in the palette", await page.locator('#palette [data-tool="store"]').getAttribute("title"), "a Verilog block of this project");
  expect("nothing unfinished, nothing unsaved", [await problems(), await page.getAttribute("#project-name", "data-dirty")], [[], "false"]);
  expect("a word written to both and read back: the second is given it inverted", await store("0x16", 1, ["first", "second"]), ["16", "e9"]);

  // There is no drawing of it, to show or to go into: its name opens the
  // block designer, where its pins are arranged, and the sheet stays.
  await page.click('#modules [data-module="store"] .name');
  await settled();
  expect("the block is not shown as a sheet, but in the designer", [(await status()).module, await page.getAttribute("#block-designer", "data-block")], ["vblock", "store"]);
  await page.click("#block-close");
  await settled();
  await nothing();
  await press(22, 6);
  expect("one of the two, selected", await texts("#properties h2"), ["instance a"]);
  await page.keyboard.press("Enter");
  await settled();
  expect("and not gone into", [(await status()).module, await page.textContent("#hint")], ["vblock", "`a` is a `store`, a Verilog block: there is nothing drawn inside it to show"]);

  // ---- Placed from the palette, and wired ----

  await page.fill("#new-module", "one");
  await page.click("#add-module");
  await settled();
  await port("in", 2, 4, { name: "clk" });
  await port("in", 2, 6, { name: "we" });
  await port("in", 2, 8, { name: "waddr", width: 2 });
  await port("in", 2, 10, { name: "wdata", width: 8 });
  await port("in", 2, 12, { name: "raddr", width: 2 });
  await port("out", 32, 4, { name: "word", width: 8 });
  await tool("store");
  await press(22, 4);
  await accepted("placing the Verilog block");
  await tool("select");
  await press(22, 6);
  await set({ name: "ram" });
  expect("its pins are the Verilog's ports, in the order declared", await texts("#properties label span:first-child"), ["name", "of", "note", "clk", "we", "waddr", "wdata", "raddr", "rdata", "make a block named"]);
  await wire([[2, 4], [20, 4]]);
  await wire([[2, 6], [16, 6], [16, 5], [20, 5]]);
  await wire([[2, 8], [17, 8], [17, 6], [20, 6]]);
  await wire([[2, 10], [18, 10], [18, 7], [20, 7]]);
  await wire([[2, 12], [19, 12], [19, 8], [20, 8]]);
  await wire([[24, 4], [32, 4]]);
  await nothing();
  expect("placed and wired: one instance, six wires, nothing unfinished", [(await status()).instances, (await status()).wires, await problems()], [1, 6, []]);
  await page.hover('#modules [data-module="one"]');
  await page.click('#modules [data-module="one"] [data-act="top"]');
  await settled();
  await page.click("#fit");
  await settled();
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  expect("simulated: a word written and read back", await store("0xa7", 2, ["word"]), ["a7"]);

  // ---- Saved, and opened again ----

  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
  const zip = Buffer.concat(await (await download.createReadStream()).toArray());
  expect("the zip has the block's two files and both modules", ["modules/one.ron", "modules/vblock.ron", "verilog/store.json", "verilog/store.v"].every((name) => zip.includes(name)), true);
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  expect("a page loaded afresh has the demo, with no Verilog", await texts("#modules li .name"), ["alu_demo", "counter", "lfsr"]);
  await page.setInputFiles("#zip-input", { name: "vblock.zip", mimeType: "application/zip", buffer: zip });
  await page.waitForFunction(() => document.querySelectorAll("#modules li").length === 3, null, { timeout: 5000 }).catch(() => {});
  await settled();
  expect("opened again: the three modules, the new one the top and on the sheet", [await texts("#modules li .name"), await texts("#modules [data-verilog]"), (await status()).module, (await status()).instances], [["one", "store", "vblock"], ["verilog"], "one", 1]);
  expect("nothing unsaved, nothing unfinished", [await page.getAttribute("#project-name", "data-dirty"), await problems()], ["false", []]);
  expect("and it simulates as before", await store("0x3c", 3, ["word"]), ["3c"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`verilog: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("verilog test passed: a Verilog block simulated in the kept design, placed from the palette and wired, saved to a zip, opened again and simulated");
