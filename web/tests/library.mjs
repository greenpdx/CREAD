// The library, in a headless browser: in the sample counter, a
// clock_divider is placed from the palette's Library, and comes with the
// counter_mod it holds. It is gone into and its copy changed. A new
// project then has the library's own, as it was.
//
//   node tests/library.mjs [screenshot.png]      after `npm run build`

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
  const box = await page.locator("#schematic").boundingBox();

  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const point = async (x, y) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (x - Number(originX)) * Number(zoom), box.y + (y - Number(originY)) * Number(zoom)];
  };
  // An entry of the palette is dragged onto the sheet: after `tool`
  // names one, the next press is where it is let go.
  let carried = null;
  const tool = async (name) => {
    if (name === "select" || name === "wire") {
      await page.click(`#tools [data-tool="${name}"]`);
    } else {
      carried = name;
    }
  };
  const click = async (px, py, options) => {
    if (carried === null) {
      await page.mouse.click(px, py, options);
      return;
    }
    const entry = page.locator(`#palette [data-tool="${carried}"]`);
    carried = null;
    await entry.scrollIntoViewIfNeeded();
    const from = await entry.boundingBox();
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(px, py, { steps: 6 });
    await page.mouse.up();
  };
  const press = async (x, y) => {
    await click(...(await point(x, y)));
    await settled();
  };
  const texts = (selector) => page.locator(selector).allTextContents();
  const trimmed = async (selector) => (await texts(selector)).map((text) => text.trim());
  const field = (key) =>
    page.evaluate((key) => {
      const control = document.querySelector(`#properties [data-field="${key}"]`)?.querySelector("input, select, output");
      return control ? (control.value ?? control.textContent) : null;
    }, key);
  const set = async (key, value) => {
    const input = page.locator(`#properties [data-field="${key}"] input`);
    await input.fill(String(value));
    await input.press("Enter");
    await settled();
  };
  const where = async () => (await status()).module;
  const modules = () => trimmed("#modules li .name");

  // ---- In the palette ----

  expect("the library is a group of the palette", (await trimmed("#palette summary")).includes("Library"), true);
  const offered = await trimmed('#palette [data-group="Library"] button');
  expect("it offers the modules of the library", offered.includes("clock_divider") && offered.includes("seven_segment") && offered.includes("register_file"), true);
  expect("but not the counter, which the project has, nor the top of the library", [offered.includes("counter"), offered.includes("everything")], [false, false]);
  await page.fill("#palette-search", "slower");
  expect("found by what it says of itself", await trimmed("#palette button"), ["clock_divider"]);

  // ---- Placed, and copied in ----

  await tool("clock_divider");
  await page.fill("#palette-search", "");
  await press(12, 25);
  const placed = await status();
  expect("placed, with what it holds copied into the project", [placed.instances, placed.message, await modules()], [5, "`clock_divider` and `counter_mod` are copied into the project from the library", ["clock_divider", "counter", "counter_mod"]]);
  expect("and no longer offered from the library", (await trimmed('#palette [data-group="Library"] button')).includes("clock_divider"), false);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // ---- Gone into, and its copy changed ----

  await tool("select");
  await press(12, 25.5);
  expect("the instance", [await trimmed("#properties h2"), await field("of")], [["instance clock_divider_0"], "clock_divider"]);
  await page.keyboard.press("Enter");
  await settled();
  expect("gone into", await where(), "clock_divider");
  await page.mouse.click(box.x + box.width - 8, box.y + 8);
  await settled();
  expect("its LIMIT, as the library has it", await field("default:LIMIT"), "9");
  await set("default:LIMIT", "3");
  expect("changed in the copy", await field("default:LIMIT"), "3");
  await page.keyboard.press("u");
  await settled();
  expect("back out", await where(), "counter");

  // ---- Another project has the library's own ----

  await page.click("#file-menu").then(() => page.click("#new"));
  await settled();
  expect("a new project", await modules(), ["main"]);
  expect("offered from the library again", (await trimmed('#palette [data-group="Library"] button')).includes("clock_divider"), true);
  await tool("clock_divider");
  await press(12, 6);
  await tool("select");
  await press(12, 6.5);
  await page.keyboard.press("Enter");
  await settled();
  await page.mouse.click(box.x + box.width - 8, box.y + 8);
  await settled();
  expect("its LIMIT is the library's, unchanged", [await where(), await field("default:LIMIT")], ["clock_divider", "9"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`library: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("library test passed: clock_divider placed from the library with counter_mod, gone into and changed, and the library's own unchanged in a new project");
