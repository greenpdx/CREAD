// An input set in the waveform, from a time, in a headless browser, on
// the counter of tests/projects: `en` and `q` probed, the counter run ten
// cycles counting; a double click on the row of `en` at 45 opens a field
// there, holding what `en` was then; 0 and Enter, and the run is played
// again with `en` 0 from 45: the count stops there, the panel and the
// waveform say so, and the bench saved has the step. A value that does
// not fit is refused, saying why; Undo puts the run back as it was; an
// output's row is not set.
//
//   node tests/wave_set.mjs      after `npm run build`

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
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=counter`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 860 }, acceptDownloads: true });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const box = await page.locator("#schematic").boundingBox();
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const point = async (x, y) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (x - Number(originX)) * Number(zoom), box.y + (y - Number(originY)) * Number(zoom)];
  };
  const press = async (x, y) => {
    await page.mouse.click(...(await point(x, y)));
    await settled();
  };
  const simTime = async () => Number(await page.getAttribute("#sim", "data-time"));
  const timeIs = (time) => page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const field = () => page.locator("#wave-field").count();

  // ---- The counter, run ten cycles counting ----

  await page.click('#tools [data-tool="select"]');
  await page.click("#sim-toggle");
  await timeIs(0);
  await page.click("#fit");
  await settled();
  // `en` and `q` probed: the wire of en, the port q.
  for (const [x, y] of [[10.5, 12], [40.8, 8]]) {
    await press(x, y);
    await page.keyboard.press("p");
    await settled();
  }
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 2, null, { timeout: 5000 }).catch(() => {});
  expect("two rows", (await wave()).rows.map((row) => row.name), ["en", "q"]);
  await page.click('#sim [data-input="en"] [data-act="value"]');
  await timeIs(1);
  // Held in reset a cycle, then let go: the count starts from 0.
  await page.click('#sim [data-input="rst"] [data-act="value"]');
  await timeIs(2);
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  await page.click("#sim-cycle");
  await timeIs(12);
  await page.click('#sim [data-input="rst"] [data-act="value"]');
  await page.waitForFunction(() => document.querySelector('#sim [data-input="rst"] [data-act="value"]').textContent === "0", null, { timeout: 5000 }).catch(() => {});
  await page.fill("#sim-many", "10");
  await page.click("#sim-n");
  await timeIs(112);
  await settled();
  // Rising edges at 17, 27, ..., 107: ten counted.
  expect("ten cycles counting", [await simTime(), await output("q")], [112, "0a"]);
  // As a cycle is: unknown before the first edge; counting all along.
  await page.click("#wave-fit");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  const at = async (time, row) => {
    const { from, scale } = await wave();
    return [waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 22 * (row + 0.5)];
  };
  const valueAt = async (time, row) => {
    await page.mouse.click(...(await at(time, row)));
    await page.waitForFunction((time) => JSON.parse(document.querySelector("#waveform").dataset.status).cursor === time, time, { timeout: 5000 }).catch(() => {});
    return (await wave()).rows[row].value;
  };

  // ---- `en` set to 0 from 45 ----

  expect("nothing to undo yet", await page.locator("#wave-undo").count(), 0);
  await page.mouse.dblclick(...(await at(45, 0)));
  await page.waitForSelector("#wave-field", { timeout: 5000 }).catch(() => {});
  expect("a field on the row of en at 45, holding what en was then", [await page.textContent("#wave-field label"), await page.inputValue("#wave-field-value"), await page.getAttribute("#wave-field", "data-time")], ["en from 2D", "1", "45"]); // the label in hex, the data in decimal
  expect("focused, all of it selected", await page.evaluate(() => {
    const input = document.querySelector("#wave-field-value");
    return [document.activeElement === input, input.selectionStart, input.selectionEnd];
  }), [true, 0, 1]);
  await page.fill("#wave-field-value", "0");
  await page.press("#wave-field-value", "Enter");
  await page.waitForFunction(() => document.querySelector("#wave-field") === null, null, { timeout: 5000 }).catch(() => {});
  await settled();
  expect("played again to where it was: the count stopped at 45, three counted", [await simTime(), await output("q"), await page.textContent('#sim [data-input="en"] [data-act="value"]')], [112, "03", "0"]);
  expect("the waveform: still at 3 at 90, and at 50", [await valueAt(90, 1), await valueAt(50, 1), await valueAt(50, 0), await valueAt(40, 0)], ["03", "03", "0", "1"]);
  expect("and counting before", await valueAt(30, 1), "02");
  // The bench saved has the step.
  const [saved] = await Promise.all([page.waitForEvent("download"), page.click("#sim-bench")]);
  const bench = await (await import("node:fs/promises")).readFile(await saved.path(), "utf8");
  expect("the bench has en 0 from 45", bench.includes('Step(at: 45, input: "en", value: "0")'), true);

  // ---- Refused, then let go ----

  await page.mouse.dblclick(...(await at(70, 0)));
  await page.waitForSelector("#wave-field", { timeout: 5000 }).catch(() => {});
  expect("en at 70: 0 now", await page.inputValue("#wave-field-value"), "0");
  await page.fill("#wave-field-value", "2");
  await page.press("#wave-field-value", "Enter");
  await page.waitForSelector("#wave-field-error", { timeout: 5000 }).catch(() => {});
  expect("a value that does not fit, said why", await page.textContent("#wave-field-error"), "`2` does not fit in 1 bits");
  expect("and nothing changed", [await simTime(), await output("q")], [112, "03"]);
  // A press elsewhere while it says why: it waits to be put right.
  await page.mouse.click(waveBox.x + 60, waveBox.y + 8);
  await settled();
  expect("refused, it stays through a press elsewhere", [await field(), await page.textContent("#wave-field-error")], [1, "`2` does not fit in 1 bits"]);
  await page.focus("#wave-field-value");
  await page.press("#wave-field-value", "Escape");
  await settled();
  expect("Escape lets it go", await field(), 0);

  // ---- Undone ----

  await page.click("#wave-undo");
  await timeIs(112);
  await page.waitForFunction(() => document.querySelector('#sim [data-output="q"] output')?.textContent === "0a", null, { timeout: 5000 }).catch(() => {});
  expect("undone: counting all along again", [await simTime(), await output("q"), await valueAt(90, 1)], [112, "0a", "08"]);
  expect("nothing left to undo", await page.locator("#wave-undo").count(), 0);
  // Ctrl+Z on the wave takes one back too.
  await page.mouse.dblclick(...(await at(45, 0)));
  await page.waitForSelector("#wave-field", { timeout: 5000 }).catch(() => {});
  await page.fill("#wave-field-value", "0");
  await page.press("#wave-field-value", "Enter");
  await page.waitForFunction(() => document.querySelector('#sim [data-output="q"] output')?.textContent === "03", null, { timeout: 5000 }).catch(() => {});
  await page.mouse.click(...(await at(60, 1)));
  await page.keyboard.press("Control+z");
  await page.waitForFunction(() => document.querySelector('#sim [data-output="q"] output')?.textContent === "0a", null, { timeout: 5000 }).catch(() => {});
  expect("Ctrl+Z on the wave: undone", await output("q"), "0a");

  // ---- Not an input ----

  await page.mouse.dblclick(...(await at(45, 1)));
  await settled();
  expect("an output's row: no field, and why", [await field(), await page.textContent("#hint")], [0, "`q` is not an input of the top module: only those are set from a time"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`wave_set: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("wave_set: an input set in the waveform from a time, the run played again, the bench with it, refused with why, undone");
