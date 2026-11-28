// A state machine simulated, in a headless browser: the detector of 1011
// inside the schematic of tests/projects/fsm, gone into from the tree,
// reset and given 1, 0, 1. The state it is in is lit on its diagram, the
// waveform names it, and what the run has been through is said, what it
// has not marked.
//
//   node tests/fsm_sim.mjs [screenshot.png]      after `npm run build`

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
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=fsm`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const box = await page.locator("#schematic").boundingBox();
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const point = async (x, y) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (x - Number(originX)) * Number(zoom), box.y + (y - Number(originY)) * Number(zoom)];
  };
  const pixel = async (x, y) => {
    const [px, py] = await point(x, y);
    return page.evaluate(
      ([px, py]) => {
        const canvas = document.querySelector("#schematic");
        const area = canvas.getBoundingClientRect();
        const ratio = canvas.width / area.width;
        const data = canvas.getContext("2d").getImageData(Math.round((px - area.x) * ratio), Math.round((py - area.y) * ratio), 1, 1).data;
        return [data[0], data[1], data[2]];
      },
      [px, py],
    );
  };
  const timeIs = (time) => page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
  const press = async (name) => {
    await page.click(`#sim [data-input="${name}"] [data-act="value"]`);
    await settled();
  };
  let time = 0;
  const cycle = async () => {
    await page.click("#sim-cycle");
    time += 10;
    await timeIs(time);
    await settled();
    await settled();
  };
  const field = (label) =>
    page.evaluate((label) => {
      const found = [...document.querySelectorAll("#properties [data-field]")].find((each) => each.dataset.field === label);
      return found?.querySelector("input, select, output")?.value ?? found?.querySelector("output")?.textContent ?? null;
    }, label);

  // ---- Into the detector reset on the clock ----

  await page.click('#tree [data-path="u_s"] .name');
  await page.waitForFunction(() => JSON.parse(document.querySelector("#schematic").dataset.status).module === "detector_s", null, { timeout: 5000 });
  await page.click("#fit");
  await settled();
  expect("nothing wrong with it", await page.locator("#problems li").allTextContents(), ["nothing unfinished or wrong"]);

  // ---- Simulated: reset, then 1, 0, 1 ----

  await page.click("#sim-toggle");
  await timeIs(0);
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await settled();
  await press("arst_n");
  await press("rst");
  await cycle();
  await press("rst");
  for (const din of [1, 0, 1]) {
    const now = await page.textContent('#sim [data-input="din"] [data-act="value"]');
    if (now.trim() !== String(din)) {
      await press("din");
    }
    await cycle();
  }
  // In one_zero_one: lit, one not. Fitted again, the waveform having
  // taken some of the sheet.
  await page.keyboard.press("Escape");
  await page.click("#fit");
  await settled();
  const lit = ([red, green, blue]) => green > red + 15 && green > blue + 10;
  const inside = await pixel(4, 19.4);
  expect(`one_zero_one is lit: ${inside}`, lit(inside), true);
  const other = await pixel(20, 5.4);
  expect(`one is not: ${other}`, lit(other), false);
  // What the run has been through.
  expect(
    "what the run has been through",
    await field("this run has been through"),
    "4 of 4 states, 3 of 6 transitions; not yet: one_zero→none, one_zero_one→one, one_zero_one→one_zero",
  );

  // ---- Its state in the waveform, by name ----

  await page.selectOption('#properties [data-field="fsm:probe"] select', "state");
  await settled();
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 1, null, { timeout: 5000 }).catch(() => {});
  expect("a row of the state", (await wave()).rows.map((row) => [row.name, row.radix]), [["sync.state", "state"]]);
  await page.click("#wave-fit");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  const at = async (time) => {
    const { from, scale } = await wave();
    await page.mouse.click(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 11);
    await settled();
    return (await wave()).rows[0].value;
  };
  // Reset by the clock at 5; then one, one_zero, one_zero_one at the
  // rising edges at 15, 25 and 35.
  expect("the states by name", [await at(10), await at(20), await at(30), await at(38)], ["none", "one", "one_zero", "one_zero_one"]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  // A transition not taken is dashed: the run has not been through it.
  // With the run's coverage gone, nothing is.
  await page.click("#sim-toggle");
  await settled();
  expect("simulation off", (await status()).module, "detector_s");
  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`fsm_sim: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("fsm_sim test passed: the detector simulated inside a schematic, its state lit, named in the waveform, and what the run has been through said");
