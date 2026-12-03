// The page held to good practice (ui-plan.md): an area selected with a
// box, Ctrl+A, the arrow keys, a block picked up from the palette with a
// click, a trackpad that moves the sheet and a wheel that zooms it, Space
// with a drag, Fit that only fits, Escape that closes the panel on top,
// a refused value said beside its field, the File menu from the
// keyboard, toggles that say they are on, a focus ring, and `?` for the
// keys.
//
//   node tests/ui.mjs      after `npm run build`

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  } else {
    console.log(`  ok ${what}`);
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
  const data = () => page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
  const status = async () => JSON.parse((await data()).status);
  const until = (test, what, timeout = 5000) =>
    page.waitForFunction(test, undefined, { timeout }).catch(() => failures.push(`not seen in time: ${what}`));
  // A sheet point on the screen, as the view is now.
  // The canvas is measured each time: the bar of the simulation and the
  // sidebars move it.
  const point = async (x, y) => {
    const { zoom, originX, originY } = await data();
    const now = await page.locator("#schematic").boundingBox();
    return [now.x + (x - Number(originX)) * Number(zoom), now.y + (y - Number(originY)) * Number(zoom)];
  };
  const dragOnSheet = async (from, to, modifier) => {
    const [a, b] = [await point(...from), await point(...to)];
    if (modifier) await page.keyboard.down(modifier);
    await page.mouse.move(...a);
    await page.mouse.down();
    await page.mouse.move(...b, { steps: 6 });
    await page.mouse.up();
    if (modifier) await page.keyboard.up(modifier);
    await settled();
  };
  const sheetFocus = async () => {
    // Keys go to the sheet when nothing that is typed in has the focus.
    await page.evaluate(() => document.activeElement?.blur());
  };

  // ---- 1, 17: a box ----
  const origin = [(await data()).originX, (await data()).originY];
  await dragOnSheet([11, 5], [28, 16]);
  const boxed = (await status()).selection;
  expect("a box left to right: the adder and the register in it", ["u_inc", "u_reg"].every((id) => boxed.includes(id)) && !boxed.includes("u_one"), true);
  expect("the sheet did not move", [(await data()).originX, (await data()).originY], origin);
  await dragOnSheet([28.5, 2], [11, 16]);
  expect("right to left: what it touches, more", (await status()).selection.length > boxed.length, true);
  await dragOnSheet([3, 5], [10, 10], "Shift");
  expect("with Shift: added to", (await status()).selection.includes("u_one"), true);
  const [nowhere] = [await point(30, 30)];
  await page.mouse.click(...nowhere);
  await settled();
  expect("a click on nothing: nothing selected", (await status()).selection, []);

  // ---- 2: Ctrl+A, Delete, one undo ----
  const instances = (await status()).instances;
  await sheetFocus();
  await page.keyboard.press("Control+a");
  await settled();
  expect("Ctrl+A: everything", (await status()).selection.length > instances, true);
  await page.keyboard.press("Delete");
  await settled();
  expect("all of it deleted", (await status()).instances, 0);
  await page.keyboard.press("Control+z");
  await settled();
  expect("one undo: all of it back", (await status()).instances, instances);
  // In a field, Ctrl+A selects its text, not the sheet.
  await page.fill("#palette-search", "nand");
  await page.focus("#palette-search");
  await page.keyboard.press("Control+a");
  expect("Ctrl+A in a field: its text", [await page.evaluate(() => document.activeElement.selectionEnd - document.activeElement.selectionStart), (await status()).selection.length], [4, 0]);
  await page.fill("#palette-search", "");

  // ---- 3: the arrow keys ----
  await page.mouse.click(...(await point(24, 9.5)));
  await settled();
  expect("the register selected", (await status()).selection, ["u_reg"]);
  const fieldOf = (name) => page.inputValue(`#properties [data-field="${name}"] input`).catch(() => null);
  await sheetFocus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Shift+ArrowDown");
  await settled();
  expect("moved by the arrows: three undo steps", (await status()).canUndo, true);
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+z");
  await settled();
  expect("undone, step by step", (await status()).canUndo, false);
  void fieldOf;

  // ---- 4: a block picked up with a click ----
  const before = (await status()).instances;
  await page.locator('#palette [data-tool="and"]').scrollIntoViewIfNeeded();
  await page.click('#palette [data-tool="and"]');
  await settled();
  expect("clicked: the and gate is the tool", (await status()).tool, "and");
  expect("its entry says it is on", await page.getAttribute('#palette [data-tool="and"]', "aria-pressed"), "true");
  expect("the hint says to press on the sheet", (await page.textContent("#hint")).startsWith("press on the sheet to put and down"), true);
  await page.keyboard.down("Shift");
  await page.mouse.click(...(await point(34, 24)));
  await page.mouse.click(...(await point(40, 24)));
  await page.keyboard.up("Shift");
  await settled();
  expect("two put down with Shift", (await status()).instances, before + 2);
  expect("and still the tool", (await status()).tool, "and");
  await sheetFocus();
  await page.keyboard.press("Escape");
  await settled();
  expect("Escape: back to select", (await status()).tool, "select");

  // ---- 5: trackpad and wheel; 6: Space with a drag ----
  const middle = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(...middle);
  let was = await data();
  await page.mouse.wheel(30, 0);
  await settled();
  let now = await data();
  expect("a sideways scroll moves the sheet, not its zoom", [now.zoom === was.zoom, now.originX !== was.originX], [true, true]);
  was = now;
  await page.mouse.wheel(0, 100);
  await settled();
  now = await data();
  expect("a wheel's notch zooms", now.zoom !== was.zoom, true);
  was = now;
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -5);
  await page.keyboard.up("Control");
  await settled();
  now = await data();
  expect("a pinch (Ctrl, small steps) zooms", now.zoom !== was.zoom, true);
  was = now;
  await sheetFocus();
  await page.keyboard.down(" ");
  await page.mouse.move(...middle);
  await page.mouse.down();
  await page.mouse.move(middle[0] + 80, middle[1] + 40, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up(" ");
  await settled();
  now = await data();
  expect("Space with a drag moves the sheet and selects nothing", [now.originX !== was.originX, (await status()).selection], [true, []]);

  // ---- 6: Fit only fits; 8: Escape closes the panel on top ----
  await page.click("#verilog-toggle");
  await until(() => document.querySelector("#verilog-view") !== null, "the Verilog open");
  was = await data();
  await page.click("#fit");
  await settled();
  expect("Fit: the view changed, the Verilog still open", [(await data()).zoom !== was.zoom || (await data()).originX !== was.originX, await page.locator("#verilog-view").count()], [true, 1]);
  await page.click("#bench-toggle");
  await until(() => document.querySelector("#bench") !== null, "the Testbench open");
  await page.locator("#fit").focus();
  await page.keyboard.press("Escape");
  await until(() => document.querySelector("#bench") === null, "Escape: the Testbench, opened last, closed");
  expect("the Verilog still open", await page.locator("#verilog-view").count(), 1);
  await page.locator("#fit").focus();
  await page.keyboard.press("Escape");
  await until(() => document.querySelector("#verilog-view") === null, "Escape again: the Verilog closed");

  // ---- 7: a refused value, said beside its field ----
  await page.click("#fit");
  await page.mouse.click(...(await point(24, 9.5)));
  await settled();
  const fields = await page.locator("#properties label").evaluateAll((labels) => labels.map((label) => label.dataset.field));
  const name = fields.includes("name") ? "name" : fields[0];
  const input = page.locator(`#properties [data-field="${name}"] input`);
  const was_value = await input.inputValue();
  // Another instance's name: names are each their own.
  await input.fill("inc");
  await input.press("Enter");
  await settled();
  const error = page.locator(`#properties [data-field="${name}"] .field-error`);
  expect("refused: the reason under the field", await error.count(), 1);
  expect("and the field shows what is so", await input.inputValue(), was_value);
  expect("marked as not valid", await input.getAttribute("aria-invalid"), "true");
  await input.fill("a_new_name");
  expect("what is typed stays while typing", await input.inputValue(), "a_new_name");
  await input.press("Enter");
  await settled();
  expect("a value taken: the reason goes", [await error.count(), await input.inputValue()], [0, "a_new_name"]);

  // ---- 9: the File menu from the keyboard ----
  await sheetFocus();
  await page.keyboard.press("Alt+f");
  await until(() => document.querySelector("#files")?.checkVisibility(), "Alt+F: the menu open");
  expect("the menu button says it is open", await page.getAttribute("#file-menu", "aria-expanded"), "true");
  expect("the first item has the focus", await page.evaluate(() => document.activeElement?.id), "new");
  await page.keyboard.press("ArrowDown");
  const second = await page.evaluate(() => document.activeElement?.id);
  expect("Down: the next item", second !== "new" && second !== "", true);
  await page.keyboard.press("Escape");
  expect("Escape: closed, the focus back on its button", [await page.isVisible("#files"), await page.evaluate(() => document.activeElement?.id)], [false, "file-menu"]);
  expect("the shortcut written beside Save", await page.textContent("#save kbd"), "Ctrl+S");

  // ---- 12, 15: toggles say they are on; the focus is seen ----
  expect("Simulate off", await page.getAttribute("#sim-toggle", "aria-pressed"), "false");
  await page.click("#sim-toggle");
  expect("Simulate on", await page.getAttribute("#sim-toggle", "aria-pressed"), "true");
  await page.click("#sim-toggle");
  await page.focus("#undo");
  await page.keyboard.press("Tab");
  const ring = await page.evaluate(() => {
    const element = document.activeElement;
    return element ? parseFloat(getComputedStyle(element).outlineWidth) : 0;
  });
  expect("the focused control has a ring", ring >= 2, true);
  const placeholder = await page.evaluate(() => getComputedStyle(document.querySelector("#palette-search"), "::placeholder").color);
  expect("placeholders light enough to read", placeholder, "rgb(139, 148, 158)");

  // ---- 13: make top; 16: ? for the keys ----
  const notTop = await page.locator('#modules [data-act="top"]').allTextContents();
  expect("the button to make a module the top says so", notTop.every((text) => text === "make top"), true);
  await sheetFocus();
  await page.keyboard.press("?");
  expect("?: the keys open", await page.getAttribute("#keys", "open"), "");
  expect("the keys name the box", (await page.textContent("#keys")).includes("right to left what it touches"), true);
  await page.keyboard.press("?");
  expect("?: closed again", await page.getAttribute("#keys", "open"), null);

  // ---- 11, 18: sidebars and dividers, by pointer and by key ----
  const widthOf = (selector) => page.evaluate((selector) => Math.round(document.querySelector(selector).getBoundingClientRect().width), selector);
  const leftWas = await widthOf("#left");
  const canvasWas = await widthOf("#schematic");
  const divider = await page.locator("#left-divider").boundingBox();
  await page.mouse.move(divider.x + divider.width / 2, divider.y + 200);
  await page.mouse.down();
  await page.mouse.move(divider.x + divider.width / 2 + 60, divider.y + 200, { steps: 4 });
  await page.mouse.up();
  await settled();
  expect("the left divider dragged: the sidebar 60 wider, the sheet 60 narrower", [(await widthOf("#left")) - leftWas, canvasWas - (await widthOf("#schematic"))], [60, 60]);
  expect("its width remembered", await page.evaluate(() => localStorage.getItem("creda-left-width")), String(leftWas + 60));
  await page.focus("#left-divider");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await settled();
  expect("by the keys: 32 narrower", (await widthOf("#left")) - leftWas, 28);
  expect("it says its size", await page.getAttribute("#left-divider", "aria-valuenow"), String(leftWas + 28));
  await page.dblclick("#left-divider");
  await settled();
  expect("a double click folds the sidebar away", [await page.isVisible("#left"), await page.getAttribute("#left-divider", "data-folded")], [false, "yes"]);
  await page.focus("#left-divider");
  await page.keyboard.press("Enter");
  await settled();
  expect("Enter brings it back, as wide as it was", [await page.isVisible("#left"), await widthOf("#left")], [true, leftWas + 28]);
  await page.focus("#right-divider");
  await page.keyboard.press("Home");
  await settled();
  expect("Home: the right sidebar at its least", await widthOf("#right"), 200);
  await page.evaluate(() => {
    localStorage.removeItem("creda-left-width");
    localStorage.removeItem("creda-right-width");
  });

  // ---- 10: the simulation's controls on a bar; 14: the waveform ----
  // The counter afresh: the gates put down above are not connected.
  await page.goto(`${url}?project=counter`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.click("#sim-toggle");
  await until(() => document.querySelector("#sim-bar #sim-run") !== null, "the run controls on their bar");
  expect("the bar is a toolbar, under the sheet, over the waveform", [await page.getAttribute("#sim-bar", "role"), await page.evaluate(() => document.querySelector("#sim-bar").getBoundingClientRect().top >= document.querySelector("#schematic").getBoundingClientRect().bottom - 1 && document.querySelector("#sim-bar").getBoundingClientRect().bottom <= document.querySelector("#waveform").getBoundingClientRect().top)], ["toolbar", true]);
  expect("and not in the sidebar", await page.locator("#right #sim-run, #right #sim-reset").count(), 0);
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  for (const name of ["clk", "en", "rst", "q", "wrap"]) {
    await page.mouse.click(...(await point(...{ clk: [2, 10], en: [2, 12], rst: [2, 14], q: [40, 8], wrap: [40, 16] }[name])));
    await sheetFocus();
    await page.keyboard.press("p");
  }
  await page.fill("#sim-many", "20");
  await page.click("#sim-n");
  await until(() => document.querySelector("#sim-bar-time")?.textContent === "time C8", "twenty cycles run"); // 200 in hex
  const waveStatus = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const rows = (await waveStatus()).rows.map((row) => row.name);
  expect("five rows", rows.length, 5);
  // The waveform made short: its rows scroll.
  await page.focus("#wave-divider");
  await page.keyboard.press("Home");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  await page.mouse.move(waveBox.x + 40, waveBox.y + waveBox.height - 10);
  await page.mouse.wheel(0, 100);
  await until(() => JSON.parse(document.querySelector("#waveform").dataset.status).scroll > 0, "the rows scrolled by the wheel over their names");
  await page.fill("#wave-find", "WR");
  await page.press("#wave-find", "Enter");
  await until(() => JSON.parse(document.querySelector("#waveform").dataset.status).selected !== null, "found");
  const found = await waveStatus();
  expect("found by part of its name, in any case, and selected", found.rows.find((row) => row.probe === found.selected)?.name, "wrap");
  // A cursor and a marker: zoomed to the time between them.
  expect("no span yet", await page.isDisabled("#wave-span"), true);
  await page.mouse.click(waveBox.x + 300, waveBox.y + 30);
  await page.keyboard.down("Shift");
  await page.mouse.click(waveBox.x + 500, waveBox.y + 30);
  await page.keyboard.up("Shift");
  await settled();
  const marked = await waveStatus();
  expect("a cursor and a marker", [marked.cursor !== null, marked.marker !== null], [true, true]);
  await page.keyboard.press("z");
  await settled();
  const zoomed = await waveStatus();
  const shown = (waveBox.width - 130) / zoomed.scale;
  const [low, high] = [Math.min(marked.cursor, marked.marker), Math.max(marked.cursor, marked.marker)];
  expect("Z: the span from the marker to the cursor, all of it and little more", [zoomed.from <= low, zoomed.from + shown >= high, shown < (high - low) * 1.1], [true, true, true]);
  await page.click("#sim-toggle");

  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  await server.httpServer.close();
}

if (failures.length > 0) {
  console.log(`ui: ${failures.length} failed`);
  for (const failure of failures) console.log(`  ${failure}`);
  process.exit(1);
}
console.log("ui: boxes, Ctrl+A, arrows, a block picked with a click, trackpad and wheel, Space to move, Fit, Escape for panels, refusals by their fields, the File menu by keys, toggles and focus that show, and ? for the keys");
