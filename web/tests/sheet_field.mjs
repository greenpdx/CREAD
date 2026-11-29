// A value typed on the sheet, in a headless browser, on the demo ALU:
// a press on a wide input opens a field over it holding its value; Enter
// sets it, the panel and the outputs following; a value that does not
// fit is said under the field and changes nothing until put right or let
// go; Escape, or a press elsewhere, leaves the input as it was. A one bit
// input still turns over when pressed, and is typed with Alt; a clock's
// field is its period.
//
//   node tests/sheet_field.mjs      after `npm run build`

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
  const errors = [];
  /// The page on a project, simulating, fitted.
  const open = async (query) => {
    const page = await browser.newPage({ viewport: { width: 1400, height: 820 } });
    page.on("pageerror", (error) => errors.push(error.message));
    page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
    await page.goto(url + query);
    await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 60000 });
    await page.click("#sim-toggle");
    await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 20000 });
    await page.click("#fit");
    await page.waitForTimeout(300);
    return page;
  };
  let page = await open("");
  const box = await page.locator("#schematic").boundingBox();
  const panel = (name) => page.evaluate((name) => {
    const row = document.querySelector(`#sim [data-input="${name}"]`);
    const typed = row?.querySelector("input:not([data-act])");
    return typed ? typed.value : (row?.querySelector('[data-act="value"]')?.textContent ?? null);
  }, name);
  const becomes = (name, value, what) =>
    page.waitForFunction(([name, value]) => {
      const row = document.querySelector(`#sim [data-input="${name}"]`);
      const typed = row?.querySelector("input:not([data-act])");
      return (typed ? typed.value : row?.querySelector('[data-act="value"]')?.textContent) === value;
    }, [name, value], { timeout: 5000 }).catch(() => failures.push(`not seen in time: ${what}`));
  const time = async () => Number(await page.getAttribute("#sim", "data-time"));
  const field = () => page.locator("#sheet-field").count();
  /// A press on an input's symbol on the sheet, with Alt if asked.
  const pressOn = async (name, alt = false) => {
    const places = JSON.parse(await page.getAttribute("#sim", "data-places"));
    const [x, y] = places[name];
    if (alt) await page.keyboard.down("Alt");
    await page.mouse.click(box.x + x - 8, box.y + y);
    if (alt) await page.keyboard.up("Alt");
    await page.waitForTimeout(150);
  };
  const away = async () => {
    await page.mouse.click(box.x + box.width - 40, box.y + 40);
    await page.waitForTimeout(150);
  };

  // ---- the demo ALU: a and b of four bits, clk a clock, rst a button ----

  // A wide input: its field, over it, holding its value, all selected.
  await pressOn("a");
  expect("a's field open", [await field(), await page.getAttribute("#sheet-field", "data-input")], [1, "a"]);
  expect("holding a's value", await page.inputValue("#sheet-field-value"), "0");
  expect("focused, all selected", await page.evaluate(() => {
    const input = document.activeElement;
    return [input?.id, input?.selectionStart, input?.selectionEnd];
  }), ["sheet-field-value", 0, 1]);
  const near = await page.locator("#sheet-field").boundingBox();
  const places = JSON.parse(await page.getAttribute("#sim", "data-places"));
  expect("over its symbol", Math.abs(near.x + near.width / 2 - (box.x + places.a[0])) < 2 && near.y > box.y + places.a[1] && near.y < box.y + places.a[1] + 30, true);
  // Typed, and Enter: set, the panel following, the field gone.
  await page.keyboard.type("0xa");
  await page.keyboard.press("Enter");
  await becomes("a", "10", "a set to 10");
  expect("set: the field gone", await field(), 0);
  const settledAt = await time();
  // A value that does not fit: said, and nothing changed.
  await pressOn("b");
  await page.keyboard.type("99");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#sheet-field-error");
  expect("refused, and why", (await page.textContent("#sheet-field-error")).trim(), "`99` does not fit in 4 bits");
  expect("still open, to be put right", await field(), 1);
  expect("nothing changed", [await time(), await panel("b")], [settledAt, "0"]);
  // A press elsewhere while it says why: it waits; Escape lets it go.
  await away();
  expect("waiting while it says why", await field(), 1);
  await page.focus("#sheet-field-value");
  await page.keyboard.press("Escape");
  expect("Escape: gone, b as it was", [await field(), await time(), await panel("b")], [0, settledAt, "0"]);
  // Refused, then typed in again: the reason goes, and a press
  // elsewhere lets it go as it would any.
  await pressOn("b");
  await page.keyboard.type("99");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#sheet-field-error");
  await page.keyboard.press("Backspace");
  expect("typing again: the reason gone", await page.locator("#sheet-field-error").count(), 0);
  await away();
  expect("then a press elsewhere: gone, b as it was", [await field(), await panel("b")], [0, "0"]);
  // Put right: typed again.
  await pressOn("b");
  await page.keyboard.type("0b0101");
  await page.keyboard.press("Enter");
  await becomes("b", "5", "b set to 5");
  // Typed, then a press elsewhere: left as it was.
  const before = await time();
  await pressOn("b");
  await page.keyboard.type("7");
  await away();
  expect("pressed away: gone, b as it was", [await field(), await panel("b"), await time()], [0, "5", before]);

  // A button, held while pressed: no field; with Alt, typed, nothing held.
  await pressOn("rst");
  expect("rst, a button: no field, let go to 0", [await field(), await panel("rst")], [0, "0"]);
  await pressOn("rst", true);
  expect("a button with Alt: its field, nothing held", [await field(), await page.inputValue("#sheet-field-value"), await panel("rst")], [1, "0", "0"]);
  await page.keyboard.type("1");
  await page.keyboard.press("Enter");
  await becomes("rst", "1", "the button typed 1");

  // A clock: its field is its period.
  await pressOn("clk");
  expect("a clock's field: its period", [await field(), await page.inputValue("#sheet-field-value"), (await page.textContent("#sheet-field label")).includes("a clock: its period")], [1, "10", true]);
  await page.keyboard.type("7");
  await page.keyboard.press("Enter");
  await page.waitForSelector("#sheet-field-error");
  expect("an odd period refused", (await page.textContent("#sheet-field-error")).trim(), "a clock's period is an even number of time units, 2 or more, not 7");
  await page.fill("#sheet-field-value", "20");
  await page.keyboard.press("Enter");
  await page.waitForFunction(() => document.querySelector("#sheet-field") === null, null, { timeout: 5000 }).catch(() => failures.push("the clock's field not closed"));
  expect("the period, 20", await page.inputValue('#sim [data-input="clk"] [data-act="period"]'), "20");
  await page.close();

  // ---- the counter: en of one bit, turned over, or typed with Alt ----

  page = await open("?project=counter");
  await pressOn("en");
  await becomes("en", "1", "en turned over");
  expect("en turned over: no field", await field(), 0);
  await pressOn("en", true);
  expect("with Alt, its field", [await field(), await page.inputValue("#sheet-field-value")], [1, "1"]);
  await page.keyboard.type("x");
  await page.keyboard.press("Enter");
  await becomes("en", "x", "en typed x");

  expect("errors in the page", errors, []);
} catch (error) {
  failures.push(`stopped: ${error.message.split("\n")[0]}`);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`sheet field: ${failures.length} failed`);
  for (const failure of failures) console.error(`  ${failure}`);
  process.exit(1);
}
console.log("sheet field: inputs typed on the sheet, set with Enter, refused with why, let go with Escape or a press elsewhere; one bit turned over, or typed with Alt; a clock's period");
