// Opens the built application in a headless browser and checks that the
// page loads, that it is cross-origin isolated, that Rust has drawn the
// sample schematic on the canvas, that the wheel, a drag and the fit
// button move the view as they should, to the pixel, and that the
// pointer and keys edit the schematic. Then the shell: a new project
// of two blocks is drawn, saved to a folder, opened again after the page
// is loaded afresh, and found the same; and the same through a zip.
//
//   node tests/smoke.mjs [screenshot.png]      after `npm run build`
//
// The browser is the system's headless Chromium, or CHROMIUM if set.

import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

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
const close = (what, got, wanted) => {
  if (!(Math.abs(got - wanted) < 1e-6)) {
    failures.push(`${what}: got ${got}, expected ${wanted}`);
  }
};

// The colors of crates/creda_web/src/canvas.rs.
const BACKGROUND = [0x10, 0x14, 0x18];
const BODY = [0x18, 0x21, 0x2b];
const BUS = [0x58, 0xa6, 0xff];
const WIRE = [0x3f, 0xb9, 0x50];
const SELECTED = [0xf0, 0xb7, 0x2f];

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const address = server.httpServer.address();
const url = `http://127.0.0.1:${address.port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  // A headless browser has no dialog to choose a folder in. The page is
  // given a real folder all the same, of the browser's own private file
  // system, by the one function that would have shown the dialog.
  await page.addInitScript(() => {
    window.showDirectoryPicker = async () => (await navigator.storage.getDirectory()).getDirectoryHandle("picked", { create: true });
  });
  const dialogs = [];
  page.on("dialog", (dialog) => {
    dialogs.push(dialog.message());
    void dialog.accept();
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));

  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });

  expect("cross-origin isolated", await page.evaluate(() => globalThis.crossOriginIsolated), true);
  expect("version shown", /^\d+\.\d+\.\d+$/.test(await page.textContent("#version")), true);

  // The view, as the page reports it, and the canvas pixel a sheet point
  // is drawn on.
  const view = () =>
    page.evaluate(() => {
      const { zoom, originX, originY, items } = document.querySelector("#schematic").dataset;
      return { zoom: Number(zoom), x: Number(originX), y: Number(originY), items: Number(items) };
    });
  const pixel = async (sheetX, sheetY) => {
    const { zoom, x, y } = await view();
    return page.evaluate(
      ([px, py]) => {
        const canvas = document.querySelector("#schematic");
        if (px < 0 || py < 0 || px >= canvas.width || py >= canvas.height) {
          return "off the canvas";
        }
        return Array.from(canvas.getContext("2d").getImageData(px, py, 1, 1).data.slice(0, 3));
      },
      [Math.floor((sheetX - x) * zoom), Math.floor((sheetY - y) * zoom)],
    );
  };
  // Places on the counter of tests/projects: inside the register, on
  // the bus from its output, on the clock wire, and on nothing.
  const looksRight = async (when) => {
    expect(`${when}: inside the register`, await pixel(24, 9.5), BODY);
    expect(`${when}: on the bus q`, await pixel(33.5, 8), BUS);
    expect(`${when}: on the wire clk`, await pixel(10.5, 10), WIRE);
    expect(`${when}: on nothing`, await pixel(33.5, 12.5), BACKGROUND);
  };
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

  const box = await page.locator("#schematic").boundingBox();
  // Between the two side panels, on whole pixels.
  expect("where the canvas is", [box.x, box.y, box.width, box.height], [200, 40, 820, 652]);
  const fitted = await view();
  // The grid, 21 wire segments, a junction, and for 4 instances and 5
  // ports their bodies, names, kinds, 11 pins and pin names, and lines, and
  // the value of the constant.
  expect("items drawn when fitted", fitted.items, 68);
  await looksRight("fitted");
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // The wheel zooms about the pointer: the sheet point under it stays.
  // The pointer is put over the register, so that it stays in view.
  const at = { x: Math.round((24 - fitted.x) * fitted.zoom), y: Math.round((9.5 - fitted.y) * fitted.zoom) };
  const under = { x: fitted.x + at.x / fitted.zoom, y: fitted.y + at.y / fitted.zoom };
  await page.mouse.move(box.x + at.x, box.y + at.y);
  await page.mouse.wheel(0, -150);
  await settled();
  const zoomed = await view();
  close("zoom after the wheel", zoomed.zoom, fitted.zoom * Math.exp(0.3));
  close("the point under the pointer, x", zoomed.x + at.x / zoomed.zoom, under.x);
  close("the point under the pointer, y", zoomed.y + at.y / zoomed.zoom, under.y);
  await looksRight("zoomed in");
  if (screenshot) {
    await page.screenshot({ path: screenshot.replace(/\.png$/, "-zoomed.png") });
  }

  // A drag that starts on nothing moves the sheet with the pointer.
  await page.mouse.move(box.x + (33.5 - zoomed.x) * zoomed.zoom, box.y + (12.5 - zoomed.y) * zoomed.zoom);
  at.x = (33.5 - zoomed.x) * zoomed.zoom;
  at.y = (12.5 - zoomed.y) * zoomed.zoom;
  await page.mouse.down();
  await page.mouse.move(box.x + at.x + 90, box.y + at.y - 40, { steps: 5 });
  await page.mouse.up();
  await settled();
  const dragged = await view();
  close("zoom after the drag", dragged.zoom, zoomed.zoom);
  close("origin after the drag, x", dragged.x, zoomed.x - 90 / zoomed.zoom);
  close("origin after the drag, y", dragged.y, zoomed.y + 40 / zoomed.zoom);
  await looksRight("dragged");

  // Far out, text and pins are left out; the fit button brings it back.
  await page.mouse.wheel(0, 2500);
  await settled();
  const far = await view();
  expect("zoomed far out", far.zoom < 1 && far.items < fitted.items, true);
  await page.click("#fit");
  await settled();
  expect("after the fit button", await view(), fitted);
  await looksRight("fitted again");

  // Editing. The pointer goes to places on the sheet.
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const point = async (sheetX, sheetY) => {
    const { zoom, x, y } = await view();
    return [box.x + (sheetX - x) * zoom, box.y + (sheetY - y) * zoom];
  };
  const press = async (sheetX, sheetY) => {
    await page.mouse.click(...(await point(sheetX, sheetY)));
    await settled();
  };
  const started = await status();
  expect("at the start", [started.tool, started.instances, started.wires, started.canUndo], ["select", 4, 9, false]);

  // Select the register and delete it; Ctrl+Z brings it back.
  await press(24, 9.5);
  expect("the register is selected", (await status()).selection, ["u_reg"]);
  await page.keyboard.press("Delete");
  await settled();
  expect("after Delete", [(await status()).instances, (await status()).canUndo], [3, true]);
  expect("where the register was", await pixel(24, 9.5), BACKGROUND);
  await page.keyboard.press("Control+z");
  await settled();
  expect("after Ctrl+Z", [(await status()).instances, (await status()).canRedo], [4, true]);
  await looksRight("undone");

  // Drag a segment of the wire to `wrap` two down: the wire keeps its
  // ends and goes round.
  await page.mouse.move(...(await point(37, 16)));
  await page.mouse.down();
  await page.mouse.move(...(await point(37, 17)), { steps: 3 });
  await page.mouse.move(...(await point(37, 18)), { steps: 3 });
  await page.mouse.up();
  await settled();
  expect("after dragging a segment", [(await status()).selection, (await status()).message], [["w_wrap"], null]);
  // The wire is selected, and drawn so.
  expect("where the segment is now", await pixel(37.5, 18), SELECTED);
  expect("where it was", await pixel(37.5, 16), BACKGROUND);
  await page.keyboard.press("Control+z");
  await settled();
  expect("the segment back", await pixel(37.5, 16), SELECTED);
  expect("and gone from where it went", await pixel(37.5, 18), BACKGROUND);

  // Place an inverter from the palette.
  await page.click('#palette [data-tool="not"]');
  await press(30, 20);
  // It is put down once, and is then what is selected.
  expect("after placing", [(await status()).tool, (await status()).instances, (await status()).selection.length], ["select", 5, 1]);
  expect("the panel is about it", await page.textContent("#properties h2"), "instance not1");
  expect("inside the inverter", await pixel(30, 20.4), BODY);

  // Draw a wire from its output into the open, with W and a drag.
  await page.keyboard.press("w");
  await page.mouse.move(...(await point(32.2, 20.1)));
  await settled();
  expect("the pin under the pointer", (await status()).hover, "not1.Y");
  await page.mouse.down();
  await page.mouse.move(...(await point(34, 20)), { steps: 3 });
  await page.mouse.move(...(await point(36, 20)), { steps: 3 });
  await page.mouse.up();
  await settled();
  const wired = await status();
  expect("after wiring", [wired.tool, wired.wires, wired.nets, wired.message], ["wire", 10, 3, null]);
  expect("on the new wire", await pixel(34.5, 20), WIRE);

  // A wire from nothing to nothing is refused, and the page says why.
  await page.mouse.move(...(await point(34, 22.5)));
  await page.mouse.down();
  await page.mouse.move(...(await point(37, 22.5)), { steps: 3 });
  await page.mouse.up();
  await settled();
  expect("a refusal is shown", await page.textContent("#hint"), "a wire must start or end on a pin or on another wire");
  expect("and nothing was added", (await status()).wires, 10);
  if (screenshot) {
    await page.screenshot({ path: screenshot.replace(/\.png$/, "-edited.png") });
  }

  // Undo both from the toolbar.
  await page.click("#undo");
  await page.click("#undo");
  await settled();
  expect("after undoing both", [(await status()).instances, (await status()).wires, (await status()).canUndo], [4, 9, false]);

  const hintIs = async (what, wanted) => {
    await page.waitForFunction((text) => document.querySelector("#hint").textContent === text, wanted, { timeout: 5000 }).catch(() => {});
    expect(what, await page.textContent("#hint"), wanted);
  };

  const texts = (selector) => page.locator(selector).allTextContents();

  // ---- Simulating ----

  // The colors of one bit wires while simulating, from canvas.rs.
  const ONE = [0x56, 0xd3, 0x64];
  const ZERO = [0x1f, 0x6f, 0x37];
  const UNKNOWN = [0xf8, 0x51, 0x49];
  const simTime = async () => Number(await page.getAttribute("#sim", "data-time"));
  const output = async (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const timeIs = (time) => page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});

  // The counter as drawn, in the worker. Nothing has been clocked, so
  // the register holds what it powered up with: unknown.
  await page.click('#tools [data-tool="select"]');
  await page.click("#sim-toggle");
  await timeIs(0);
  await settled();
  expect("at the start", [await simTime(), await output("q"), await output("wrap")], [0, "xx", "x"]);
  expect("the inputs, all zero", await texts("#sim [data-input] button"), ["0", "0", "0"]);
  expect("the wire en carries 0", await pixel(10.5, 12), ZERO);
  expect("the wire wrap is unknown", await pixel(37.5, 16), UNKNOWN);
  expect("a bus keeps its color", await pixel(33.5, 8), BUS);
  if (screenshot) {
    await page.screenshot({ path: screenshot.replace(/\.png$/, "-simulating.png") });
  }

  // A press on the port `en`, on the sheet: it turns over, and the wire
  // shows it. No clock runs; time moves on one unit for the change.
  await press(1.2, 12);
  await timeIs(1);
  await settled();
  expect("en pressed on the sheet", [await simTime(), await texts('#sim [data-input="en"] button')], [1, ["1"]]);
  expect("the wire en carries 1", await pixel(10.5, 12), ONE);
  // And `rst` from the panel.
  await page.click('#sim [data-input="rst"] button');
  await timeIs(2);
  await settled();
  expect("the wire rst carries 1", await pixel(10.5, 14), ONE);
  const lag = Number(await page.getAttribute("#sim", "data-lag"));
  expect("from the press to the frame that shows it, under 50 ms", lag > 0 && lag < 50, true);
  console.log(`simulating: an input changed is on the sheet ${lag.toFixed(1)} ms later`);

  // An edit to the drawing alone leaves the simulation as it is: a wire
  // removed is still a connection.
  await press(10, 8);
  await page.keyboard.press("Delete");
  await settled();
  await settled();
  expect("a wire gone, the run goes on", [(await status()).wires, await simTime()], [8, 2]);
  await page.keyboard.press("Control+z");
  await settled();
  // An edit to the circuit starts it again, with the inputs as they
  // were: an inverter put down, with nothing on its input, is not a
  // circuit, and the panel says why; taken back, it runs from zero.
  await page.click('#palette [data-tool="not"]');
  await press(30, 22);
  await page.waitForSelector("#sim-error", { timeout: 5000 }).catch(() => {});
  expect("not a circuit, said in the panel", await texts("#sim-error"), ["module `counter`: instance `not1`: input pin `A` is not connected"]);
  expect("and no values are on the sheet", await pixel(10.5, 12), WIRE);
  await page.keyboard.press("Control+z");
  await timeIs(0);
  await settled();
  expect("a circuit again: from time zero, inputs kept", [await simTime(), await texts("#sim [data-input] button"), await texts("#sim-error")], [0, ["0", "1", "1"], []]);
  expect("and the values are back", await pixel(10.5, 12), ONE);

  // Simulate off: the sheet is as it was.
  await page.click("#sim-toggle");
  await settled();
  expect("the panel is gone", await page.locator("#sim").count(), 0);
  await looksRight("simulation off");
  expect("the counter is as it was", [(await status()).instances, (await status()).wires], [4, 9]);
  // The edits made and undone leave redo; clear it so that what follows
  // starts as before.
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });

  // ---- The shell ----

  const onDisk = (path) =>
    page.evaluate(async (path) => {
      const parts = path.split("/");
      const name = parts.pop();
      try {
        let at = await (await navigator.storage.getDirectory()).getDirectoryHandle("picked");
        for (const part of parts) {
          at = await at.getDirectoryHandle(part);
        }
        return await (await (await at.getFileHandle(name)).getFile()).text();
      } catch {
        return null;
      }
    }, path);
  const palette = async (name) => {
    await page.click(`#palette [data-tool="${name}"]`);
  };
  const isDirty = () => page.getAttribute("#project-name", "data-dirty");

  // The sample, as it was opened, has nothing to save and nothing wrong.
  expect("the sample is as saved", await isDirty(), "false");
  expect("the sample has no problems", await texts("#problems li"), ["nothing unfinished or wrong"]);
  expect("the module list", await texts("#modules li .name"), ["counter"]);
  expect("the palette has the ports and blocks", (await texts("#palette button")).slice(0, 4), ["input", "output", "const", "not"]);

  // The properties of the register, one of them changed by typing.
  await page.click('#tools [data-tool="select"]');
  await press(24, 9.5);
  expect("the panel is about the register", await page.textContent("#properties h2"), "instance count");
  expect("its block and a connection", await texts("#properties output"), ["reg", "clk", "next", "en", "rst", "q"]);
  const name = page.locator('#properties [data-field="name"] input');
  await name.fill("state");
  await name.press("Enter");
  await settled();
  expect("renamed", await page.textContent("#properties h2"), "instance state");
  expect("and the project has something to save", await isDirty(), "true");
  // A name already taken is refused, and the field shows what is so.
  await name.fill("inc");
  await name.press("Enter");
  await settled();
  expect("a refusal from the panel", await page.textContent("#hint"), "the instance name `inc` is used more than once");
  expect("the field is as it was", await name.inputValue(), "state");
  // A letter typed in a field is text, not a tool.
  await name.focus();
  await page.keyboard.press("w");
  expect("typing does not change the tool", (await status()).tool, "select");
  await name.fill("state");
  await name.blur();
  await page.keyboard.press("Control+z");
  await settled();
  expect("the rename undone", [await page.textContent("#properties h2"), await isDirty()], ["instance count", "false"]);

  // A problem: the wire between the constant and the adder removed. A
  // press on the problem brings the place to the middle.
  await press(10, 8);
  await page.keyboard.press("Delete");
  await settled();
  expect("the problem is listed", await texts("#problems li"), ["`one` is not drawn between inc.B and step.Y"]);
  await page.click("#problems li");
  await settled();
  const shown = await view();
  const middle = [(shown.x + box.width / 2 / shown.zoom), (shown.y + box.height / 2 / shown.zoom)];
  expect("the place is in the middle", [[8, 12].includes(Math.round(middle[0])), Math.round(middle[1])], [true, 8]);
  await page.keyboard.press("Control+z");
  await page.click("#fit");
  await settled();

  // A double click on a wire adds a point to it, which is drawn.
  await press(33.5, 8);
  const before = (await view()).items;
  await page.mouse.dblclick(...(await point(33.5, 8)));
  await settled();
  // One more point to show, and one more segment, drawn once as a wire
  // and once as selected.
  expect("a point added by a double click", [(await view()).items, (await status()).canUndo], [before + 3, true]);
  await page.keyboard.press("Control+z");
  await settled();
  expect("back to the sample", await isDirty(), "false");

  // A new project, named, of two inverters between an input and an
  // output.
  await page.click("#new");
  await settled();
  expect("nothing to discard, so nothing asked", dialogs, []);
  expect("a new project", [(await status()).module, (await status()).instances, await page.inputValue("#project-name")], ["main", 0, "untitled"]);
  await page.fill("#project-name", "pair");
  await page.press("#project-name", "Enter");
  // With Shift the tool stays for a second; the right button, pressed
  // and let go, gives up a tool and puts nothing down.
  await palette("not");
  await page.keyboard.down("Shift");
  await press(10, 10);
  await page.keyboard.up("Shift");
  expect("with Shift, ready for another", [(await status()).tool, (await status()).instances], ["not", 1]);
  await press(20, 10);
  expect("without, the tool is given up", [(await status()).tool, (await status()).instances], ["select", 2]);
  await palette("and");
  await page.mouse.click(...(await point(30, 20)), { button: "right" });
  await settled();
  expect("the right button gives up the tool", [(await status()).tool, (await status()).instances], ["select", 2]);
  await palette("port:in");
  await press(4, 10);
  await palette("port:out");
  await press(26, 10);
  await page.click('#tools [data-tool="wire"]');
  for (const [from, to] of [[4, 8], [12, 18], [22, 26]]) {
    await press(from, 10);
    await press(to, 10);
  }
  const drawnPair = await status();
  expect("two blocks, wired", [drawnPair.instances, drawnPair.wires, drawnPair.nets, drawnPair.message], [2, 3, 1, null]);
  expect("it is a circuit, all drawn", await texts("#problems li"), ["nothing unfinished or wrong"]);
  expect("on the wire between them", await pixel(15.5, 10), WIRE);
  if (screenshot) {
    await page.screenshot({ path: screenshot.replace(/\.png$/, "-pair.png") });
  }

  // Saved to a folder: every file of it, the first time.
  expect("nothing on disk yet", await onDisk("creda.toml"), null);
  await page.click("#save");
  await hintIs("the save is reported", "saved to the folder picked: creda.toml, modules/main.ron");
  expect("creda.toml on disk", await onDisk("creda.toml"), 'name = "pair"\ntop = "main"\nformat = 1\n');
  const saved = await onDisk("modules/main.ron");
  expect("the module on disk", [saved?.startsWith('Module(\n  name: "main",\n'), saved?.match(/Inst\(/g)?.length, saved?.match(/Wire\(/g)?.length], [true, 2, 3]);
  expect("nothing left to save", await isDirty(), "false");

  // The page loaded afresh shows the sample, and offers the folder.
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  expect("afresh, the sample", (await status()).module, "counter");
  await page.waitForSelector("#reopen", { timeout: 5000 });
  expect("the folder is offered", await page.textContent("#reopen"), "Reopen picked");
  await page.click("#reopen");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#schematic").dataset.status).module === "main", null, { timeout: 5000 });
  await settled();
  const reopened = await status();
  expect("the same design", [reopened.instances, reopened.wires, reopened.nets, await page.inputValue("#project-name")], [2, 3, 1, "pair"]);
  // Not dirty: what would be written now is what is on disk, byte for
  // byte.
  expect("the same files", await isDirty(), "false");
  expect("drawn as it was", [await pixel(15.5, 10), await pixel(10, 10.4)], [WIRE, BODY]);

  // A change and Ctrl+S: only the file that changed is written.
  await press(10, 10.4);
  await page.locator('#properties [data-field="name"] input').fill("first");
  await page.locator('#properties [data-field="name"] input').press("Enter");
  await settled();
  await page.keyboard.press("Control+s");
  await hintIs("one file saved", "saved to the folder picked: modules/main.ron");
  expect("the change is on disk", (await onDisk("modules/main.ron")).includes('name: "first", of: "not"'), true);

  // A second module, which the first can then be drawn from; one that
  // is used cannot be removed, one that is not can.
  await page.fill("#new-module", "inner");
  await page.click("#add-module");
  await settled();
  expect("the new module is shown", [(await status()).module, await texts("#modules li .name")], ["inner", ["inner", "main"]]);
  expect("the other module is in its palette", await texts('#palette [data-tool="main"]'), ["main"]);
  await page.fill("#new-module", "not");
  await page.click("#add-module");
  await hintIs("a module may not take a block's name", "`not` is a block of the library");
  await page.click('#modules [data-module="main"] .name');
  await settled();
  await palette("inner");
  await press(10, 16);
  expect("an instance of the module", [(await status()).module, (await status()).instances], ["main", 3]);
  await page.hover('#modules [data-module="inner"]');
  await page.click('#modules [data-module="inner"] [data-act="remove"]');
  await hintIs("a module in use stays", "`inner` is used in `main`");
  await page.keyboard.press("Control+z");
  await settled();
  await page.hover('#modules [data-module="inner"]');
  await page.click('#modules [data-module="inner"] [data-act="remove"]');
  await settled();
  expect("removed once unused", await texts("#modules li .name"), ["main"]);
  expect("back as saved", await isDirty(), "false");

  // The same project through a zip: downloaded, then opened over a new
  // project.
  const folder = await mkdtemp(join(tmpdir(), "creda-smoke-"));
  try {
    const [download] = await Promise.all([page.waitForEvent("download"), page.click("#save-zip")]);
    expect("the name of the zip", download.suggestedFilename(), "pair.zip");
    const zip = join(folder, "pair.zip");
    await download.saveAs(zip);
    await page.click("#new");
    await settled();
    expect("a new project again", [(await status()).instances, await page.inputValue("#project-name")], [0, "untitled"]);
    await page.setInputFiles("#zip-input", zip);
    await page.waitForFunction(() => JSON.parse(document.querySelector("#schematic").dataset.status).instances === 2, null, { timeout: 5000 });
    await settled();
    expect("the same design from the zip", [(await status()).wires, await page.inputValue("#project-name"), await isDirty()], [3, "pair", "false"]);
    await press(10, 10.4);
    expect("with the change made before it", await page.textContent("#properties h2"), "instance first");
    // What is not a project is refused in words.
    await page.setInputFiles("#zip-input", { name: "junk.zip", mimeType: "application/zip", buffer: Buffer.from("not a zip at all") });
    await hintIs("a file that is not a zip", "this is not a zip file");
    expect("and the project stays", (await status()).instances, 2);
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
  expect("no questions were asked", dialogs, []);

  // Another project saved to the folder that holds the first: asked
  // about, and then the first's files are replaced, none left behind.
  await page.click("#open");
  await hintIs("opened by the button", "opened pair from the folder picked");
  await page.fill("#new-module", "extra");
  await page.click("#add-module");
  await settled();
  await page.keyboard.press("Control+s");
  await hintIs("a module is a new file", "saved to the folder picked: modules/extra.ron");
  await page.click("#new");
  await palette("and");
  await press(10, 10);
  await page.keyboard.press("Control+s");
  await hintIs("the folder is written whole", "saved to the folder picked: creda.toml, modules/main.ron, modules/extra.ron removed");
  expect("after being asked", dialogs, ["The folder picked already holds a project. Replace it with untitled?"]);
  expect("the files of the new project", [(await onDisk("creda.toml")).split("\n")[0], (await onDisk("modules/main.ron")).includes('of: "and"'), await onDisk("modules/extra.ron")], ['name = "untitled"', true, null]);

  expect("errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`smoke test failed:\n  ${failures.join("\n  ")}`);
  process.exit(1);
}
console.log(`smoke test passed: ${url} loads, is cross-origin isolated, draws the schematic from Rust, pans, zooms and fits, edits, and saves and reopens a project through a folder and a zip`);
