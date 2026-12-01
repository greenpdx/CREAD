// A join of four, in a headless browser, on the sample counter: the
// count is tapped two bits at a time, and the four taps joined into one
// bus by one joiner, the highest on the sheet its upper bits. Simulated,
// the bus is the count with its pairs of bits in the order drawn.
//
//   node tests/join.mjs [screenshot.png]      after `npm run build`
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

  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const box = await page.locator("#schematic").boundingBox();
  const point = async (sheetX, sheetY) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (sheetX - Number(originX)) * Number(zoom), box.y + (sheetY - Number(originY)) * Number(zoom)];
  };
  const press = async (sheetX, sheetY) => {
    await page.mouse.click(...(await point(sheetX, sheetY)));
    await settled();
  };
  const texts = (selector) => page.locator(selector).allTextContents();
  const field = (key) =>
    page.evaluate((key) => {
      const control = document.querySelector(`#properties [data-field="${key}"]`)?.querySelector("input, select, output");
      return control ? (control.value ?? control.textContent) : null;
    }, key);
  const setField = async (key, value) => {
    const input = page.locator(`#properties [data-field="${key}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  const title = async () => (await texts("#properties h2"))[0];

  // ---- Four taps on the count ----

  const selectQ = () => press(34, 8);
  const pairs = ["1:0", "3:2", "5:4", "7:6"];
  for (const pair of pairs) {
    await selectQ();
    await setField("tap", pair);
  }
  expect("four taps", (await status()).instances, 8);
  await page.click("#fit");
  await settled();
  const problems = await texts("#problems li:not(.none)");
  const ends = problems
    .map((text) => /a wire of `(q_\d_\d)` ends on nothing at \((\d+), (\d+)\)/.exec(text))
    .filter(Boolean)
    .map((found) => ({ name: found[1], x: Number(found[2]), y: Number(found[3]) }))
    .sort((a, b) => a.y - b.y);
  expect("each with a short wire out, from the top down in the order tapped", ends.map((end) => end.name), ["q_1_0", "q_3_2", "q_5_4", "q_7_6"]);

  // ---- Joined by one joiner ----

  await press(ends[0].x - 1, ends[0].y);
  await page.keyboard.down("Shift");
  for (const end of ends.slice(1)) {
    await press(end.x - 1, end.y);
  }
  await page.keyboard.up("Shift");
  expect("all four selected can be joined", [await title(), await field("join")], ["4 selected", ""]);
  await setField("join", "turned");
  const pins = [];
  for (const pin of ["A", "B", "C", "D", "Y"]) {
    pins.push(await field(`pin:${pin}`));
  }
  expect("one joiner of four, the highest on the sheet its upper bits", [await title(), await field("param:INPUTS"), ...pins], ["instance join_0", "4", "q_1_0", "q_3_2", "q_5_4", "q_7_6", "turned"]);
  expect("one more instance", (await status()).instances, 9);
  await page.click("#fit");
  await settled();
  const after = await texts("#problems li:not(.none)");
  const out = /a wire of `turned` ends on nothing at \((\d+), (\d+)\)/.exec(after.join("\n"));
  expect("joined by wires, with one out of the joiner", [after, out !== null], [[after[0]], true]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // ---- Simulated ----

  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  await page.click("#fit");
  await settled();
  await press(Number(out[1]) - 1, Number(out[2]));
  await page.keyboard.press("p");
  await settled();
  await settled();
  expect("a row for the bus", (await wave()).rows.map((row) => row.name), ["turned"]);
  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const turn = async (name, to) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(button);
    await page.waitForFunction(([button, to]) => document.querySelector(button).textContent === to, [button, to], { timeout: 5000 }).catch(() => {});
  };
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  await turn("rst", "1");
  await page.click("#sim-cycle");
  await timeIs(10);
  await turn("rst", "0");
  await turn("en", "1");
  await page.fill("#sim-many", "37");
  await page.click("#sim-n");
  await timeIs(380);
  expect("the count is 0x25", await page.textContent('#sim [data-output="q"] output'), "25");
  await page.click("#wave-fit");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  const { from, scale } = await wave();
  await page.mouse.click(waveBox.x + 130 + (378 - from) * scale, waveBox.y + 22 + 11);
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0]?.value != null, null, { timeout: 5000 }).catch(() => {});
  // 0x25 is 00 10 01 01 from the top; in the order drawn, bits 1:0
  // first, it is 01 01 10 00.
  expect("the count's pairs of bits in the order drawn: 0x25 gives 0x58", (await wave()).rows.map((row) => row.value), ["58"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`join: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("join test passed: four taps of the count joined by one joiner, in the order drawn: 0x25 gives 0x58");
