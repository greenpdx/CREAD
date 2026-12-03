// Hierarchy, in a headless browser, on the design of three levels kept
// with the application (`?project=levels`): `levels` holds two `acc`,
// `big` of 8 bits and `little` of 4, and each holds a `step`.
//
// A module is renamed and a port moved, and each is undone. Then, with
// a simulation open, each of the two instances of `acc` is entered: the
// same wire carries different values in the two, and the same bus is of
// different widths. An edit inside one is there in the other. The way
// back is by the path above the sheet, by the tree, and by a key.
//
//   node tests/levels.mjs [screenshot.png]      after `npm run build`
//
// The browser is the system's headless Chromium, or CHROMIUM if set.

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

// The colors of crates/creda_web/src/canvas.rs.
const WIRE = [0x3f, 0xb9, 0x50];
const ONE = [0x56, 0xd3, 0x64];
const ZERO = [0x1f, 0x6f, 0x37];
const UNKNOWN = [0xf8, 0x51, 0x49];

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=levels`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });

  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const view = () =>
    page.evaluate(() => {
      const { zoom, originX, originY } = document.querySelector("#schematic").dataset;
      return { zoom: Number(zoom), x: Number(originX), y: Number(originY) };
    });
  const box = await page.locator("#schematic").boundingBox();
  const point = async (sheetX, sheetY) => {
    const { zoom, x, y } = await view();
    return [box.x + (sheetX - x) * zoom, box.y + (sheetY - y) * zoom];
  };
  const press = async (sheetX, sheetY) => {
    await page.mouse.click(...(await point(sheetX, sheetY)));
    await settled();
  };
  const twice = async (sheetX, sheetY) => {
    await page.mouse.dblclick(...(await point(sheetX, sheetY)));
    await settled();
  };
  const pixel = async (sheetX, sheetY) => {
    const { zoom, x, y } = await view();
    return page.evaluate(
      ([px, py]) => {
        const canvas = document.querySelector("#schematic");
        return Array.from(canvas.getContext("2d").getImageData(px, py, 1, 1).data.slice(0, 3));
      },
      [Math.floor((sheetX - x) * zoom * (await page.evaluate(() => window.devicePixelRatio))), Math.floor((sheetY - y) * zoom * (await page.evaluate(() => window.devicePixelRatio)))],
    );
  };
  const texts = (selector) => page.locator(selector).allTextContents();
  const where = async () => {
    const now = await status();
    return [now.module, now.path];
  };
  /// What a field of the properties shows: a value typed, chosen or fixed.
  const field = (key) =>
    page.evaluate((key) => {
      const label = document.querySelector(`#properties [data-field="${key}"]`);
      const control = label?.querySelector("input, select, output");
      return control ? (control.value ?? control.textContent) : null;
    }, key);
  const setField = async (key, value) => {
    const input = page.locator(`#properties [data-field="${key}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  const moduleNames = () => texts("#modules li .name");
  const trail = () => texts("#trail button");
  /// Somewhere on the sheet with nothing on it, to put the keys there.
  const nowhere = async () => {
    // Near the top: the foot of the sheet is the waveform's while
    // simulating. Escape lets go of whatever was selected.
    await page.mouse.click(box.x + box.width - 8, box.y + 8);
    await page.keyboard.press("Escape");
    await settled();
  };

  // ---- What is there ----

  expect("the top is on the sheet, as itself", await where(), ["levels", []]);
  expect("three modules", await moduleNames(), ["acc", "levels", "step"]);
  expect("the tree: the top, and each instance with what is inside it", await texts("#tree li .name"), ["levels", "big", "calc", "little", "calc"]);
  expect("at the top there is no path to show", await page.locator("#trail").count(), 0);
  expect("the module's name is the first of its properties", [await texts("#properties h2"), await field("module-name")], [["module levels"], "levels"]);

  // ---- A module renamed, and undone ----

  // `step` is used by `acc`, twice over in the design. Opened by its
  // name it is no one instance, and the ways in are offered.
  await page.click('#modules [data-module="step"] .name');
  await settled();
  expect("step, as no one instance", await where(), ["step", null]);
  expect("the ways in", await texts("#trail button"), ["big.calc", "little.calc"]);
  await setField("module-name", "addsub");
  expect("renamed, in the list and on the sheet", [await moduleNames(), (await status()).module], [["acc", "addsub", "levels"], "addsub"]);
  expect("and unsaved", await page.getAttribute("#project-name", "data-dirty"), "true");
  await setField("module-name", "acc");
  expect("a name that is taken is refused, and why is said", [await page.textContent("#hint"), (await status()).module], ["there is already a module `acc`", "addsub"]);
  await nowhere();
  await page.keyboard.press("Control+z");
  await settled();
  expect("one undo and every name is as it was", [await moduleNames(), (await status()).module, await page.getAttribute("#project-name", "data-dirty")], [["acc", "levels", "step"], "step", "false"]);

  // ---- A port moved, and undone ----

  await page.click('#modules [data-module="acc"] .name');
  await settled();
  await page.click("#fit");
  await settled();
  await press(2, 7);
  expect("the port sub of acc, fourth among its ports, on the side its direction gives", [await texts("#properties h2"), await field("place"), await field("side")], [["port sub"], "4", "auto"]);
  await setField("place", "1");
  expect("first now", await field("place"), "1");
  await page.click("#tree li:first-child .name");
  await settled();
  const loose = await texts("#problems li:not(.none)");
  expect("on the sheet that holds acc, wires no longer meet its pins, and it says so", loose.length > 0 && loose.some((text) => text.includes("big")), true);
  await nowhere();
  await page.keyboard.press("Control+z");
  await settled();
  expect("undone, which shows the module it was in", [(await status()).module, await page.textContent("#hint")], ["acc", "undone in `acc`"]);
  await page.click("#tree li:first-child .name");
  await settled();
  expect("and the sheet above is whole", [await where(), await texts("#problems li:not(.none)"), await page.getAttribute("#project-name", "data-dirty")], [["levels", []], [], "false"]);

  // ---- Simulating: the top ----

  const simTime = async () => Number(await page.getAttribute("#sim", "data-time"));
  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const turn = async (name, to) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(button);
    await page.waitForFunction(([button, to]) => document.querySelector(button).textContent === to, [button, to], { timeout: 5000 }).catch(() => {});
  };
  const cycles = async (count, to) => {
    await page.fill("#sim-many", String(count));
    await page.click("#sim-n");
    await timeIs(to);
  };
  const type = async (name, value) => {
    const input = page.locator(`#sim [data-input="${name}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  /// Clears both registers, then adds 0x10 three times: the wide one
  /// holds 0x30, and the narrow one, which is given the low four bits,
  /// holds nothing still.
  const drive = async () => {
    await turn("rst", "1");
    await cycles(2, 20);
    await turn("rst", "0");
    await type("d", "0x10");
    await cycles(3, 50);
  };
  await page.click("#sim-toggle");
  await timeIs(0);
  await page.click("#fit");
  await settled();
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  await drive();
  expect("at the top: 0x30 in eight bits, nothing in four", [await simTime(), await output("wide"), await output("narrow"), await output("both")], [50, "30", "0", "0"]);
  expect("the wire zero8 is low and zero4 high", [await pixel(27, 7), await pixel(27, 12)], [ZERO, ONE]);

  // ---- In: the same wire, two values; the same bus, two widths ----

  // `any` inside an `acc` is 1 when its register holds anything.
  // Read with nothing selected: what is selected is drawn in its own
  // color.
  const any = async () => {
    await nowhere();
    return pixel(35, 18);
  };
  const widthOfNext = async () => {
    await press(18, 4);
    return [await texts("#properties h2"), await field("width"), await field("width here")];
  };
  await twice(22, 5.5);
  await page.click("#fit");
  await settled();
  expect("into big by a double click", await where(), ["acc", ["u_big"]]);
  expect("the way here, above the sheet", [await trail(), await texts("#trail .note")], [["levels", "big"], ["acc · U goes up"]]);
  expect("in the tree, big is where we are", await texts("#tree li.on .name"), ["big"]);
  expect("inside big, `any` is 1", await any(), ONE);
  expect("and its `next` is eight bits wide", await widthOfNext(), [["net next"], "W", "8"]);
  expect("the panel says whose values these are", await texts("#sim-inside"), ["the wires show the values inside big; the inputs and outputs here are the top module's"]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // Out by the path, and into the other.
  await page.click("#trail button:first-child");
  await settled();
  expect("out by the path", await where(), ["levels", []]);
  await twice(22, 15.5);
  await page.click("#fit");
  await settled();
  expect("into little", [await where(), await trail()], [["acc", ["u_small"]], ["levels", "little"]]);
  expect("inside little, the same wire is 0", await any(), ZERO);
  expect("and the same bus is four bits wide", await widthOfNext(), [["net next"], "W", "4"]);
  // And further down, into the step of little.
  await twice(14, 5);
  expect("into the step inside little", [await where(), await trail()], [["step", ["u_small", "u_calc"]], ["levels", "little", "calc"]]);
  await page.click("#fit");
  await settled();
  await press(15, 4);
  expect("whose sum is four bits wide", [await texts("#properties h2"), await field("width here")], [["net sum"], "4"]);

  // ---- Keys ----

  await nowhere();
  await page.keyboard.press("u");
  await settled();
  expect("U goes up one", await where(), ["acc", ["u_small"]]);
  expect("and what was left is selected", (await status()).selection, ["u_calc"]);
  await page.keyboard.press("Enter");
  await settled();
  expect("Enter goes into what is selected", await where(), ["step", ["u_small", "u_calc"]]);
  await page.keyboard.press("u");
  await settled();

  // ---- An edit inside one is an edit to both ----

  await page.click("#fit");
  await settled();
  await press(35, 18);
  expect("the net any, inside little", [await texts("#properties h2"), await field("name")], [["net any"], "any"]);
  await setField("name", "some_set");
  // The circuit changed: the run starts again, and the sheet is still
  // inside little. Nothing has been clocked, so the register is unknown.
  await timeIs(0);
  await page.waitForFunction(() => document.querySelector("#sim-inside") !== null, null, { timeout: 5000 }).catch(() => {});
  await settled();
  await settled();
  expect("still inside little, from time zero", [await where(), await simTime()], [["acc", ["u_small"]], 0]);
  expect("unknown until it is reset", await any(), UNKNOWN);
  await page.click('#tree [data-path="u_big"] .name');
  await settled();
  await page.click("#fit");
  await settled();
  await press(35, 18);
  expect("through big, by the tree, the net has the new name", [await where(), await field("name")], [["acc", ["u_big"]], "some_set"]);
  await nowhere();
  await page.keyboard.press("Control+z");
  await settled();
  await timeIs(0);
  await press(35, 18);
  expect("undone here, undone there; and still inside big", [await where(), await field("name")], [["acc", ["u_big"]], "any"]);

  // ---- Opened by its name: no instance, no values ----

  await drive();
  await settled();
  expect("driven again, from inside: big holds 0x30", [await simTime(), await any()], [50, ONE]);
  await page.click('#modules [data-module="acc"] .name');
  await settled();
  await settled();
  expect("acc by its name is neither of the two", [await where(), await texts("#trail button")], [["acc", ["u_big"]], ["levels", "big"]]);
  // It was being looked at as big, and still is. From another module it
  // is neither.
  await page.click('#modules [data-module="step"] .name');
  await settled();
  await page.click('#modules [data-module="acc"] .name');
  await settled();
  await settled();
  expect("acc by its name, from elsewhere, is neither of the two", [await where(), await texts("#trail button")], [["acc", null], ["big", "little"]]);
  expect("so there are no values on its wires, and the panel says why", [await any(), await texts("#sim-nowhere")], [WIRE, ["acc is shown as no one instance of it, so there are no values on its wires: choose one above the sheet"]]);
  await page.click('#trail [data-way="u_small"]');
  await settled();
  await settled();
  expect("in through little, and its values are back", [await where(), await any()], [["acc", ["u_small"]], ZERO]);

  // ---- A run, watched from inside ----

  await page.click('#tree [data-path="u_big"] .name');
  await settled();
  await settled();
  expect("big again", [await where(), await any()], [["acc", ["u_big"]], ONE]);
  await page.selectOption("#sim-speed", "100");
  await page.click("#sim-run");
  await page.waitForSelector("#sim-pause", { timeout: 5000 });
  await page.waitForFunction(() => Number(document.querySelector("#sim").dataset.time) >= 300, null, { timeout: 10000 }).catch(() => {});
  // Moved to the other instance while it runs: the run goes on, and the
  // values are the other's.
  await page.click('#tree [data-path="u_small"] .name');
  await settled();
  await settled();
  expect("still running, inside little", [await page.locator("#sim-pause").count(), await where(), await any()], [1, ["acc", ["u_small"]], ZERO]);
  await page.click("#sim-pause");
  await page.waitForSelector("#sim-run", { timeout: 5000 });
  await settled();
  expect("paused, well on, and little still holds nothing", [(await simTime()) >= 300, await any(), await output("narrow")], [true, ZERO, "0"]);
  await page.click('#tree [data-path="u_big"] .name');
  await settled();
  await settled();
  // Its clock is the top's clock: low when a whole number of cycles
  // have been run. The panel shows big's values once it has caught up:
  // on a busy machine, a frame or two after the press.
  await page.waitForFunction(() => document.querySelector('#sim [data-output="wide"] output')?.textContent !== "30", null, { timeout: 5000 }).catch(() => {});
  expect("and big has been adding: its clock wire is the top's clock", [await pixel(12, 12), (await output("wide")) !== "30"], [ZERO, true]);

  // ---- A probe inside an instance ----

  // The run so far was not watched. A probe is put on the sum inside
  // the step inside big, by the key P, and its row has all of the run.
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const waveBox = await page.locator("#waveform").boundingBox();
  const rowNames = async () => (await wave()).rows.map((row) => row.name);
  expect("no rows yet", await rowNames(), []);
  await page.click('#tree [data-path="u_big/u_calc"] .name');
  await settled();
  await page.click("#fit");
  await settled();
  await press(15, 4);
  expect("the sum inside big's step has no probe", [await texts("#properties h2"), await field("probe")], [["net sum"], "none"]);
  await page.keyboard.press("p");
  await settled();
  await settled();
  expect("a row, named by the way to it", [await rowNames(), await field("probe")], [["big.calc.sum"], "hex"]);
  expect("which is a change to the project", await page.getAttribute("#project-name", "data-dirty"), "true");
  // At 30 the register had 0x10 and was being given 0x10 more.
  await page.click("#wave-fit");
  await settled();
  const cursorTo = async (time) => {
    const { from, scale } = await wave();
    await page.mouse.click(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 11);
    await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0]?.value != null, null, { timeout: 5000 }).catch(() => {});
    const now = await wave();
    return [Math.abs(now.cursor - time) <= 2, now.rows.map((row) => row.value)];
  };
  expect("the whole run is there, though the probe came after it", await cursorTo(30), [true, ["20"]]);
  await page.click("#sim-now").catch(() => {});
  await settled();

  // One at the top as well: the two are rows in the order they came.
  await page.click("#tree li:first-child .name");
  await settled();
  await page.click("#fit");
  await settled();
  await press(32, 4);
  await page.keyboard.press("p");
  await settled();
  await settled();
  expect("two rows", await rowNames(), ["big.calc.sum", "wide"]);

  // A press on the name of the first row goes to where its signal is,
  // two levels down, and selects its wire.
  const rowName = (row) => page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 22 * (row + 0.5));
  await rowName(0);
  await settled();
  await settled();
  expect("the row's signal, on its own sheet", [await where(), (await status()).selection], [["step", ["u_big", "u_calc"]], ["w_sum"]]);
  expect("and the row is the one marked", (await wave()).selected, (await wave()).rows[0].probe);
  await rowName(1);
  await settled();
  await settled();
  expect("the other row is of the top", [await where(), (await wave()).selected], [["levels", []], (await wave()).rows[1].probe]);
  // The same net through the other instance is another signal: it has
  // no probe and marks no row.
  await page.click('#tree [data-path="u_small/u_calc"] .name');
  await settled();
  await page.click("#fit");
  await settled();
  await press(15, 4);
  await settled();
  expect("the sum inside little's step has none", [await field("probe"), (await wave()).selected], ["none", null]);

  // ---- Saved and opened again ----

  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
  const bytes = await (await download.createReadStream()).toArray();
  const zip = Buffer.concat(bytes);
  // The top module's file has the probe with the way to it, and the
  // project says it is format 3. The files of a zip made here are
  // stored as they are or deflated; the names at least are plain.
  expect("the zip has the three modules", ["modules/acc.ron", "modules/levels.ron", "modules/step.ron"].every((name) => zip.includes(name)), true);
  await page.setInputFiles("#zip-input", { name: "levels.zip", mimeType: "application/zip", buffer: zip });
  await page.waitForFunction(() => document.querySelector("#project-name")?.dataset.dirty === "false", null, { timeout: 5000 }).catch(() => {});
  await settled();
  expect("opened again: the top, nothing unsaved", [await where(), await page.getAttribute("#project-name", "data-dirty")], [["levels", []], "false"]);
  if ((await page.locator("#waveform").count()) === 0) {
    await page.click("#sim-toggle");
  }
  await page.waitForSelector("#waveform", { timeout: 5000 });
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status ?? "null")?.rows.length === 2, null, { timeout: 5000 }).catch(() => {});
  expect("the same rows, in the same order", await rowNames(), ["big.calc.sum", "wide"]);
  await page.click('#tree [data-path="u_big/u_calc"] .name');
  await settled();
  await page.click("#fit");
  await settled();
  await press(15, 4);
  expect("and the probe is on the sum inside big's step", await field("probe"), "hex");

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`levels: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("levels test passed: a module renamed and a port moved, each undone; two instances of one module entered, with their own values and widths; an edit inside one seen in the other; out by the path, the tree and a key; a probe inside an instance, with the whole run, kept through a save");
