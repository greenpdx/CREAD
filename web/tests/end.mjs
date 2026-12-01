// End to end, in a headless browser: the counter is driven from the page
// through the sequence of tests/designs/counter/tb.v, and the run is
// saved from the page as a VCD file and as a bench file, into a folder.
// What is done with the two is for whoever runs this: `cargo xtask web`
// compares the VCD with Icarus Verilog's, and plays the bench from the
// command line to see that it writes the same file.
//
// Then measurements, printed as tables: the page while a simulation runs
// flat out, on the counter and on 2,000 blocks with registers in which
// every net changes every cycle; and a waveform of a million cycles of
// the counter, panned and zoomed.
//
//   node tests/end.mjs <folder>      after `npm run build`
//
// The browser is the system's headless Chromium, or CHROMIUM if set.

import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const out = process.argv[2];
if (!out) {
  console.error("usage: node tests/end.mjs <folder>");
  process.exit(2);
}
await mkdir(out, { recursive: true });

const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};
const MB = 1024 * 1024;

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });

/// A page on the application, with what every part below needs of it.
async function open(query) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 }, acceptDownloads: true });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(url + query);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 60000 });
  const sim = (name) => page.evaluate((name) => Number(document.querySelector("#sim")?.dataset[name]), name);
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const timeIs = async (time, timeout = 5000) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout }).catch(() => {});
    await settled();
  };
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const cycles = async (count, to, timeout) => {
    await page.fill("#sim-many", String(count));
    await page.click("#sim-n");
    await timeIs(to, timeout);
  };
  /// Sets a one bit input by its button, which turns it over.
  const turn = async (name, to) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(button);
    await page.waitForFunction(([button, to]) => document.querySelector(button).textContent === to, [button, to], { timeout: 5000 }).catch(() => {});
  };
  const clock = async (name) => {
    await page.click(`#sim [data-input="${name}"] [data-act="clock"]`);
    await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  };
  return { page, errors, sim, settled, timeIs, output, cycles, turn, clock };
}

/// Frames of the page, `count` of them, with `act` run before each: the
/// time from each to the next, in milliseconds.
function frames(page, count, act) {
  return page.evaluate(
    async ([count, act]) => {
      const step = new Function("step", act);
      const frame = () => new Promise((done) => requestAnimationFrame(done));
      const intervals = [];
      let last = await frame();
      for (let number = 0; number < count; number += 1) {
        step(number);
        const now = await frame();
        intervals.push(now - last);
        last = now;
      }
      return intervals;
    },
    [count, act],
  );
}
const sorted = (values) => [...values].sort((a, b) => a - b);
const part = (values, share) => sorted(values)[Math.min(values.length - 1, Math.floor(values.length * share))];
const longest = (values) => sorted(values).at(-1);
/// A row of a table of frames.
const row = (what, intervals, more) => {
  const seconds = intervals.reduce((sum, each) => sum + each, 0) / 1000;
  const cells = [what, (intervals.length / seconds).toFixed(1), part(intervals, 0.5).toFixed(1), part(intervals, 0.99).toFixed(1), longest(intervals).toFixed(1), intervals.filter((each) => each > 25).length, ...more];
  console.log(`| ${cells.join(" | ")} |`);
};

