// The menu of a right click, in a headless browser: what is under the
// pointer is selected for it, its items are what can be done to that,
// each does what its key does, and it goes away as a menu should. What
// is selected is copied, pasted and duplicated, from it and by keys.
//
//   node tests/menu.mjs [screenshot.png]      after `npm run build`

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
  const press = async (x, y, options = {}) => {
    const [px, py] = await point(x, y);
    if (options.shift) {
      await page.keyboard.down("Shift");
    }
    await click(px, py, options);
    if (options.shift) {
      await page.keyboard.up("Shift");
    }
    await settled();
  };
  const right = (x, y) => press(x, y, { button: "right" });
  const shown = () => page.locator("#menu").count().then((count) => count > 0);
  const items = () => page.locator("#menu > *").evaluateAll((all) => all.map((each) => (each.tagName === "HR" ? "-" : `${each.dataset.menu}${each.disabled ? " (off)" : ""}`)));
  const choose = async (label) => {
    await page.click(`#menu [data-menu="${label}"]`);
    await settled();
  };
  // What the sheet looks like, to tell that something on it changed.
  const picture = () => page.evaluate(() => document.querySelector("#schematic").toDataURL());
  const set = async (key, value) => {
    const input = page.locator(`#properties [data-field="${key}"] input`);
    await input.fill(String(value));
    await input.press("Enter");
    await settled();
  };

  // ---- Drawn: an input into a buffer, and a second buffer ----

  await page.click("#file-menu").then(() => page.click("#new"));
  await settled();
  await tool("port:in");
  await press(4, 4);
  await tool("buf");
  await press(16, 4);
  await tool("buf");
  await press(16, 12);
  await tool("select");
  await press(16, 4.5);
  const first = (await status()).selection;
  await set("pin:A", "a");
  await press(16, 12.5);
  const second = (await status()).selection;
  expect("two buffers drawn", (await status()).instances, 2);

  // ---- On a thing: it alone is selected, and the menu is for it ----

  await right(16, 4.5);
  expect("a right click selects what is under it", (await status()).selection, first);
  expect("the items for an instance", await items(), ["Rotate", "Delete", "Cut", "Copy", "Duplicate", "-", "Paste (off)", "Undo", "Redo (off)", "Select all", "Show everything"]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }
  const before = await picture();
  await choose("Rotate");
  expect("the menu goes once an item is chosen", await shown(), false);
  expect("rotated, the sheet is drawn differently", (await picture()) !== before, true);
  expect("and it can be undone", (await status()).canUndo, true);
  await right(30, 20);
  expect("on nothing, nothing is selected", (await status()).selection, []);
  expect("the items for nothing", await items(), ["Paste (off)", "Undo", "Redo (off)", "Select all", "Show everything"]);
  await choose("Undo");
  await press(16, 4.5);
  expect("Undo from the menu turns it back", (await picture()) === before, true);

  // ---- Keys: Escape puts it away; arrows and Enter choose ----

  await right(16, 4.5);
  await page.keyboard.press("Escape");
  await settled();
  expect("Escape puts the menu away", await shown(), false);
  expect("and keeps what is selected", (await status()).selection, first);
  await right(16, 4.5);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await settled();
  expect("down once and Enter is Delete", (await status()).instances, 1);
  await right(30, 20);
  await choose("Undo");
  expect("and Undo brings it back", (await status()).instances, 2);

  // ---- A press elsewhere puts it away, and does what it does ----

  // Left of where the menu opened, so not on it.
  await right(16, 4.5);
  await press(4, 14);
  expect("a press elsewhere puts the menu away", await shown(), false);
  expect("and does what it does: on nothing, selects nothing", (await status()).selection, []);
  await press(16, 12.5);

  // ---- Several selected: a right click on one of them keeps them ----

  await press(16, 4.5, { shift: true });
  expect("two selected", (await status()).selection.length, 2);
  await right(16, 12.5);
  expect("a right click on one of the selection keeps it all", (await status()).selection.length, 2);
  await choose("Delete");
  expect("Delete from the menu removes both", (await status()).instances, 0);
  await page.keyboard.press("Control+z");
  await settled();
  expect("undone", (await status()).instances, 2);

  // ---- A port: it can be probed from the menu ----

  await right(3.2, 4);
  const port = (await status()).selection;
  expect("a port selected", port.length === 1 && port[0] !== first[0] && port[0] !== second[0], true);
  expect("the items for a port", await items(), ["Rotate (off)", "Delete", "Cut", "Copy", "Duplicate", "Probe", "-", "Paste (off)", "Undo", "Redo", "Select all", "Show everything"]);
  await choose("Probe");
  await right(3.2, 4);
  expect("probed, the menu takes it away", (await items()).includes("Remove probe"), true);
  await page.keyboard.press("Escape");

  // ---- Copy, paste and duplicate ----

  await right(30, 20);
  expect("nothing copied, Paste cannot be chosen", (await items()).includes("Paste (off)"), true);
  await page.keyboard.press("Escape");
  await right(16, 12.5);
  const instances = (await status()).instances;
  expect("the items for an instance, with copying", await items(), ["Rotate", "Delete", "Cut", "Copy", "Duplicate", "-", "Paste (off)", "Undo", "Redo (off)", "Select all", "Show everything"]);
  await choose("Copy");
  expect("copying says so", (await status()).message, "copied 1 thing");
  await right(30, 20);
  await choose("Paste");
  const pasted = await status();
  expect("pasted where the menu was asked for", pasted.instances, instances + 1);
  expect("and what was pasted is selected", pasted.selection.length === 1 && pasted.selection[0] !== second[0], true);
  await page.mouse.move(...(await point(30, 26)));
  await page.keyboard.press("Control+v");
  await settled();
  expect("Ctrl+V pastes where the pointer is", (await status()).instances, instances + 2);
  await press(16, 12.5);
  await page.keyboard.press("Control+d");
  await settled();
  const duplicated = await status();
  expect("Ctrl+D duplicates", duplicated.instances, instances + 3);
  expect("and selects the copy", duplicated.selection.length === 1 && duplicated.selection[0] !== second[0], true);
  await press(16, 12.5);
  await press(3.2, 4, { shift: true });
  await page.keyboard.press("Control+c");
  await settled();
  expect("an instance and a port copied", (await status()).message, "copied 2 things");
  await right(16, 12.5);
  await choose("Duplicate");
  expect("Duplicate from the menu", (await status()).instances, instances + 4);
  for (let step = 0; step < 4; step += 1) {
    await page.keyboard.press("Control+z");
  }
  await settled();
  expect("each was one step", (await status()).instances, instances);

  // ---- Dragging from the palette, the right button gives it up ----

  const entry = await page.locator('#palette [data-tool="not"]').boundingBox();
  const was = (await status()).instances;
  await page.mouse.move(entry.x + entry.width / 2, entry.y + entry.height / 2);
  await page.mouse.down();
  await page.mouse.move(...(await point(30, 20)), { steps: 6 });
  await page.mouse.down({ button: "right" });
  await page.mouse.up({ button: "right" });
  await page.mouse.up();
  await settled();
  expect("no menu with a block in hand", await shown(), false);
  expect("the block is given up", [(await status()).tool, (await status()).instances], ["select", was]);

  // ---- And Delete, as a key ----

  await press(16, 12.5);
  await page.keyboard.press("Delete");
  await settled();
  expect("the Delete key removes what is selected", (await status()).instances, 1);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`menu: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("menu test passed: a right click selects, offers what can be done, does it as its key would, and goes away");
