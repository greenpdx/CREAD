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
  // Leaving with something unsaved is asked about by the browser, in its
  // own words; those are counted apart.
  let leavings = 0;
  page.on("dialog", (dialog) => {
    if (dialog.type() === "beforeunload") {
      leavings += 1;
    } else {
      dialogs.push(dialog.message());
    }
    void dialog.accept();
  });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));

  await page.goto(`${url}?project=counter`);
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
  // The adder's carry in and out are four of them: two pins, two names.
  expect("items drawn when fitted", fitted.items, 72);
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

  // A drag with the middle button moves the sheet with the pointer.
  await page.mouse.move(box.x + (33.5 - zoomed.x) * zoomed.zoom, box.y + (12.5 - zoomed.y) * zoomed.zoom);
  at.x = (33.5 - zoomed.x) * zoomed.zoom;
  at.y = (12.5 - zoomed.y) * zoomed.zoom;
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(box.x + at.x + 90, box.y + at.y - 40, { steps: 5 });
  await page.mouse.up({ button: "middle" });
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
  let carried = null;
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
  const press = async (sheetX, sheetY) => {
    await click(...(await point(sheetX, sheetY)));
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
  carried = "not";
  await press(30, 20);
  // It is put down once, and is then what is selected.
  expect("after placing", [(await status()).tool, (await status()).instances, (await status()).selection.length], ["select", 5, 1]);
  expect("the panel is about it", await page.textContent("#properties h2"), "instance not_0");
  expect("inside the inverter", await pixel(30, 20.4), BODY);

  // Draw a wire from its output into the open, with W and a drag.
  await page.keyboard.press("w");
  await page.mouse.move(...(await point(32.2, 20.1)));
  await settled();
  expect("the pin under the pointer", (await status()).hover, "not_0.Y");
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

  const isDirty = () => page.getAttribute("#project-name", "data-dirty");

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
  // The waveform takes the foot of the sheet; everything is brought
  // back into what is left.
  await page.click("#fit");
  await settled();
  expect("at the start", [await simTime(), await output("q"), await output("wrap")], [0, "xx", "x"]);
  expect("the inputs, all zero", await texts('#sim [data-input] [data-act="value"]'), ["0", "0", "0"]);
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
  expect("en pressed on the sheet", [await simTime(), await texts('#sim [data-input="en"] [data-act="value"]')], [1, ["1"]]);
  expect("the wire en carries 1", await pixel(10.5, 12), ONE);
  // And `rst` from the panel.
  await page.click('#sim [data-input="rst"] [data-act="value"]');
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
  carried = "not";
  await press(30, 22);
  await page.waitForSelector("#sim-error", { timeout: 5000 }).catch(() => {});
  // The error moves the page, so the canvas is sized again and blank
  // until its next frame: read it once that frame is drawn.
  await settled();
  expect("not a circuit, said in the panel", await texts("#sim-error"), ["module `counter`: instance `not_0`: input pin `A` is not connected"]);
  expect("and no values are on the sheet", await pixel(10.5, 12), WIRE);
  await page.keyboard.press("Control+z");
  await timeIs(0);
  await settled();
  expect("a circuit again: from time zero, inputs kept", [await simTime(), await texts('#sim [data-input] [data-act="value"]'), await texts("#sim-error")], [0, ["0", "1", "1"], []]);
  expect("and the values are back", await pixel(10.5, 12), ONE);

  // ---- A clock ----

  const q = () => output("q");
  const when = async (time) => {
    await timeIs(time);
    await settled();
    return [await simTime(), await q()];
  };
  expect("no clock yet, nothing to step", [await page.isDisabled("#sim-edge"), await page.isDisabled("#sim-run"), await texts("#sim-controls .note")], [true, true, ["make an input a clock to step or run"]]);
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  expect("clk is a clock of period 10", [await page.inputValue('#sim [data-input="clk"] [data-act="period"]'), await page.isDisabled("#sim-edge")], ["10", false]);
  // rst is 1 from before: a cycle clears the register. Then rst is let
  // go, which with a clock does not move time.
  await page.click("#sim-cycle");
  expect("a cycle under reset", await when(10), [10, "00"]);
  await page.click('#sim [data-input="rst"] [data-act="value"]');
  await page.waitForFunction(() => document.querySelector('#sim [data-input="rst"] [data-act="value"]').textContent === "0", null, { timeout: 5000 }).catch(() => {});
  expect("rst let go, time as it was", await simTime(), 10);
  // An edge up counts and the clock's wire is bright; an edge down does
  // not count.
  await page.click("#sim-edge");
  expect("an edge up", await when(15), [15, "01"]);
  expect("the clock's wire is high", await pixel(10.5, 10), ONE);
  await page.click("#sim-edge");
  expect("an edge down", await when(20), [20, "01"]);
  expect("the clock's wire is low", await pixel(10.5, 10), ZERO);
  await page.click("#sim-cycle");
  expect("a cycle", await when(30), [30, "02"]);
  await page.fill("#sim-many", "5");
  await page.click("#sim-n");
  expect("five cycles", await when(80), [80, "07"]);

  // ---- Probes and the waveform ----

  // The run so far was not watched: there are no probes. Three are put
  // on now, by the key P on a wire of `next`, on the port `q`, and on
  // the clock's wire. A press on the port of a clock does not stop it.
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  const waveBox = await page.locator("#waveform").boundingBox();
  expect("the waveform is under the sheet, on whole pixels", [waveBox.x, waveBox.width, Number.isInteger(waveBox.y), Number.isInteger(waveBox.height)], [200, 820, true, true]);
  expect("no rows yet, and what to do", [(await wave()).rows, await texts("#wave-hint")], [[], ["select a wire or a port and press P to probe it"]]);
  await page.click('#tools [data-tool="select"]');
  for (const [x, y] of [[18, 8], [40.8, 8], [10.5, 10]]) {
    await press(x, y);
    await page.keyboard.press("p");
    await settled();
  }
  await settled();
  const rowNames = async () => (await wave()).rows.map((row) => row.name);
  expect("three rows, in the order they were probed", await rowNames(), ["next", "q", "clk"]);
  expect("the clock still runs", await page.inputValue('#sim [data-input="clk"] [data-act="period"]'), "10");
  expect("probing is an edit to the file, not to the circuit", [await isDirty(), await simTime()], ["true", 80]);

  // The whole run is there, though the probes came after it. A press
  // on the plot puts the cursor at a time, and each row has its value
  // then: at 15 the clock has just risen and the count is 1; at 8, still
  // under reset, the count is 0 and the clock high.
  const waveAt = async (time, row) => {
    const { from, scale } = await wave();
    return [waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 22 * (row + 0.5)];
  };
  const cursorTo = async (time) => {
    await page.mouse.click(...(await waveAt(time, 1)));
    await page.waitForFunction((time) => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0]?.value != null && JSON.parse(document.querySelector("#waveform").dataset.status).cursor === time, time, { timeout: 5000 }).catch(() => {});
    const now = await wave();
    return [now.cursor, now.rows.map((row) => row.value)];
  };
  await page.click("#wave-fit");
  await settled();
  expect("at 15", await cursorTo(15), [15, ["02", "01", "1"]]);
  expect("at 8", await cursorTo(8), [8, ["01", "00", "1"]]);
  expect("the cursor's time is shown", await page.textContent("#wave-cursor"), "cursor 8");
  // And it is drawn: the clock's row is high just after 15 and low just
  // after 20, in the colors the wires have.
  const wavePixel = async (time, row, dy) => {
    const [x, y] = await waveAt(time, row);
    return page.evaluate(([px, py]) => Array.from(document.querySelector("#waveform").getContext("2d").getImageData(px, py, 1, 1).data.slice(0, 3)), [Math.round(x - waveBox.x), Math.round(y - waveBox.y + dy)]);
  };
  expect("the clock's row, high after 15", await wavePixel(17, 2, -7), ONE);
  expect("the clock's row, low after 20", await wavePixel(22, 2, 7), ZERO);
  if (screenshot) {
    await page.screenshot({ path: screenshot.replace(/\.png$/, "-wave.png") });
  }

  // A press on a name selects its row; how its value is written is
  // chosen above the plot, and is kept in the file.
  await page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 22 * 1.5);
  await settled();
  expect("q is selected", [(await wave()).selected !== null, await page.textContent("#wave-selected"), await page.inputValue("#wave-radix")], [true, "q", "hex"]);
  await page.selectOption("#wave-radix", "decimal");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[1].radix === "decimal", null, { timeout: 5000 }).catch(() => {});
  expect("q in decimal", (await wave()).rows[1].radix, "decimal");
  expect("at 45, in decimal and in hex", (await cursorTo(45))[1], ["05", "4", "1"]);

  // The wheel zooms time about the pointer; a drag moves it; Fit shows
  // the whole run again.
  const waveFitted = await wave();
  const [zx, zy] = await waveAt(40, 1);
  await page.mouse.move(zx, zy);
  await page.mouse.wheel(0, -350);
  await settled();
  const zoomedIn = await wave();
  close("the wave zoomed", zoomedIn.scale, waveFitted.scale * Math.exp(0.7));
  // To the pixel the pointer is on, which is a whole one.
  const timeUnder = zoomedIn.from + (zx - waveBox.x - 130) / zoomedIn.scale;
  expect("the time under the pointer stays", Math.abs(timeUnder - 40) < 1 / waveFitted.scale, true);
  await page.mouse.down();
  await page.mouse.move(zx - 60, zy, { steps: 4 });
  await page.mouse.up();
  await settled();
  const panned = await wave();
  close("dragged, time moves with the pointer", panned.from, zoomedIn.from + 60 / zoomedIn.scale);
  expect("a drag is not a press: the cursor stays", panned.cursor, 45);
  await page.click("#wave-fit");
  await settled();
  close("fitted again", (await wave()).scale, waveFitted.scale);

  // A row dragged by its name to the top goes there; the order is the
  // file's. A row removed, by the button or by Delete, is a probe gone;
  // undo brings it back.
  await page.mouse.move(waveBox.x + 40, waveBox.y + 22 + 22 * 2.5);
  await page.mouse.down();
  await page.mouse.move(waveBox.x + 40, waveBox.y + 22 + 22 * 1.2, { steps: 3 });
  await page.mouse.move(waveBox.x + 40, waveBox.y + 22 + 22 * 0.5, { steps: 3 });
  await page.mouse.up();
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0].name === "clk", null, { timeout: 5000 }).catch(() => {});
  expect("clk dragged to the top", await rowNames(), ["clk", "next", "q"]);
  await page.click("#wave-remove");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 2, null, { timeout: 5000 }).catch(() => {});
  expect("clk removed by the button", await rowNames(), ["next", "q"]);
  await page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 22 * 0.5);
  await page.keyboard.press("Delete");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 1, null, { timeout: 5000 }).catch(() => {});
  expect("next removed by Delete, with the wave last pressed on", [await rowNames(), (await status()).instances], [["q"], 4]);
  await page.keyboard.press("Control+z");
  await page.keyboard.press("Control+z");
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 3, null, { timeout: 5000 }).catch(() => {});
  expect("both back", [await rowNames(), await simTime()], [["clk", "next", "q"], 80]);

  // ---- Cross-probing ----

  // The rows are clk, next, q. A press on the name of `next` selects
  // its net on the sheet: its wire is drawn selected there.
  const edgeOfRow = (row) => page.evaluate((y) => Array.from(document.querySelector("#waveform").getContext("2d").getImageData(1, y, 1, 1).data.slice(0, 3)), Math.round(22 + 22 * (row + 0.5)));
  await page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 22 * 1.5);
  await settled();
  await settled();
  expect("a row pressed: its wire is selected on the sheet", [(await status()).selection, await pixel(17.5, 7), await page.textContent("#properties h2")], [["w_next"], SELECTED, "net next"]);
  expect("and its row is marked at the edge", [await edgeOfRow(1), await edgeOfRow(0)], [SELECTED, BACKGROUND]);
  // The row of `q`, a net of three wires and a port: all of them.
  await page.mouse.click(waveBox.x + 40, waveBox.y + 22 + 22 * 2.5);
  await settled();
  await settled();
  expect("a net of several wires is selected whole", [(await status()).selection, await pixel(33.5, 8), await page.textContent("#properties h2")], [["p_q", "w_q", "w_qall", "w_qfb"], SELECTED, "port q"]);

  // The other way: a press on the clock's wire on the sheet marks the
  // row of `clk` in the waveform, by the bar at its edge.
  await press(10.5, 10);
  await page.waitForFunction(() => { const now = JSON.parse(document.querySelector("#waveform").dataset.status); return now.rows[0].probe === now.selected; }, null, { timeout: 5000 }).catch(() => {});
  await settled();
  expect("a wire pressed: its row is selected in the waveform", [await page.textContent("#wave-selected"), await edgeOfRow(0), await edgeOfRow(2)], ["clk", SELECTED, BACKGROUND]);
  // A wire with no probe selects no row; nothing selected, none.
  await press(10.5, 12);
  await settled();
  await settled();
  expect("a wire with no probe: no row", [(await wave()).selected, await edgeOfRow(0)], [null, BACKGROUND]);
  await press(33.5, 12.5);
  await settled();

  // The cursor in the past puts that instant on the sheet. Now, at 80,
  // the clock has just fallen and rst is long let go: both wires dim.
  // At 17 the clock is high; at 8 rst is still held.
  // The cursor was left at 45 above, where the clock is high: that is
  // what the sheet has been showing. Now takes the cursor away.
  expect("the cursor left at 45 is on the sheet", [await pixel(10.5, 10), (await page.textContent("#sim-then")).includes("time 2D")], [ONE, true]); // 45 in hex
  await page.click("#sim-now");
  await settled();
  await settled();
  expect("now: clk and rst low, and the sheet is live", [await pixel(10.5, 10), await pixel(10.5, 14), await texts("#sim-then")], [ZERO, ZERO, []]);
  await cursorTo(17);
  await page.waitForSelector("#sim-then", { timeout: 5000 }).catch(() => {});
  await settled();
  expect("the cursor at 17: the clock's wire is high on the sheet", [await pixel(10.5, 10), await pixel(10.5, 14)], [ONE, ZERO]);
  expect("and the panel says what the sheet shows", (await page.textContent("#sim-then")).trim().replace(/\s+/g, " "), "the sheet shows time 11, where the cursor is Now"); // 17 in hex
  expect("the panel itself is of the present", [await simTime(), await q()], [80, "07"]);
  await cursorTo(8);
  await settled();
  await settled();
  expect("the cursor at 8: rst is held", [await pixel(10.5, 10), await pixel(10.5, 14)], [ONE, ONE]);
  // Stepping on while looking at the past: the run moves, the sheet
  // stays at the cursor.
  await page.click("#sim-cycle");
  expect("a cycle on", await when(90), [90, "08"]);
  expect("the sheet is still at 8", [await pixel(10.5, 14), (await page.textContent("#sim-then")).includes("time 8")], [ONE, true]);
  // Now: the cursor goes, and the sheet is the present again.
  await page.click("#sim-now");
  await settled();
  await settled();
  expect("back to now", [await pixel(10.5, 10), await pixel(10.5, 14), await texts("#sim-then"), (await wave()).cursor], [ZERO, ZERO, [], null]);
  // The cursor put at the very end is the present, not the past.
  await page.click("#wave-fit");
  await settled();
  await cursorTo(90);
  await settled();
  expect("the cursor at the end is now", [await texts("#sim-then"), await pixel(10.5, 10)], [[], ZERO]);
  await page.click("#sim-now").catch(() => {});

  // A bus opened by its mark shows its bits under it.
  const itemsBefore = Number(await page.getAttribute("#waveform", "data-items"));
  await page.mouse.click(waveBox.x + 6, waveBox.y + 22 + 22 * 2.5);
  await settled();
  expect("q opened", [(await wave()).rows[2].open, Number(await page.getAttribute("#waveform", "data-items")) > itemsBefore], [true, true]);
  await page.mouse.click(waveBox.x + 6, waveBox.y + 22 + 22 * 2.5);
  await settled();
  await page.click('#tools [data-tool="select"]');
  await press(33.5, 12.5);

  // Run, flat out, and move the sheet about while it runs: a pointer
  // event before every frame for two seconds. No frame is late, and the
  // run has gone on meanwhile. Run goes 10 cycles a second unless told.
  await page.selectOption("#sim-speed", "0");
  await page.click("#sim-run");
  await page.waitForSelector("#sim-pause", { timeout: 5000 });
  const frames = await page.evaluate(async () => {
    const canvas = document.querySelector("#schematic");
    const box = canvas.getBoundingClientRect();
    const send = (type, x, y) => canvas.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: box.x + x, clientY: box.y + y, pointerId: 1, button: 1 }));
    const frame = () => new Promise((done) => requestAnimationFrame(done));
    const time = () => Number(document.querySelector("#sim").dataset.time);
    const started = time();
    send("pointerdown", 560, 326);
    const intervals = [];
    let last = await frame();
    for (let step = 0; step < 120; step += 1) {
      const angle = (step / 120) * 2 * Math.PI;
      send("pointermove", 410 + 150 * Math.cos(angle), 326 + 150 * Math.sin(angle));
      const now = await frame();
      intervals.push(now - last);
      last = now;
    }
    send("pointerup", 560, 326);
    return { longest: Math.max(...intervals), cycles: (time() - started) / 10, rate: Number(document.querySelector("#sim").dataset.rate) };
  });
  expect("no frame was late while it ran", frames.longest < 25, true);
  expect("and it ran", frames.cycles > 1000 && frames.rate > 1000, true);
  console.log(`running: ${Math.round(frames.rate).toLocaleString("en")} cycles a second in the worker; the longest of 120 frames while panning ${frames.longest.toFixed(1)} ms`);

  // Pause: the time is the worker's, it stays, and the count is what
  // that many cycles make it.
  await page.click("#sim-pause");
  await page.waitForSelector("#sim-run", { timeout: 5000 });
  await settled();
  const paused = await simTime();
  await settled();
  await settled();
  const count = ((paused - 10) / 10) % 256;
  expect("paused: the time stays, on a whole cycle, and q is what it should be", [await simTime(), paused % 10, await q()], [paused, 0, count.toString(16).padStart(2, "0")]);
  await page.click("#fit");

  // An edit to the drawing while it runs: the run goes on.
  await page.selectOption("#sim-speed", "100");
  await page.click("#sim-run");
  await page.waitForSelector("#sim-pause", { timeout: 5000 });
  await press(10, 8);
  await page.keyboard.press("Delete");
  await settled();
  const earlier = await simTime();
  await page.waitForFunction((earlier) => Number(document.querySelector("#sim").dataset.time) >= earlier + 100, earlier, { timeout: 5000 }).catch(() => {});
  expect("a wire gone, still running", [(await status()).wires, await page.getAttribute("#sim", "data-running"), (await simTime()) >= earlier + 100], [8, "true", true]);
  const slow = Number(await page.getAttribute("#sim", "data-rate"));
  expect("at about a hundred cycles a second", slow > 50 && slow < 150, true);
  await page.keyboard.press("Control+z");
  await settled();
  expect("the wire back, still running", [(await status()).wires, await page.getAttribute("#sim", "data-running")], [9, "true"]);
  // An edit to the circuit while it runs: the run ends. Taken back, the
  // simulation is at time zero, not running, the clock still a clock.
  carried = "not";
  await press(30, 22);
  await page.waitForSelector("#sim-error", { timeout: 5000 }).catch(() => {});
  expect("the circuit changed: no run", await page.getAttribute("#sim", "data-running"), "false");
  await page.keyboard.press("Control+z");
  await timeIs(0);
  await settled();
  expect("from zero, not running, the clock and the inputs kept", [await simTime(), await page.getAttribute("#sim", "data-running"), await page.inputValue('#sim [data-input="clk"] [data-act="period"]'), await texts('#sim [data-input] [data-act="value"]')], [0, "false", "10", ["0", "1"]]);

  // Reset, and what registers power up as. As X, with no reset given,
  // the count is never known; as zero it counts from there.
  await page.fill("#sim-many", "3");
  await page.click("#sim-n");
  expect("three cycles from X", await when(30), [30, "xx"]);
  await page.selectOption("#sim-powerup", "zero");
  expect("power up as zero: time zero, the count known", await when(0), [0, "00"]);
  await page.click("#sim-n");
  expect("three cycles from zero", await when(30), [30, "03"]);
  await page.click("#sim-reset");
  expect("reset", await when(0), [0, "00"]);
  // A period that cannot be is refused and put back; the clock stopped
  // is an input at 0 again.
  await page.fill('#sim [data-input="clk"] [data-act="period"]', "7");
  await page.press('#sim [data-input="clk"] [data-act="period"]', "Enter");
  await hintIs("an odd period", "a clock's period is an even number of time units, 2 or more, not 7");
  expect("the period is as it was", await page.inputValue('#sim [data-input="clk"] [data-act="period"]'), "10");
  await page.click('#sim [data-input="clk"] [data-act="clock"]');
  await page.waitForFunction(() => document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  expect("no clock again", [await texts('#sim [data-input="clk"] [data-act="value"]'), await page.isDisabled("#sim-run")], [["0"], true]);

  // Simulate off: the sheet is as it was.
  await page.click("#sim-toggle");
  await settled();
  expect("the panel is gone", await page.locator("#sim").count(), 0);
  await looksRight("simulation off");
  expect("the counter is as it was", [(await status()).instances, (await status()).wires], [4, 9]);
  // The probes are still on, unsaved: leaving is asked about. Loaded
  // afresh, what follows starts as before.
  expect("the probes are unsaved", [await isDirty(), leavings], ["true", 0]);
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  expect("leaving with unsaved probes was asked about", leavings, 1);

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
  const palette = (name) => {
    carried = name;
  };

  // The sample, as it was opened, has nothing to save and nothing wrong.
  expect("the sample is as saved", await isDirty(), "false");
  expect("the sample has no problems", await texts("#problems li"), ["nothing unfinished or wrong"]);
  expect("the module list", await texts("#modules li .name"), ["counter"]);
  expect("the palette has the ports and blocks", (await texts("#palette button")).slice(0, 6).map((text) => text.trim()), ["input", "output", "inout", "const", "not", "buf"]);

  // The properties of the register, one of them changed by typing.
  await page.click('#tools [data-tool="select"]');
  await press(24, 9.5);
  expect("the panel is about the register", await page.textContent("#properties h2"), "instance count");
  // What it is an instance of is fixed. What each pin is on can be
  // changed, and is a field.
  const pinsOn = () => page.evaluate(() => ["CLK", "D", "EN", "RST", "Q"].map((pin) => document.querySelector(`#properties [data-field="pin:${pin}"] input`)?.value));
  expect("its block and its connections", [await texts("#properties output"), await pinsOn()], [["reg"], ["clk", "next", "en", "rst", "q"]]);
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
  await page.click("#file-menu").then(() => page.click("#new"));
  await settled();
  expect("nothing to discard, so nothing asked", dialogs, []);
  expect("a new project", [(await status()).module, (await status()).instances, await page.inputValue("#project-name")], ["main", 0, "untitled"]);
  await page.fill("#project-name", "pair");
  await page.press("#project-name", "Enter");
  // A click on the palette picks the block up and puts nothing down,
  // until a press on the sheet; Escape gives it up. A drag from it puts
  // it down where it is let go.
  await page.click('#palette [data-tool="not"]');
  await settled();
  expect("a click on the palette picks it up, puts nothing down", [(await status()).tool, (await status()).instances], ["not", 0]);
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press("Escape");
  await settled();
  expect("Escape gives it up", (await status()).tool, "select");
  await palette("not");
  await press(10, 10);
  expect("dragged onto the sheet, put down and selected", [(await status()).tool, (await status()).instances, (await status()).selection.length], ["select", 1, 1]);
  await palette("not");
  await press(20, 10);
  expect("and another", (await status()).instances, 2);
  const entry = await page.locator('#palette [data-tool="and"]').boundingBox();
  await page.mouse.move(entry.x + entry.width / 2, entry.y + entry.height / 2);
  await settled();
  const drawnItems = () => page.evaluate(() => Number(document.querySelector("#schematic").dataset.items));
  const plain = await drawnItems();
  await page.mouse.down();
  await settled();
  expect(`still over the palette, nothing is drawn on the sheet for it: ${await drawnItems()} items, from ${plain}`, (await drawnItems()) <= plain, true);
  await page.mouse.move(...(await point(30, 20)), { steps: 6 });
  await settled();
  expect("on the sheet, its outline is", (await drawnItems()) > plain, true);
  expect("on the way, it is the tool", (await status()).tool, "and");
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await settled();
  expect("Escape on the way gives it up", [(await status()).tool, (await status()).instances], ["select", 2]);
  await page.mouse.move(entry.x + entry.width / 2, entry.y + entry.height / 2);
  await page.mouse.down();
  await page.mouse.move(...(await point(30, 20)), { steps: 6 });
  await page.mouse.move(entry.x + entry.width / 2, entry.y + 300, { steps: 6 });
  await page.mouse.up();
  await settled();
  expect("let go off the sheet, nothing is put down", [(await status()).tool, (await status()).instances], ["select", 2]);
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
  await page.click("#file-menu").then(() => page.click("#save"));
  await hintIs("the save is reported", "saved to the folder picked: creda.toml, modules/main.ron");
  expect("creda.toml on disk", await onDisk("creda.toml"), 'name = "pair"\ntop = "main"\nformat = 1\n');
  const saved = await onDisk("modules/main.ron");
  expect("the module on disk", [saved?.startsWith('Module(\n  name: "main",\n'), saved?.match(/Inst\(/g)?.length, saved?.match(/Wire\(/g)?.length], [true, 2, 3]);
  expect("nothing left to save", await isDirty(), "false");

  // The page loaded afresh shows the sample, and offers the folder.
  await page.reload();
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  expect("afresh, the sample", (await status()).module, "counter");
  await page.waitForSelector("#reopen", { state: "attached", timeout: 5000 });
  expect("the folder is offered", await page.textContent("#reopen"), "Reopen picked");
  await page.click("#file-menu").then(() => page.click("#reopen"));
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
    const [download] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
    expect("the name of the zip", download.suggestedFilename(), "pair.zip");
    const zip = join(folder, "pair.zip");
    await download.saveAs(zip);
    await page.click("#file-menu").then(() => page.click("#new"));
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
  await page.click("#file-menu").then(() => page.click("#open"));
  await hintIs("opened by the button", "opened pair from the folder picked");
  await page.fill("#new-module", "extra");
  await page.click("#add-module");
  await settled();
  await page.keyboard.press("Control+s");
  await hintIs("a module is a new file", "saved to the folder picked: modules/extra.ron");
  await page.click("#file-menu").then(() => page.click("#new"));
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
