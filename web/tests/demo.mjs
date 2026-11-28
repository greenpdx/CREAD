// The demo the page opens with, in a headless browser: a 4-bit ALU whose
// operation a 4-bit counter chooses. Simulated as it opens, with no reset
// pressed, a and b go through each operation in turn, each cycle the
// next, and the waveform names it.
//
//   node tests/demo.mjs [screenshot.png]      after `npm run build`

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

  expect("the page opens with the demo", await texts("#modules li .name"), ["alu_demo", "counter"]);
  expect("with nothing wrong", await texts("#problems li"), ["nothing unfinished or wrong"]);
  expect("and nothing to save", await page.getAttribute("#project-name", "data-dirty"), "false");

  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  expect("it powers up as 0, as its project says", await page.inputValue("#sim-powerup"), "zero");
  expect("the clock is one from the start", await page.isEnabled("#sim-edge"), true);
  await type("a", "5");
  await type("b", "3");

  // 5 and 3 through each code of the counter: RISC-V's operations, and
  // 0 for a code of none.
  const wanted = ["8", "8", "0", "0", "6", "0", "7", "1", "2", "0", "0", "0", "0", "0", "0", "0"];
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

  // The waveform names the operation at the cursor.
  await page.click("#wave-fit");
  await settled();
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const waveBox = await page.locator("#waveform").boundingBox();
  const at = async (time) => {
    const { from, scale } = await wave();
    await page.mouse.click(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 11);
    await settled();
    return (await wave()).rows[0].value;
  };
  expect("the waveform's rows", (await wave()).rows.map((row) => row.name).slice(0, 4), ["op", "a", "b", "y"]);
  // The counter steps on each rising edge, at 5, 15 and so on.
  expect("ADD at first", await at(2), "ADD");
  expect("SLL from the first edge", await at(10), "SLL");
  expect("SUB from the eighth", await at(80), "SUB");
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
