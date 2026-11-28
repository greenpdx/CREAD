// A state machine set out in tables, in a headless browser: the detector
// of 1011 of tests/projects/fsm, its state table, its maps and their
// equations, its encodings side by side and the codes no state has; and
// the tables following the machine as its encoding is changed.
//
//   node tests/fsm_tables.mjs [screenshot.png]      after `npm run build`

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
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const texts = async (selector) => (await page.locator(selector).allTextContents()).map((text) => text.trim().replace(/\s+/g, " "));
  // A table's rows, each its cells' text joined by spaces.
  const rows = (selector) => page.locator(`${selector} tr`).evaluateAll((all) => all.map((row) => [...row.children].map((cell) => cell.textContent.trim()).join(" ")));

  // Not a machine: no tables to open.
  expect("the top is not a machine", await page.locator("#machine-tables").count(), 0);
  await page.click('#tree [data-path="u_s"] .name');
  await page.waitForFunction(() => JSON.parse(document.querySelector("#schematic").dataset.status).module === "detector_s", null, { timeout: 5000 });
  await settled();
  await page.click("#machine-tables");
  await settled();

  // The state table: each state, and where it goes on 0 and on 1.
  expect("the state table", await rows("#state-table"), [
    "state din=0 din=1",
    "none none / code=0 found=0 one / code=0 found=0",
    "one one_zero / code=1 found=0 one / code=1 found=0",
    "one_zero none / code=2 found=0 one_zero_one / code=2 found=0",
    "one_zero_one one_zero / code=3 found=0 one / code=3 found=1",
  ]);
  expect("by code", (await rows("#code-table")).slice(0, 2), ["q1 q0 din=0 din=1", "00 00 / 0 0 01 / 0 0"]);
  // The maps, with their equations at least cost, as worked out by hand.
  expect("the equations", await texts("#tables .equation"), [
    "next[1] = q0 & !din | q1 & !q0 & din",
    "next[0] = din",
    "code[1] = q1",
    "code[0] = q0",
    "found = q1 & q0 & din",
  ]);
  // found's map: q1 down the side, q0 din across in Gray order; 1 only
  // where q1, q0 and din are.
  expect("found's map", await rows('#tables [data-map="found"] .kmap'), ["q1 \\ q0 din 00 01 11 10", "0 0 0 0 0", "1 0 0 1 0"]);
  // Binary: six products and eleven literals, from the equations.
  const encodings = await rows("#encodings");
  expect("the encodings", [encodings[0], encodings[1], encodings.length], ["encoding flip-flops products literals", "binary 2 6 11", 4]);
  expect("every code a state's", await texts("#tables p.note"), ["none: every code is a state's"]);

  // ---- One-hot: four bits, and codes no state has ----

  await page.click("#machine-tables");
  await page.keyboard.press("Escape");
  await page.selectOption('#properties [data-field="fsm:encoding"] select', "one-hot");
  await settled();
  await page.click("#machine-tables");
  await settled();
  const unused = await texts("#unused li");
  expect("sixteen codes, four states: the first codes no state has", unused.slice(0, 3), ["0000: stays", "0011: stays", "0101: stays"]);
  expect("twelve of sixteen, all listed", unused.length, 12);
  // Five variables: four of the state and din. Seven maps: four bits of
  // the next state, and the outputs' three.
  expect("seven maps", await page.locator("#tables .kmap").count(), 7);
  // Safe: they go to the start.
  await page.selectOption('#properties [data-field="fsm:safe"] select', "go to the start");
  await settled();
  expect("safe", (await texts("#unused li"))[0], "0000: goes to none");
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  await page.click("#tables .close");
  await settled();
  expect("closed", await page.locator("#tables").count(), 0);
  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`fsm_tables: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("fsm_tables test passed: the detector's state table, maps and equations, encodings and unused codes, following its encoding");
