// Breakpoints in a browser, on the counter: put on a signal, checked by
// the simulator in its worker after every cycle, a run at full speed and
// one at 1000 a second each stopped on the cycle one came true, and
// cycles asked for stopped short by one.
//
//   node tests/breaks.mjs      after `npm run build`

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
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  const until = (test, what, timeout = 8000) =>
    page.waitForFunction(test, undefined, { timeout }).catch(() => failures.push(`not seen in time: ${what}`));
  await page.goto(`${url}?project=counter`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.click("#sim-toggle");
  await until(() => document.querySelector("#sim-bar #sim-run") !== null, "the run controls");
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  // Reset for a cycle, then out of reset and counting.
  const input = (name) => page.textContent(`#sim [data-input="${name}"] [data-act="value"]`);
  const give = async (name, wanted) => {
    if ((await input(name)) !== wanted) await page.click(`#sim [data-input="${name}"] [data-act="value"]`);
    await page
      .waitForFunction((args) => document.querySelector(`#sim [data-input="${args[0]}"] [data-act="value"]`)?.textContent === args[1], [name, wanted], { timeout: 5000 })
      .catch(() => failures.push(`not seen in time: ${name} ${wanted}`));
  };
  await give("rst", "1");
  await page.click("#sim-cycle");
  await give("rst", "0");
  await give("en", "1");

  expect("the speeds", await page.locator("#sim-speed option").allTextContents(), ["1/s", "10/s", "100/s", "1000/s", "full speed"]);

  await page.click("#sim-breaks-open");
  await until(() => document.querySelector("#sim-breaks")?.checkVisibility(), "the breakpoints");
  await until(() => document.querySelectorAll("#sim-break-names option").length > 0, "the signals to choose from");
  const names = await page.locator("#sim-break-names option").evaluateAll((options) => options.map((option) => option.value));
  expect("q and wrap among the signals", ["q", "wrap"].every((name) => names.includes(name)), true);

  // One the simulator refuses, and why.
  await page.fill("#sim-break-signal", "q");
  await page.fill("#sim-break-condition", "rises");
  await page.click("#sim-break-new");
  await until(() => document.querySelector("#sim-break-problem") !== null, "refused");
  expect("why", (await page.textContent("#sim-break-problem")).includes("one-bit signal"), true);

  // q == 0x10, at full speed.
  await page.fill("#sim-break-condition", "== 0x10");
  await page.click("#sim-break-new");
  await until(() => document.querySelectorAll("#sim-break-list li[data-id]").length === 1, "one breakpoint");
  await page.selectOption("#sim-speed", "0");
  await page.click("#sim-run");
  await until(() => document.querySelector("#sim-break-hit") !== null && document.querySelector("#sim-run") !== null, "stopped at q == 0x10");
  expect("where it stopped", (await page.textContent("#sim-break-hit")).replace(/\s+/g, " ").trim().replace(/^Stopped at time [0-9A-F]+: /, ""), "q == 0x10, q = 10");
  expect("counted", await page.textContent("#sim-break-list li[data-id] .hits"), "1×");

  // That one off, wrap rises, at 1000 a second.
  await page.uncheck("#sim-break-list li[data-id] input");
  await page.fill("#sim-break-signal", "wrap");
  await page.fill("#sim-break-condition", "rises");
  await page.click("#sim-break-new");
  await until(() => document.querySelectorAll("#sim-break-list li[data-id]").length === 2, "two breakpoints");
  await page.selectOption("#sim-speed", "1000");
  await page.click("#sim-run");
  await until(() => document.querySelector("#sim-break-hit")?.textContent.includes("wrap rises") && document.querySelector("#sim-run") !== null, "stopped at wrap rises", 10000);
  expect("where it stopped, at 1000 a second", (await page.textContent("#sim-break-hit")).replace(/\s+/g, " ").trim().replace(/^Stopped at time [0-9A-F]+: /, ""), "wrap rises, wrap = 1");

  // Cycles asked for, stopped short: q changes on the first.
  await page.fill("#sim-break-signal", "q");
  await page.fill("#sim-break-condition", "changes");
  await page.click("#sim-break-new");
  await until(() => document.querySelectorAll("#sim-break-list li[data-id]").length === 3, "three breakpoints");
  const before = await page.textContent("#sim-bar-time");
  await page.fill("#sim-many", "50");
  await page.click("#sim-n");
  await until(() => document.querySelector("#sim-break-hit")?.textContent.includes("q changes"), "fifty cycles, stopped at the first");
  const time = (text) => parseInt(text.replace("time ", ""), 16);
  const after = await page.textContent("#sim-bar-time");
  expect("one cycle, not fifty", time(after) - time(before) < 50 * 2, true);
  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  server.httpServer.close();
}
if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("breaks: breakpoints put on, refused with why, a run at full speed and one at 1000 a second stopped where they came true, cycles stopped short");
