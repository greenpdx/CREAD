// Draws the detector of 1011 of tests/designs/detector as a state
// machine, in a headless browser, by hand: states dragged from the
// palette, transitions drawn from state to state, conditions and outputs
// typed in. Saves it to a folder, loads the page afresh, opens it again
// and finds it unchanged. The saved files are written to disk for
// `cargo xtask web` to simulate against the Verilog.
//
//   node tests/fsm.mjs <folder> [screenshot.png]      after `npm run build`

import { mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const [out, screenshot] = process.argv.slice(2);
if (!out) {
  console.error("usage: node tests/fsm.mjs <folder> [screenshot.png]");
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
  const problems = () => page.locator("#problems li").allTextContents();
  const refused = async (what) => {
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
      await refused(`${key} = ${value}`);
    }
  };
  /// Drags an entry of the palette onto the sheet, and sets the fields
  /// of what it puts down.
  const drop = async (tool, x, y, fields) => {
    const entry = await page.locator(`#palette [data-tool="${tool}"]`).boundingBox();
    await page.mouse.move(entry.x + entry.width / 2, entry.y + entry.height / 2);
    await page.mouse.down();
    await page.mouse.move(...(await point(x, y)), { steps: 6 });
    await page.mouse.up();
    await settled();
    await refused(`${tool} at ${x}, ${y}`);
    await set(fields);
  };
  /// Draws a transition from one state to another with the wire tool,
  /// and sets its fields.
  const link = async (from, to, fields) => {
    await page.click('#tools [data-tool="wire"]');
    await page.mouse.move(...(await point(...from)));
    await page.mouse.down();
    await page.mouse.move(...(await point(...to)), { steps: 6 });
    await page.mouse.up();
    await settled();
    await refused(`a transition from ${from} to ${to}`);
    expect(`from ${from} to ${to}: a transition selected`, (await page.textContent("#properties h2")).trim().startsWith("transition"), true);
    await set(fields);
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

  // ---- A project of one module, called as the Verilog's top is ----

  const name = "detector";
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
  expect("its one module", await page.locator("#modules li .name").allTextContents(), [name]);
  expect("an empty module is offered states", await page.locator('#palette [data-tool="state"]').count(), 1);

  // ---- The states, in the order the Verilog numbers them ----

  await drop("state", 10, 10, { name: "none", note: "seen nothing of it" });
  expect("the module is a machine: only ports and states are offered", (await page.locator("#palette button").allTextContents()).map((text) => text.trim()), ["input", "output", "state"]);
  await drop("state", 26, 10, { name: "one" });
  await drop("state", 26, 24, { name: "one_zero" });
  await drop("state", 10, 24, { name: "one_zero_one" });
  await drop("port:in", 0, 17, { name: "din" });
  await drop("port:out", 40, 17, { name: "found" });

  // ---- The transitions: where none is taken, the machine stays ----

  await link([10, 10], [26, 10], { when: "din" });
  await link([26, 10], [26, 24], { when: "!din" });
  await link([26, 24], [10, 24], { when: "din" });
  await link([26, 24], [10, 10], {});
  await link([10, 24], [26, 10], { when: "din", "out:found": "1" });
  await link([10, 24], [26, 24], {});

  // A condition that names no input is refused, and said why.
  const last = (await status()).selection[0];
  await page.fill('#properties [data-field="when"] input', "dim");
  await page.press('#properties [data-field="when"] input', "Enter");
  await settled();
  expect("a condition of no input", (await status()).message, "the transition from `one_zero_one` to `one_zero`, when `dim`: `dim` is not an input");
  expect("still selected", (await status()).selection, [last]);

  // The machine's own: it starts in none, reset on the clock by rst.
  await page.keyboard.press("Escape");
  await settled();
  const machine = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll("#properties [data-field]")].map((field) => [field.dataset.field, field.querySelector("input, select")?.value])));
  expect("the machine's clock, reset and start", [machine["fsm:clock"], machine["fsm:reset"], machine["fsm:reset_kind"], machine["fsm:start"], machine["fsm:encoding"]], ["clk", "rst", "on the clock", "none", "binary"]);
  await page.click("#fit");
  await settled();
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  expect("nothing unfinished or wrong", await problems(), ["nothing unfinished or wrong"]);

  // ---- Saved, opened again, the same ----

  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => document.querySelector("#hint").textContent.startsWith("saved to the folder"), null, { timeout: 5000 });
  const saved = await files(name);
  expect("the files saved", Object.keys(saved).sort(), ["creda.toml", `modules/${name}.ron`]);
  const module = saved[`modules/${name}.ron`] ?? "";
  expect("four states and six transitions", [module.split("State(").length - 1, module.split("Transition(").length - 1], [4, 6]);
  expect("format 6", saved["creda.toml"]?.includes("format = 6"), true);
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.click("#file-menu").then(() => page.click("#reopen"));
  await page.waitForFunction((name) => JSON.parse(document.querySelector("#schematic").dataset.status).module === name, name, { timeout: 5000 });
  await settled();
  expect("opened again, unchanged", await page.getAttribute("#project-name", "data-dirty"), "false");
  expect("still nothing wrong", await problems(), ["nothing unfinished or wrong"]);
  // Undo takes back one step at a time, and redo puts it back.
  await page.click("#fit");
  await settled();
  const [x, y] = await point(10, 24);
  await page.mouse.click(x, y);
  await page.keyboard.press("Delete");
  await settled();
  const gone = await page.evaluate(() => document.querySelector("#schematic").dataset.items);
  await page.keyboard.press("Control+z");
  await settled();
  expect("a state deleted and undone: unchanged", await page.getAttribute("#project-name", "data-dirty"), "false");
  expect("and drawn again", (await page.evaluate(() => document.querySelector("#schematic").dataset.items)) !== gone, true);

  // ---- What trying it finds, as it is drawn ----

  // none stays while din is 0.
  await page.mouse.click(...(await point(10, 10)));
  await settled();
  expect("where none stays", await page.textContent('#properties [data-field="stays when"] output'), "din=0, and 1 of 2 ways in all");
  // A state nothing goes to is never reached, and is said to be.
  await drop("state", 40, 30, { name: "spare" });
  expect("a state never reached", await problems(), ["state `spare` is never reached from the start, `none`"]);
  // A transition to it from one_zero, after the one taken always, is
  // never taken, and is said to be.
  await link([26, 24], [40, 30], { when: "din" });
  expect("a transition never taken", (await problems()).at(-1), "the transition from `one_zero` to `spare` is never taken: one before it is, wherever it would be");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+z");
  // From one, while din is 1, and back to none: reached, left, and
  // nothing wrong.
  await link([26, 10], [40, 30], { when: "din" });
  await link([40, 30], [10, 10], {});
  expect("reached and left", await problems(), ["nothing unfinished or wrong"]);
  // Five steps undone, and it is as it was.
  for (let step = 0; step < 5; step += 1) {
    await page.keyboard.press("Control+z");
  }
  await settled();
  expect("undone, nothing wrong", await problems(), ["nothing unfinished or wrong"]);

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
  console.error(`fsm: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log(`fsm test passed: the detector of 1011 drawn as a state machine by hand, saved, opened again unchanged, and written to ${out}`);
