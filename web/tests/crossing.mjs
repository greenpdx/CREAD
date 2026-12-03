// A crossing drawn from a blank project, in a headless browser: a state
// machine of the library, traffic_light, and the clock_divider that times
// it, placed from the palette, named, given their parameters, and wired
// to ports by hand. Saved, opened again unchanged, and written to disk
// for `cargo xtask web` to simulate against tests/designs/crossing.
//
//   node tests/crossing.mjs <folder> [screenshot.png]      after `npm run build`

import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const [out, screenshot] = process.argv.slice(2);
if (!out) {
  console.error("usage: node tests/crossing.mjs <folder> [screenshot.png]");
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
  await page.addInitScript(() => {
    window.showDirectoryPicker = async () => (await navigator.storage.getDirectory()).getDirectoryHandle(localStorage.getItem("folder") ?? "none", { create: true });
  });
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
  const press = async (x, y) => {
    await page.mouse.click(...(await point(x, y)));
    await settled();
  };
  const problems = () => page.locator("#problems li").allTextContents();
  const refused = async (what) => {
    const now = await status();
    // Placing from the library says what was copied in: not a refusal.
    if (now.message && !now.message.endsWith("copied into the project from the library")) {
      failures.push(`${what}: refused: ${now.message}`);
    }
  };
  const set = async (fields) => {
    for (const [key, value] of Object.entries(fields)) {
      const input = page.locator(`#properties [data-field="${key}"] :is(input, select)`);
      if ((await input.evaluate((element) => element.tagName)) === "SELECT") {
        await input.selectOption(String(value));
      } else {
        await input.fill(String(value));
        await input.press("Enter");
      }
      await settled();
      await refused(`${key} = ${value}`);
    }
  };
  /// Drags an entry of the palette onto the sheet, and sets the fields
  /// of what it puts down.
  const drop = async (tool, x, y, fields) => {
    const entry = page.locator(`#palette [data-tool="${tool}"]`);
    await entry.scrollIntoViewIfNeeded();
    const from = await entry.boundingBox();
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(...(await point(x, y)), { steps: 6 });
    await page.mouse.up();
    await settled();
    await refused(`${tool} at ${x}, ${y}`);
    await set(fields);
  };
  const wire = async (points) => {
    await page.click('#tools [data-tool="wire"]');
    for (const [x, y] of points) {
      await press(x, y);
    }
    const now = await status();
    if (now.message || now.wiring) {
      failures.push(`the wire from ${points[0]} to ${points.at(-1)}: ${now.message ?? "not ended"}`);
      await page.keyboard.press("Escape");
    }
    await page.click('#tools [data-tool="select"]');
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

  // ---- A blank project, its one module called as the Verilog's top ----

  const name = "crossing";
  await page.evaluate((name) => localStorage.setItem("folder", name), name);
  await page.click("#file-menu").then(() => page.click("#new"));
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

  // ---- From the library: the machine, and its timer ----

  expect("the library offers the state machines", await page.locator('#palette [data-group="Library"] [data-tool="traffic_light"]').count(), 1);
  await drop("traffic_light", 22, 5, { name: "traffic" });
  await drop("clock_divider", 12, 13, { name: "divider", "param:WIDTH": 4, "param:LIMIT": 3 });
  const modules = await page.locator("#modules li .name").allTextContents();
  expect("copied in with what they hold", modules.sort(), ["clock_divider", "counter_mod", "crossing", "traffic_light"]);

  // ---- The ports, and the wires ----

  await drop("port:in", 2, 5, { name: "clk" });
  await drop("port:in", 2, 6, { name: "rst" });
  await drop("port:in", 2, 8, { name: "walk" });
  const lights = ["red", "yellow", "green", "walk_on"];
  for (const [place, light] of lights.entries()) {
    await drop("port:out", 32, 5 + place, { name: light });
  }
  await wire([[2, 5], [20, 5]]);
  await wire([[6, 5], [6, 13], [10, 13]]);
  await wire([[2, 6], [20, 6]]);
  await wire([[8, 6], [8, 14], [10, 14]]);
  await wire([[2, 8], [20, 8]]);
  await wire([[14, 13], [17, 13], [17, 7], [20, 7]]);
  // The traffic light's outputs: its symbol is 5 wide, for the names of
  // its pins.
  for (const [place] of lights.entries()) {
    await wire([[25, 5 + place], [32, 5 + place]]);
  }
  await page.click("#fit");
  await settled();
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  expect("nothing unfinished or wrong", await problems(), ["nothing unfinished or wrong"]);
  const drawn = await status();
  expect("what was drawn", [drawn.instances, drawn.wires], [2, 10]);

  // ---- Saved, opened again, the same ----

  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => document.querySelector("#hint").textContent.startsWith("saved to the folder"), null, { timeout: 5000 });
  const saved = await files(name);
  expect("the files saved", Object.keys(saved).sort(), ["creda.toml", "modules/clock_divider.ron", "modules/counter_mod.ron", "modules/crossing.ron", "modules/traffic_light.ron"]);
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.click("#file-menu").then(() => page.click("#reopen"));
  await page.waitForFunction((name) => JSON.parse(document.querySelector("#schematic").dataset.status).module === name, name, { timeout: 5000 });
  await settled();
  expect("opened again, unchanged", await page.getAttribute("#project-name", "data-dirty"), "false");
  expect("still nothing wrong", await problems(), ["nothing unfinished or wrong"]);

  await rm(join(out, name), { recursive: true, force: true });
  for (const [path, text] of Object.entries(saved)) {
    await mkdir(dirname(join(out, name, path)), { recursive: true });
    await writeFile(join(out, name, path), text);
  }
  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`crossing: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log(`crossing test passed: a traffic light and its timer from the library, drawn from a blank project, saved, opened again unchanged, and written to ${out}`);
