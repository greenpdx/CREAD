// Opens the built application in a headless browser and checks that the
// page loads, that it is cross-origin isolated, that Rust has drawn the
// sample schematic on the canvas, and that the wheel, a drag and the fit
// button move the view as they should, to the pixel.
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

  // A drag moves the sheet with the pointer.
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

  expect("errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`smoke test failed:\n  ${failures.join("\n  ")}`);
  process.exit(1);
}
console.log(`smoke test passed: ${url} loads, is cross-origin isolated, draws the schematic from Rust, and pans, zooms and fits`);
