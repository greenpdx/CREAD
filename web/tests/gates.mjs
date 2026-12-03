// Gates with as many inputs as they are given, in a headless browser:
// the palette in its groups and its search, a preset placed, its number
// of inputs changed with wires on it, and a NAND of three simulated.
//
//   node tests/gates.mjs [screenshot.png]      after `npm run build`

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
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(`${url}?project=counter`);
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
  const trimmed = async (selector) => (await texts(selector)).map((text) => text.trim());
  const field = (key) =>
    page.evaluate((key) => {
      const control = document.querySelector(`#properties [data-field="${key}"]`)?.querySelector("input, select, output");
      return control ? (control.value ?? control.textContent) : null;
    }, key);
  const set = async (key, value) => {
    const input = page.locator(`#properties [data-field="${key}"] input`);
    await input.fill(String(value));
    await input.press("Enter");
    await settled();
  };
  const hint = () => page.textContent("#hint");
  const port = async (dir, x, y, name) => {
    await tool(`port:${dir}`);
    await press(x, y);
    await tool("select");
    await press(dir === "in" ? x - 0.8 : x + 0.8, y);
    await set("name", name);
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
    await tool("select");
  };

  // ---- The palette ----

  expect("the palette in its groups", await trimmed("#palette summary"), ["Ports", "Gates", "Reduce", "Arithmetic", "Compare", "Select", "Storage", "Bus", "Library"]);
  expect("the gates, each once", await trimmed('#palette [data-group="Gates"] button'), ["not", "buf", "and", "or", "xor", "nand", "nor", "xnor", "tristate"]);
  // Looked for by a part of its name, or of what it does.
  await page.fill("#palette-search", "nand");
  expect("looked for: the gate, and it with its parameters set", await trimmed("#palette button"), ["nand", "nand3", "nand4", "nand16", "nand32", "nand64"]);
  await page.fill("#palette-search", "inverted");
  expect("by what it does", await trimmed("#palette button"), ["nand", "nor", "xnor"]);
  await page.fill("#palette-search", "64 bits");
  expect("every gate as a bus of 64 bits", (await trimmed("#palette button")).sort(), ["and64", "nand64", "nor64", "or64", "xnor64", "xor64"]);
  await page.fill("#palette-search", "zzz");
  expect("nothing called that", [await trimmed("#palette button"), await trimmed("#palette-none")], [[], ["nothing is called that"]]);

  // ---- A NAND of three, in a module of its own ----

  await page.fill("#palette-search", "");
  await page.fill("#new-module", "three");
  await page.click("#add-module");
  await settled();
  await page.hover('#modules [data-module="three"]');
  await page.click('#modules [data-module="three"] [data-act="top"]');
  await port("in", 2, 5, "a");
  await port("in", 2, 7, "b");
  await port("in", 2, 9, "c");
  await port("out", 24, 5, "y");
  await page.fill("#palette-search", "nand3");
  await tool("nand3");
  await press(12, 5);
  await page.fill("#palette-search", "");
  await tool("select");
  await press(12, 6.5);
  expect("a preset places the block it is, with its parameter set", [await trimmed("#properties h2"), await field("of"), await field("param:INPUTS")], [["instance nand_0"], "nand", "3"]);
  expect("its pins, by name, each on nothing yet", [await field("pin:A"), await field("pin:B"), await field("pin:C"), await field("pin:Y"), await field("pin:D")], ["", "", "", "", null]);
  await wire([[2, 5], [10, 5]]);
  await wire([[2, 7], [6, 7], [6, 6], [10, 6]]);
  await wire([[2, 9], [7, 9], [7, 7], [10, 7]]);
  await wire([[14, 5], [24, 5]]);
  expect("wired: nothing unfinished", await trimmed("#problems li:not(.none)"), []);

  // More inputs, and back: the wires stay, and a pin with a wire on it
  // is not taken away.
  await press(12, 6.5);
  await set("param:INPUTS", "5");
  expect("five: two pins more, and the three wires where they were", [await field("pin:E"), await field("pin:C"), (await status()).wires], ["", "c", 4]);
  await set("param:INPUTS", "9");
  expect("nine is too many", await hint(), "a `nand` has from 2 to 8 inputs, not `9`");
  await set("param:INPUTS", "2");
  expect("two would take away C, which is connected", [await hint(), await field("param:INPUTS")], ["`nand_0.C` is connected, and a `nand` of 2 inputs has no `C`: clear `C` in its properties first", "5"]);
  await set("param:INPUTS", "3");
  expect("three again", [await field("param:INPUTS"), await field("pin:D")], ["3", null]);
  await page.click("#fit");
  await settled();
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // ---- Simulated ----

  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  expect("it is a circuit", await texts("#sim-error"), []);
  const turn = async (name) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    const before = await page.textContent(button);
    await page.click(button);
    await page.waitForFunction(([button, before]) => document.querySelector(button).textContent !== before, [button, before], { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const y = () => page.textContent('#sim [data-output="y"] output');
  const seen = [await y()];
  for (const name of ["a", "b", "c", "b"]) {
    await turn(name);
    seen.push(await y());
  }
  // 000, 100, 110, 111, 101: low only with all three high.
  expect("a NAND of three: low only when all three are high", seen, ["1", "1", "1", "0", "1"]);
  await page.click("#sim-toggle");
  await settled();

  // ---- A pin taken off, and the gate made smaller ----

  await tool("select");
  await press(12, 6.5);
  await set("pin:C", "");
  expect("C cleared in the properties", [await field("pin:C"), await hint()], ["", "1 selected: drag or the arrow keys to move, R turns, Delete removes"]);
  await set("param:INPUTS", "2");
  expect("and now it can be a NAND of two", [await field("param:INPUTS"), await field("pin:C")], ["", null]);
  await set("pin:B", "nothing");
  expect("a pin cannot be put on what is not there", await hint(), "there is no port or net called `nothing`");

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`gates: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("gates test passed: the palette in groups and its search, a NAND of three placed by name, given more inputs and fewer, and simulated");
