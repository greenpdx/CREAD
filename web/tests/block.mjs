// Making a block, in a headless browser, on the sample counter: the
// adder and the constant one it adds are selected and made a block.
// The counter counts as it did, the block can be gone into, and one
// undo leaves every file as it was.
//
//   node tests/block.mjs [screenshot.png]      after `npm run build`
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
  const nowhere = async () => {
    await page.mouse.click(box.x + box.width - 8, box.y + 8);
    await page.keyboard.press("Escape");
    await settled();
  };
  const dirty = () => page.getAttribute("#project-name", "data-dirty");

  /// Runs the counter from reset for five counted clocks, and gives
  /// what it shows; then stops simulating.
  const count = async () => {
    await page.click("#sim-toggle");
    await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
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
    await page.fill("#sim-many", "5");
    await page.click("#sim-n");
    await timeIs(60);
    const shown = [await page.textContent('#sim [data-output="q"] output'), await page.textContent('#sim [data-output="wrap"] output'), await texts("#sim-error")];
    await page.click("#sim-toggle");
    await settled();
    return shown;
  };

  // ---- As it is ----

  expect("the counter as drawn counts to five", await count(), ["05", "0", []]);
  expect("with nothing selected there is nothing to make a block of", await page.locator('#properties [data-field="make-block"]').count(), 0);

  // ---- The adder and its constant, made a block ----

  await page.click("#fit");
  await settled();
  await press(14, 8.5);
  expect("the adder", (await status()).selection, ["u_inc"]);
  await page.keyboard.down("Shift");
  await press(6, 8.4);
  await page.keyboard.up("Shift");
  expect("and the constant with it", [(await status()).selection, await texts("#properties h2")], [["u_inc", "u_one"], ["2 selected"]]);
  const name = page.locator('#properties [data-field="make-block"] input');
  await name.fill("counter");
  await name.press("Enter");
  await settled();
  expect("a name that is taken is refused", [await page.textContent("#hint"), await texts("#modules li .name")], ["there is already a module `counter`", ["counter"]]);
  await page.locator('#properties [data-field="make-block"] input').fill("incr");
  await page.locator('#properties [data-field="make-block"] input').press("Enter");
  await settled();
  const made = await status();
  expect("a new module, and an instance of it in place of the two", [await texts("#modules li .name"), made.instances, made.selection.length, await texts("#properties h2")], [["counter", "incr"], 3, 1, ["instance incr"]]);
  expect("every connection is still drawn", await texts("#problems li:not(.none)"), []);
  expect("it is in the tree", await texts("#tree li .name"), ["counter", "incr"]);
  expect("and the project has changed", await dirty(), "true");
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // The same circuit: it counts as it did.
  expect("with the block, the counter counts to five as before", await count(), ["05", "0", []]);

  // ---- Inside it ----

  await page.click("#fit");
  await settled();
  await page.click('#tree li:nth-child(2) .name');
  await settled();
  const inside = await status();
  expect("inside the block: the two, and the wire between them", [inside.module, inside.path.length, inside.instances, await texts("#trail button")], ["incr", 1, 2, ["counter", "incr"]]);
  expect("nothing in it is left undrawn", await texts("#problems li:not(.none)"), []);
  await nowhere();
  await page.keyboard.press("u");
  await settled();
  expect("and out", (await status()).module, "counter");

  // ---- One undo ----

  await nowhere();
  await page.keyboard.press("Control+z");
  await settled();
  const undone = await status();
  expect("one undo: the module is gone, the two are back, and no file differs from what is kept", [await texts("#modules li .name"), undone.instances, undone.wires, await dirty()], [["counter"], 4, 9, "false"]);
  await page.keyboard.press("Control+Shift+z");
  await settled();
  expect("and redo makes it again", [await texts("#modules li .name"), (await status()).instances], [["counter", "incr"], 3]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`block: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("block test passed: the counter's adder and constant made a block, the same count after as before, the block entered, and one undo");
