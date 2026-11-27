// Measures panning and zooming on a large schematic made by rule, in a
// headless browser, and prints a table.
//
//   node tests/perf.mjs [columns rows]      after `npm run build`
//
// The default, 50 by 40, is 2,000 instances. Each frame, a wheel or a
// pointer event is sent to the canvas, as a hand would; the page answers
// by drawing once on the next frame. Recorded for each frame: the time
// from one frame to the next, and how long Rust took to work out and
// paint the frame.

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const [columns, rows] = process.argv.length >= 4 ? process.argv.slice(2).map(Number) : [50, 40];
const FRAMES = 240;

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/?grid=${columns}x${rows}`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const start = Date.now();
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 60000 });
  const opened = Date.now() - start;
  const status = await page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const canvas = await page.evaluate(() => {
    const element = document.querySelector("#schematic");
    return `${element.width} by ${element.height}`;
  });
  console.log(`${status.instances} instances, ${status.wires} wires, on a canvas of ${canvas} pixels; the page opened in ${opened} ms`);

  /// Runs FRAMES frames. Before each, `act` sends the canvas an event.
  const run = (what, prepare, act) =>
    page.evaluate(
      async ([frames, prepare, act]) => {
        const canvas = document.querySelector("#schematic");
        const send = (type, Kind, fields) =>
          canvas.dispatchEvent(new Kind(type, { bubbles: true, cancelable: true, clientX: canvas.getBoundingClientRect().x + fields.x, clientY: canvas.getBoundingClientRect().y + fields.y, pointerId: 1, ...fields }));
        const frame = () => new Promise((done) => requestAnimationFrame(done));
        // The middle button moves the sheet under any tool.
        const state = { step: 0 };
        new Function("send", "state", prepare)(send, state);
        await frame();
        await frame();
        const step = new Function("send", "state", act);
        const intervals = [];
        const paints = [];
        let items = 0;
        let last = await frame();
        for (let number = 0; number < frames; number += 1) {
          state.step = number;
          step(send, state);
          const now = await frame();
          intervals.push(now - last);
          last = now;
          // The frame just shown painted what the event asked for.
          paints.push(Number(canvas.dataset.paint));
          items = Math.max(items, Number(canvas.dataset.items));
        }
        send("pointerup", PointerEvent, { x: 0, y: 0, button: 1 });
        return { intervals, paints, items };
      },
      [FRAMES, prepare, act],
    ).then(({ intervals, paints, items }) => {
      const sorted = (values) => [...values].sort((a, b) => a - b);
      const at = (values, part) => sorted(values)[Math.min(values.length - 1, Math.floor(values.length * part))];
      const seconds = intervals.reduce((sum, each) => sum + each, 0) / 1000;
      const row = [
        what,
        items,
        (FRAMES / seconds).toFixed(1),
        at(intervals, 0.5).toFixed(1),
        at(intervals, 0.99).toFixed(1),
        sorted(intervals).at(-1).toFixed(1),
        at(paints, 0.5).toFixed(2),
        sorted(paints).at(-1).toFixed(2),
        intervals.filter((each) => each > 25).length,
      ];
      console.log(`| ${row.join(" | ")} |`);
    });

  console.log("| What | Items at most | Frames a second | Frame, median ms | 99th percentile | Longest | Paint, median ms | Longest | Frames over 25 ms |");
  console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");
  const fit = () => page.click("#fit");
  const zoomTo = async (pixels) => {
    await fit();
    const zoom = Number(await page.getAttribute("#schematic", "data-zoom"));
    await page.mouse.move(600, 360);
    await page.mouse.wheel(0, -Math.log(pixels / zoom) / 0.002);
  };
  // Zoom in and out about the middle, between everything in view and
  // four times closer.
  await fit();
  await run("zoom, from everything in view to four times closer and back", "", "send('wheel', WheelEvent, { x: 410, y: 326, deltaY: Math.floor(state.step / 60) % 2 === 0 ? -12 : 12 })");
  // Drag the sheet round a circle.
  const circle = "const angle = state.step / 240 * 2 * Math.PI; send('pointermove', PointerEvent, { x: 410 + 150 * Math.cos(angle), y: 326 + 150 * Math.sin(angle), button: 1 })";
  const grab = "send('pointerdown', PointerEvent, { x: 560, y: 326, button: 1 })";
  await fit();
  await run("pan, everything in view", grab, circle);
  await zoomTo(8);
  await run("pan, at 8 pixels to a unit (50%)", grab, circle);
  await zoomTo(16);
  await run("pan, at 16 pixels to a unit (100%)", grab, circle);
  // The wire tool, the pointer crossing the sheet: every frame it looks
  // for the pin or wire it would connect to, and marks it.
  await fit();
  await page.keyboard.press("w");
  await run("the wire tool following the pointer, everything in view", "", "send('pointermove', PointerEvent, { x: 20 + state.step * 3, y: 100 + state.step * 2 })");
} finally {
  await browser.close();
  await server.close();
}
