// The page put back as it was left, in a browser: a project renamed and
// not saved, the sheet zoomed, a run taken to a time with a breakpoint
// on, the panels open; the page reloaded, and all of it as it was. Then
// File, Start fresh: the demo, as new, and kept so.
//
//   node tests/restore.mjs      after `npm run build`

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
  page.on("dialog", (dialog) => void dialog.accept());
  const until = (test, what, timeout = 8000, arg = undefined) =>
    page.waitForFunction(test, arg, { timeout }).catch(() => failures.push(`not seen in time: ${what}`));
  const drawn = () => page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const zoomNow = async () => Number(await page.getAttribute("#schematic", "data-zoom"));

  await page.goto(url);
  await drawn();
  const demo = await page.inputValue("#project-name");

  // Renamed, so not saved; zoomed in.
  await page.fill("#project-name", "kept-here");
  await page.press("#project-name", "Enter");
  await until(() => document.querySelector("#project-name")?.dataset.dirty === "true", "renamed, not saved");
  const box = await page.locator("#schematic").boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -400);
  await page.keyboard.up("Control");
  await page.waitForTimeout(200);
  const zoomed = await zoomNow();

  // A run taken on, a breakpoint on, its panel open.
  await page.click("#sim-toggle");
  await until(() => document.querySelector("#sim-bar #sim-run") !== null, "simulating");
  await page.fill("#sim-many", "37");
  await page.click("#sim-n");
  await until(() => document.querySelector("#sim-bar-time")?.textContent !== "time 0", "run on");
  await page.waitForTimeout(300);
  const time = await page.textContent("#sim-bar-time");
  await page.click("#sim-breaks-open");
  await until(() => document.querySelectorAll("#sim-break-names option").length > 0, "the signals");
  await page.fill("#sim-break-signal", "clk");
  await page.fill("#sim-break-condition", "rises");
  await page.click("#sim-break-new");
  await until(() => document.querySelectorAll("#sim-break-list li[data-id]").length === 1, "a breakpoint");

  // Kept a moment after, and the page reloaded.
  await page.waitForTimeout(3000);
  await page.reload();
  await drawn();
  await until(() => document.querySelector("#hint")?.textContent.startsWith("put back"), "put back", 15000);
  await until(() => document.querySelector("#sim-bar-time") !== null && document.querySelectorAll("#sim-break-list li[data-id]").length === 1, "the run and its breakpoint", 15000);
  expect("the project, not saved", [await page.inputValue("#project-name"), await page.getAttribute("#project-name", "data-dirty")], ["kept-here", "true"]);
  expect("the zoom", Math.abs((await zoomNow()) - zoomed) < 1e-6, true);
  expect("the run, at the time it had reached", await page.textContent("#sim-bar-time"), time);
  expect("the breakpoint", (await page.textContent("#sim-break-list li[data-id] code")).trim(), "clk rises");
  expect("its panel open", await page.isVisible("#sim-breaks"), true);
  expect("said so", (await page.textContent("#hint")).replace(/\s+/g, " "), `put back kept-here as it was left, not saved, its run at time ${time.replace("time ", "")}`);
  // The waveform has the run again, to that time.
  const wave = JSON.parse(await page.getAttribute("#waveform", "data-status"));
  expect("the waveform's rows", wave.rows.length > 0, true);

  // Start fresh: the demo, as new, and still so after a reload.
  await page.click("#file-menu");
  await page.click("#fresh");
  await page.waitForURL((at) => !at.search.includes("project"), { timeout: 10000 });
  await drawn();
  await until(() => !location.search.includes("fresh"), "the address without ?fresh");
  expect("the demo", [await page.inputValue("#project-name"), await page.getAttribute("#project-name", "data-dirty")], [demo, "false"]);
  expect("not simulating", await page.locator("#sim-bar").count(), 0);
  await page.waitForTimeout(2500);
  await page.reload();
  await drawn();
  await page.waitForTimeout(500);
  expect("the demo again after a reload", await page.inputValue("#project-name"), demo);
  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  server.httpServer.close();
}
if (failures.length) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("restore: a project not saved, the zoom, a run with a breakpoint and its panel put back on reload; Start fresh forgets them");
