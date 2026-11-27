// Opens the built application in a headless browser and checks that the
// page loads, that it is cross-origin isolated, and that Rust has drawn
// the test pattern on the canvas, to the pixel.
//
//   node tests/smoke.mjs        after `npm run build`
//
// The browser is the system's headless Chromium, or CHROMIUM if set.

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
const address = server.httpServer.address();
const url = `http://127.0.0.1:${address.port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));

  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });

  expect("errors on the page", errors, []);
  expect("cross-origin isolated", await page.evaluate(() => globalThis.crossOriginIsolated), true);
  expect("version shown", /^\d+\.\d+\.\d+$/.test(await page.textContent("#version")), true);

  // The pattern, as crates/creda_web draws it.
  const pixel = (x, y) =>
    page.evaluate(
      ([x, y]) => {
        const canvas = document.querySelector("#schematic");
        return Array.from(canvas.getContext("2d").getImageData(x, y, 1, 1).data.slice(0, 3));
      },
      [x, y],
    );
  expect("the block, at (100, 80)", await pixel(100, 80), [0x1f, 0x6f, 0xeb]);
  expect("the background, at (210, 210)", await pixel(210, 210), [0x10, 0x14, 0x18]);
  expect("a grid line, at (200, 210)", await pixel(200, 210), [0x26, 0x30, 0x3a]);
  expect("a grid line, at (210, 200)", await pixel(210, 200), [0x26, 0x30, 0x3a]);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`smoke test failed:\n  ${failures.join("\n  ")}`);
  process.exit(1);
}
console.log(`smoke test passed: ${url} loads, is cross-origin isolated, and the canvas is drawn from Rust`);
