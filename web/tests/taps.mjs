// Taps and joins, in a headless browser, on the sample counter: the
// two halves of the count are tapped, and joined the other way up into
// a new bus. Simulated, the taps carry those bits of the count and the
// bus the count with its halves changed over.
//
//   node tests/taps.mjs [screenshot.png]      after `npm run build`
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

  // ---- Two taps on the count ----

  // The wire of `q` from the register to its port.
  const selectQ = () => press(34, 8);
  await selectQ();
  expect("the count is selected, and can be tapped", [await title(), await field("tap")], ["port q", ""]);
  await setField("tap", "11:8");
  expect("past the end of the bus is refused, with the widths", [await page.textContent("#hint"), (await status()).instances], ["bits 11 to 8 are past the end of `q`, which is 8 bits wide", 4]);
  await setField("tap", "3:0");
  expect("a tap, selected", [await title(), await field("param:OFFSET"), await field("param:WIDTH"), await field("pin:Y")], ["instance slice_0", "0", "4", "q_3_0"]);
  await selectQ();
  await setField("tap", "7:4");
  expect("and another", [await title(), await field("param:OFFSET"), await field("pin:Y"), (await status()).instances], ["instance slice_1", "4", "q_7_4", 6]);
  await page.click("#fit");
  await settled();

  // Where each was put, from what the page shows of it: the wire out
  // of a tap starts at its output and runs two along.
  const problems = await texts("#problems li:not(.none)");
  const ends = problems.map((text) => /a wire of `(q_\d_\d)` ends on nothing at \((\d+), (\d+)\)/.exec(text)).filter(Boolean);
  expect("each has a short wire out, its end the only thing unfinished", ends.map((found) => found[1]).sort(), ["q_3_0", "q_7_4"]);
  const end = (name) => {
    const found = ends.find((each) => each[1] === name);
    return [Number(found[2]), Number(found[3])];
  };
  const [low, high] = [end("q_3_0"), end("q_7_4")];
  expect("the first tapped is the higher on the sheet", low[1] < high[1], true);

  // ---- Joined, the other way up ----

  await press(low[0] - 1, low[1]);
  expect("the wire out of the first tap", await title(), "net q_3_0");
  await page.keyboard.down("Shift");
  await press(high[0] - 1, high[1]);
  await page.keyboard.up("Shift");
  expect("both wires selected can be joined", [await title(), await field("join")], ["2 selected", ""]);
  await setField("join", "next");
  expect("a name that is taken is refused", await page.textContent("#hint"), "there is already a port or net `next`");
  await setField("join", "swapped");
  expect("a joiner: the higher on the sheet is its upper bits", [await title(), await field("pin:A"), await field("pin:B"), await field("pin:Y")], ["instance join_0", "q_3_0", "q_7_4", "swapped"]);
  await page.click("#fit");
  await settled();
  const after = await texts("#problems li:not(.none)");
  const out = /a wire of `swapped` ends on nothing at \((\d+), (\d+)\)/.exec(after.join("\n"));
  expect("joined by wires, with one out of the joiner", [after.length, out !== null], [1, true]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // ---- Simulated: those bits ----

  // A probe on each of the three, then the count run to 0x25.
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  await page.click("#fit");
  await settled();
  // The wire out of each tap, where it was pressed before, and the
  // wire out of the joiner, whose end is still loose.
  const spots = [
    [low[0] - 1, low[1]],
    [high[0] - 1, high[1]],
    [Number(out[1]) - 1, Number(out[2])],
  ];
  for (const spot of spots) {
    await press(...spot);
    await page.keyboard.press("p");
    await settled();
  }
  await settled();
  expect("three rows", (await wave()).rows.map((row) => row.name), ["q_3_0", "q_7_4", "swapped"]);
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
  // The cursor at the end of the run: what each row has now.
  await page.click("#wave-fit");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  const { from, scale } = await wave();
  await page.mouse.click(waveBox.x + 130 + (378 - from) * scale, waveBox.y + 22 + 11);
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[2]?.value != null, null, { timeout: 5000 }).catch(() => {});
  expect("the low half is 5, the high half 2, and joined the other way up they are 0x52", (await wave()).rows.map((row) => row.value), ["5", "2", "52"]);

  // ---- Undone ----

  await page.click("#sim-toggle");
  await settled();
  await page.mouse.click(box.x + box.width - 8, box.y + 8);
  await page.keyboard.press("Escape");
  for (let step = 0; step < 6; step += 1) {
    await page.keyboard.press("Control+z");
  }
  await settled();
  const undone = await status();
  expect("three probes, the join and the two taps undone: the counter as it was", [undone.instances, undone.wires, undone.canUndo, await page.getAttribute("#project-name", "data-dirty")], [4, 9, false, "false"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`taps: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("taps test passed: two halves of the count tapped, joined the other way up, and simulated: 0x25 gives 5, 2 and 0x52");
