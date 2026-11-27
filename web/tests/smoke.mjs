// Opens the built application in a headless browser and checks that the
// page loads, that it is cross-origin isolated, that Rust has drawn the
// sample schematic on the canvas, that the wheel, a drag and the fit
// button move the view as they should, to the pixel, and that the
// pointer and keys edit the schematic.
//
//   node tests/smoke.mjs [screenshot.png]      after `npm run build`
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
  expect("the canvas fills the page", [box.width, box.x], [1280, 0]);
  const fitted = await view();
  // The grid, 21 wire segments, a junction, and for 4 instances and 5
  // ports their bodies, names, kinds, 11 pins and pin names, and lines.
  expect("items drawn when fitted", fitted.items, 67);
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
  await page.click('#tools [data-tool="not"]');
  await press(30, 20);
  expect("after placing", [(await status()).tool, (await status()).instances], ["not", 5]);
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

  expect("errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`smoke test failed:\n  ${failures.join("\n  ")}`);
  process.exit(1);
}
console.log(`smoke test passed: ${url} loads, is cross-origin isolated, draws the schematic from Rust, pans, zooms and fits, and edits`);
