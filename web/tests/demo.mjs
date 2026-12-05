// The demo the page opens with, in a headless browser: a 4-bit ALU whose
// operation a 4-bit counter chooses. Simulated as it opens, with no reset
// pressed, a and b go through each operation in turn, each cycle the
// next, and the waveform names it.
//
//   node tests/demo.mjs [screenshot.png]      after `npm run build`

import { readFileSync } from "node:fs";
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
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const texts = (selector) => page.locator(selector).allTextContents();
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const type = async (name, value) => {
    const input = page.locator(`#sim [data-input="${name}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };

  expect("the page opens with the demo", await texts("#modules li .name"), ["alu_demo", "counter", "lfsr"]);
  expect("with nothing wrong", await texts("#problems li"), ["nothing unfinished or wrong"]);
  expect("and nothing to save", await page.getAttribute("#project-name", "data-dirty"), "false");

  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  expect("it powers up as 0, as its project says", await page.inputValue("#sim-powerup"), "zero");
  expect("the clock is one from the start", await page.isEnabled("#sim-edge"), true);
  await page.waitForFunction(() => document.querySelector('#sim [data-input="en"] [data-act="value"]')?.textContent === "1", null, { timeout: 5000 }).catch(() => {});
  expect("en, a switch, is 1 from the start", await page.textContent('#sim [data-input="en"] [data-act="value"]'), "1");
  // What each port is for, under it; mode chosen by its names.
  expect("en's note", (await page.textContent('#sim [data-input="en"] .port-note')).trim(), "1 runs the counters; 0 stops them where they are");
  expect("mode's choices, by name", await page.locator('#sim [data-input="mode"] select option').allTextContents(), ["0 typed", "1 counted", "2 random", "3 random"]);
  expect("mode is typed at first", await page.inputValue('#sim [data-input="mode"] select'), "0");
  await type("a", "5");
  await type("b", "3");

  // 5 and 3 through each code of the counter: RISC-V's operations, and
  // on the codes it leaves free ROL, MIN, MAX, XNOR, ORN and ANDN.
  const wanted = ["8", "8", "0", "0", "6", "0", "7", "1", "2", "a", "3", "5", "9", "0", "d", "4"];
  const seen = [];
  for (let cycle = 0; cycle < 16; cycle += 1) {
    await timeIs(cycle * 10);
    seen.push([await output("op"), await output("y")]);
    await page.click("#sim-cycle");
  }
  await timeIs(160);
  expect(
    "each cycle the next operation",
    seen,
    wanted.map((y, op) => [op.toString(16), y]),
  );
  expect("and round again", await output("op"), "0");

  // Resting on a wire of the sheet: what it carries, beside the pointer.
  const sheetBox = await page.locator("#schematic").boundingBox();
  // Half a unit along the first wire of a net, from its start, as the
  // project's file draws it.
  const demo = readFileSync(new URL("../../tests/projects/alu_demo/modules/alu_demo.ron", import.meta.url), "utf8");
  const onWire = (net) => {
    const [, x0, y0, x1, y1] = demo.match(new RegExp(`net: "${net}", path: \\[\\((-?\\d+), (-?\\d+)\\), \\((-?\\d+), (-?\\d+)\\)`)).map(Number);
    return [x0 + 0.5 * Math.sign(x1 - x0), y0 + 0.5 * Math.sign(y1 - y0)];
  };
  const hoverAt = async (px, py) => {
    await page.mouse.move(px, py);
    await settled();
    const label = page.locator("#sheet-hover");
    if ((await label.count()) === 0) return null;
    return [await label.getAttribute("data-name"), await label.getAttribute("data-width"), await label.getAttribute("data-value"), (await label.textContent()).trim()];
  };
  const offWires = () => hoverAt(sheetBox.x + 6, sheetBox.y + 6);
  const onSheet = async ([x, y]) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    await page.mouse.move(sheetBox.x + (x - Number(originX)) * Number(zoom), sheetBox.y + (y - Number(originY)) * Number(zoom));
    await settled();
    const label = page.locator("#sheet-hover");
    if ((await label.count()) === 0) return null;
    return [await label.getAttribute("data-name"), await label.getAttribute("data-width"), await label.getAttribute("data-value"), (await label.textContent()).trim()];
  };
  expect("op's bus: its range and its value in hex", await onSheet(onWire("p_op")), ["op", "4", "0", "[3:0] 0"]);
  expect("a wire of one bit: its value", await onSheet(onWire("n_opsdone")), ["ops_done", "1", "0", "0"]);
  expect("off the wires: nothing", await offWires(), null);
  await page.click("#sim-cycle");
  await onSheet(onWire("p_op"));
  await page.waitForFunction(() => document.querySelector("#sheet-hover")?.dataset.value === "1", null, { timeout: 5000 }).catch(() => {});
  expect("kept up as the simulation goes", await page.getAttribute("#sheet-hover", "data-value"), "1");

  // mode chooses what the ALU is given: a and b as typed; counted, b one
  // on after the 16 operations so far and a not yet; random, the LFSR one
  // step on from 0.
  const given = async () => [(await onSheet(onWire("n_alua")))?.[2], (await onSheet(onWire("n_alub")))?.[2]];
  expect("mode 0: as typed", await given(), ["5", "3"]);
  const mode = async (value) => {
    await page.selectOption('#sim [data-input="mode"] select', value);
    await page.waitForFunction((value) => document.querySelector('#sim [data-input="mode"] select')?.value === value, value, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  await mode("1");
  expect("mode 1: counted", await given(), ["0", "1"]);
  expect("the mode wire, named", (await onSheet(onWire("p_mode")))?.[3], "[1:0] 1 counted");
  await mode("2");
  expect("mode 2: random", await given(), ["0", "1"]);
  await mode("0");
  expect("mode 0 again: as typed", await given(), ["5", "3"]);
  await offWires();

  // The waveform names the operation at the cursor.
  await page.click("#wave-fit");
  await settled();
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const waveBox = await page.locator("#waveform").boundingBox();
  const at = async (time) => {
    const { from, scale } = await wave();
    await page.mouse.click(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 22 * 4 + 11);
    await settled();
    return (await wave()).rows[4].value;
  };
  expect("the waveform's rows: the clock and the reset first", (await wave()).rows.map((row) => row.name).slice(0, 8), ["clk", "rst", "en", "mode", "op", "alu_a", "alu_b", "y"]);
  // The counter steps on each rising edge, at 5, 15 and so on.
  expect("ADD at first", await at(2), "ADD");
  expect("SLL from the first edge", await at(10), "SLL");
  expect("SUB from the eighth", await at(80), "SUB");
  // The pointer resting on a row: its value there, in hex. Rows are 22
  // pixels, under an axis of 22.
  const hover = async (row, time) => {
    // A row below what the waveform shows: its rows scrolled to it, by
    // the wheel over the names.
    let { from, scale, scroll } = await wave();
    const below = 22 + 22 * row + 22 - scroll - waveBox.height;
    if (below > 0) {
      await page.mouse.move(waveBox.x + 40, waveBox.y + 40);
      await page.mouse.wheel(0, below + 4);
      await settled();
      ({ from, scale, scroll } = await wave());
    }
    await page.mouse.move(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 22 * row - scroll + 11);
    await settled();
    const label = page.locator("#wave-hover");
    if ((await label.count()) === 0) return null;
    return [await label.getAttribute("data-name"), await label.getAttribute("data-value"), await label.textContent()];
  };
  const number = (shown) => shown && [shown[0], parseInt(shown[1], 16)];
  expect("alu_a over the plot: 5", number(await hover(5, 40)), ["alu_a", 5]);
  expect("rst over the plot: 0", number(await hover(1, 40)), ["rst", 0]);
  expect("en over the plot: 1", number(await hover(2, 40)), ["en", 1]);
  const y = await hover(7, 82);
  expect("y while SUB: 5 - 3", number(y), ["y", 2]);
  expect("written as the value and the time, in hex", y?.[2], "2 @ 52");
  expect("op at first: ADD is 0", number(await hover(4, 2)), ["op", 0]);
  await page.mouse.move(waveBox.x + 60, waveBox.y + 22 + 11);
  await settled();
  expect("none over the names", await page.locator("#wave-hover").count(), 0);

  // The slider over the axis: all of the run, its thumb what is shown.
  await page.click("#wave-fit");
  await settled();
  const track = await page.locator("#wave-slider").boundingBox();
  const thumb = () => page.locator("#wave-thumb").boundingBox();
  const drag = async (from, to) => {
    await page.mouse.move(from[0], from[1]);
    await page.mouse.down();
    await page.mouse.move(to[0], to[1], { steps: 6 });
    await page.mouse.up();
    await settled();
    await settled();
  };
  let box = await thumb();
  expect("fitted: the thumb is the whole bar", Math.abs(box.x - track.x) < 3 && Math.abs(box.width - track.width) < 4, true);
  const fitted = await wave();
  // Its right end dragged to the middle: half the run shown, from the
  // start, about twice as near.
  const end = await page.locator("#wave-thumb .end.to").boundingBox();
  await drag([end.x + end.width / 2, end.y + end.height / 2], [track.x + track.width / 2, end.y + end.height / 2]);
  const near = await wave();
  expect("an end dragged in: about twice as near", Math.round(near.scale / fitted.scale), 2);
  expect("from the same time", Math.abs(near.from - fitted.from) < 1, true);
  // The thumb dragged on by a quarter of the bar: a quarter of the run
  // later, as near as it was.
  box = await thumb();
  await drag([box.x + box.width / 2, box.y + box.height / 2], [box.x + box.width / 2 + track.width / 4, box.y + box.height / 2]);
  const later = await wave();
  expect("the thumb dragged: a quarter of the run on", Math.round((later.from - near.from) / (later.end / 4)), 1);
  expect("as near as before", Math.abs(later.scale - near.scale) / near.scale < 0.01, true);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`demo: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("demo test passed: the page opens with the ALU demo, and 5 and 3 go through each operation in turn, named in the waveform");