try {
  // ---- The counter through its testbench's sequence ----

  // tb.v: a clock of period 10, low at first; rst held and en low for
  // two cycles; then counting for five, idle for three, counting for
  // 250, and one more. Registers power up as X, as in the reference.
  {
    const { page, errors, sim, timeIs, output, cycles, turn, clock } = await open("?project=counter");
    await page.click("#sim-toggle");
    await timeIs(0);
    expect("registers power up as X", await page.inputValue("#sim-powerup"), "x");
    // The clock first: with one, a change by hand does not move time.
    await clock("clk");
    await turn("rst", "1");
    expect("at the start", [await sim("time"), await output("q")], [0, "xx"]);
    await cycles(2, 20);
    await turn("rst", "0");
    await turn("en", "1");
    await cycles(5, 70);
    expect("after 5 enabled cycles", [await output("q"), await output("wrap")], ["05", "0"]);
    await turn("en", "0");
    await cycles(3, 100);
    expect("after 3 idle cycles", [await output("q"), await output("wrap")], ["05", "0"]);
    await turn("en", "1");
    await cycles(250, 2600);
    expect("after 250 more", [await output("q"), await output("wrap")], ["ff", "1"]);
    await cycles(1, 2610);
    expect("one more", [await sim("time"), await output("q"), await output("wrap")], [2610, "00", "0"]);

    // The run, saved from the page as the two files.
    const saved = async (button, name) => {
      const [download] = await Promise.all([page.waitForEvent("download", { timeout: 10000 }), page.click(button)]);
      expect(`the name of what ${button} saves`, download.suggestedFilename(), name);
      await download.saveAs(join(out, name));
      return readFile(join(out, name), "utf8");
    };
    const vcd = await saved("#sim-vcd", "counter.vcd");
    const bench = await saved("#sim-bench", "bench.ron");
    expect("the VCD is of the top module, to the end of the run", [vcd.includes("$scope module counter $end"), vcd.trimEnd().split("\n").at(-1)], [true, "#2610"]);
    // Six things were done: en was low from the start without being set.
    expect("the bench has the six things done, and where the run ended", [(bench.match(/Step\(/g) ?? []).length, bench.includes("until: 2610"), bench.includes("power_up: X")], [6, true, true]);
    expect("what the page said of saving", await page.textContent("#hint"), "bench.ron has what was done to the inputs; `creda play` runs it again");
    expect("no errors on the page", errors, []);
    console.log(`end to end: the counter driven through its testbench's sequence to time 2610; ${join(out, "counter.vcd")} and ${join(out, "bench.ron")} saved from the page`);
    await page.close();
  }

  console.log("");
  console.log("| While running flat out | Frames a second | Frame, median ms | 99th percentile | Longest | Frames over 25 ms | Cycles a second | Worker's memory, MB | History, MB |");
  console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- |");

  /// Runs flat out and watches the page for `count` frames, the sheet
  /// dragged round a circle the while.
  const running = async ({ page, sim }, what, count) => {
    // Run goes 10 cycles a second unless told.
    await page.selectOption("#sim-speed", "0");
    await page.click("#sim-run");
    await page.waitForSelector("#sim-pause", { timeout: 5000 });
    const before = await sim("time");
    const began = Date.now();
    await page.evaluate(() => {
      const canvas = document.querySelector("#schematic");
      const box = canvas.getBoundingClientRect();
      window.drag = (type, x, y) => canvas.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, clientX: box.x + x, clientY: box.y + y, pointerId: 1, button: 1 }));
      window.drag("pointerdown", 560, 250);
    });
    const intervals = await frames(page, count, `const angle = step / ${count} * 4 * Math.PI; window.drag("pointermove", 410 + 150 * Math.cos(angle), 250 + 150 * Math.sin(angle));`);
    await page.evaluate(() => window.drag("pointerup", 560, 250));
    const rate = ((await sim("time")) - before) / 10 / ((Date.now() - began) / 1000);
    await page.click("#sim-pause");
    await page.waitForSelector("#sim-run", { timeout: 5000 });
    row(what, intervals, [Math.round(rate).toLocaleString("en"), ((await sim("memory")) / MB).toFixed(0), ((await sim("history")) / MB).toFixed(1)]);
    return { intervals, rate };
  };
  // Steady: no frame as long as two, and next to none late at all.
  const steady = (what, intervals) => {
    expect(`${what}: the longest frame is under 34 ms`, longest(intervals) < 34, true);
    expect(`${what}: at most one frame in a hundred is over 25 ms`, intervals.filter((each) => each > 25).length <= intervals.length / 100, true);
  };

  // ---- The counter, flat out ----
  {
    const counter = await open("?project=counter");
    await counter.page.click("#sim-toggle");
    await counter.timeIs(0);
    await counter.clock("clk");
    // Reset, or the count is X for ever and nothing changes.
    await counter.turn("rst", "1");
    await counter.cycles(1, 10);
    await counter.turn("rst", "0");
    await counter.turn("en", "1");
    await counter.cycles(3, 40);
    expect("the counter counts", await counter.output("q"), "03");
    const { intervals, rate } = await running(counter, "the counter", 300);
    steady("the counter running", intervals);
    expect("the counter ran at 100,000 cycles a second or more", rate > 100_000, true);
    expect("no errors on the page", counter.errors, []);
    await counter.page.close();
  }

  // ---- 2,000 blocks with registers, flat out ----
  {
    const big = await open("?registers=50x40");
    const status = await big.page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
    expect("2,000 blocks", status.instances, 2000);
    await big.page.click("#sim-toggle");
    await big.timeIs(0);
    // Nothing resets these registers: as X they would stay X.
    await big.page.selectOption("#sim-powerup", "zero");
    await big.clock("clk");
    await big.cycles(3, 30);
    expect("every row's end changes every cycle", [await big.output("out0"), await big.output("out39")], ["0", "0"]);
    await big.cycles(1, 40);
    expect("and the other way the next", [await big.output("out0"), await big.output("out39")], ["1", "1"]);
    const { intervals, rate } = await running(big, "2,000 blocks with registers, every net changing every cycle", 300);
    steady("2,000 blocks running", intervals);
    expect("2,000 blocks ran at 1,000 cycles a second or more", rate > 1000, true);
    expect("no errors on the page", big.errors, []);
    await big.page.close();
  }

  // ---- A waveform of a million cycles ----
  {
    const long = await open("?project=counter");
    const { page, sim, settled } = long;
    await page.click("#sim-toggle");
    await long.timeIs(0);
    await long.clock("clk");
    await long.turn("rst", "1");
    await long.cycles(1, 10);
    await long.turn("rst", "0");
    await long.turn("en", "1");
    const began = Date.now();
    await long.cycles(999_999, 10_000_000, 120000);
    const took = (Date.now() - began) / 1000;
    expect("a million cycles", [await sim("time"), await long.output("q")], [10_000_000, "3f"]);
    // Probes on the clock, the count, and a wire of `next`.
    await page.click("#fit");
    await settled();
    const view = await page.evaluate(() => {
      const { zoom, originX, originY } = document.querySelector("#schematic").dataset;
      return { zoom: Number(zoom), x: Number(originX), y: Number(originY) };
    });
    const sheet = await page.locator("#schematic").boundingBox();
    for (const [x, y] of [[10.5, 10], [40.8, 8], [18, 8]]) {
      await page.mouse.click(sheet.x + (x - view.x) * view.zoom, sheet.y + (y - view.y) * view.zoom);
      await settled();
      await page.keyboard.press("p");
      await settled();
    }
    const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
    expect("three rows", (await wave()).rows.map((each) => each.name), ["clk", "q", "next"]);
    await page.click("#wave-fit");
    await settled();
    const fitted = await wave();
    expect("the whole run is in view", [fitted.from, Math.round(fitted.from + (await page.locator("#waveform").boundingBox()).width / fitted.scale) >= 10_000_000], [0, true]);
    console.log("");
    console.log(`a million cycles of the counter: run in ${took.toFixed(1)} s; the history is ${((await sim("history")) / MB).toFixed(1)} MB and the worker has ${((await sim("memory")) / MB).toFixed(0)} MB`);
    console.log("");
    console.log("| The waveform of a million cycles | Frames a second | Frame, median ms | 99th percentile | Longest | Frames over 25 ms | Answers | Answer, median ms | Longest | Paint, median ms | Longest |");
    console.log("| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |");
    /// Sends the waveform an event before each of 300 frames, and
    /// records, with the frames, how long the worker's answers took
    /// and how long each drawing took.
    const moving = async (what, prepare, act) => {
      await page.evaluate((prepare) => {
        const canvas = document.querySelector("#waveform");
        const box = canvas.getBoundingClientRect();
        window.wave = (type, Kind, fields) => canvas.dispatchEvent(new Kind(type, { bubbles: true, cancelable: true, clientX: box.x + (fields.x ?? 0), clientY: box.y + 80, pointerId: 1, ...fields }));
        window.seen = { answers: [], paints: [] };
        new Function(prepare)();
      }, prepare);
      const answersBefore = Number(await page.getAttribute("#waveform", "data-answers"));
      const intervals = await frames(page, 300, `${act}; const { answer, paint } = document.querySelector("#waveform").dataset; window.seen.answers.push(Number(answer)); window.seen.paints.push(Number(paint));`);
      await page.evaluate(() => window.wave("pointerup", PointerEvent, { x: 400, button: 0 }));
      await settled();
      const seen = await page.evaluate(() => window.seen);
      const answers = Number(await page.getAttribute("#waveform", "data-answers")) - answersBefore;
      row(what, intervals, [answers, part(seen.answers, 0.5).toFixed(1), longest(seen.answers).toFixed(1), part(seen.paints, 0.5).toFixed(2), longest(seen.paints).toFixed(2)]);
      steady(`the waveform, ${what}`, intervals);
      // The view is not only moved but filled in: the worker answers
      // most frames, and no answer takes as long as three frames.
      expect(`the waveform, ${what}: the worker answered at least every other frame`, answers >= 150, true);
      expect(`the waveform, ${what}: no answer took 50 ms`, longest(seen.answers) < 50, true);
    };
    // Zoom about the middle, from the whole run to single cycles and
    // back: 150 frames in, 150 out, a factor of about 1.1 a frame.
    await moving("zoom, from all of it to single cycles and back", "", `window.wave("wheel", WheelEvent, { x: 475, deltaY: step < 150 ? -48 : 48 })`);
    const zoomedOut = await wave();
    expect("back to the whole run", Math.abs(zoomedOut.scale / fitted.scale - 1) < 1e-6, true);
    // Drag the whole run from side to side.
    const drag = `window.wave("pointermove", PointerEvent, { x: 475 + 300 * Math.sin(step / 300 * 4 * Math.PI), buttons: 1 })`;
    const grab = `window.wave("pointerdown", PointerEvent, { x: 475, button: 0, buttons: 1 })`;
    await moving("pan, all of it in view", grab, drag);
    // And the same closer in, where single values can be read: about
    // 2,000 cycles across.
    await page.click("#wave-fit");
    await settled();
    await page.evaluate(() => {
      for (let step = 0; step < 65; step += 1) {
        window.wave("wheel", WheelEvent, { x: 475, deltaY: -48 });
      }
    });
    await settled();
    const near = await wave();
    await moving(`pan, ${Math.round(690 / near.scale / 10).toLocaleString("en")} cycles in view`, grab, drag);
    // And with single cycles in view.
    await page.evaluate(() => {
      for (let step = 0; step < 50; step += 1) {
        window.wave("wheel", WheelEvent, { x: 475, deltaY: -48 });
      }
    });
    await settled();
    const close = await wave();
    await moving(`pan, ${Math.round(690 / close.scale / 10).toLocaleString("en")} cycles in view`, grab, drag);
    expect("no errors on the page", long.errors, []);
    await page.close();
  }
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`end to end: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("");
console.log("end to end passed: the counter driven and saved from the page, and the page steady while it runs and while a waveform of a million cycles is moved");
