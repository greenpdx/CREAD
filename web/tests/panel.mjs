// Ports shown as switches, buttons, clocks, lamps and digits, in a
// headless browser: a panel drawn in a new project, a switch pressed and
// a lamp read from its pixels, a button held, a clock that is one from
// the start, a counter shown as a digit, and the files, where each is a
// port.
//
//   node tests/panel.mjs [screenshot.png]      after `npm run build`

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
  const select = async (key, value) => {
    await page.selectOption(`#properties [data-field="${key}"] select`, value);
    await settled();
  };
  const port = async (dir, x, y, name, show, width) => {
    await tool(`port:${dir}`);
    await press(x, y);
    await tool("select");
    await press(dir === "in" ? x - 0.8 : x + 0.8, y);
    await set("name", name);
    if (width) {
      await set("width", width);
    }
    await select("show", show);
    expect(`${name}: shown as a ${show}`, await field("show"), show);
  };
  const block = async (of, x, y, fields) => {
    await tool(of);
    await press(x, y);
    await tool("select");
    await press(x, y + 0.5);
    for (const [key, value] of Object.entries(fields)) {
      await set(key, value);
    }
  };
  // The color of the canvas at a point of the sheet, as red, green and
  // blue.
  const pixel = async (sheetX, sheetY) => {
    const [x, y] = await point(sheetX, sheetY);
    return page.evaluate(
      ([x, y]) => {
        const canvas = document.querySelector("#schematic");
        const box = canvas.getBoundingClientRect();
        const ratio = canvas.width / box.width;
        const data = canvas.getContext("2d").getImageData(Math.round((x - box.x) * ratio), Math.round((y - box.y) * ratio), 1, 1).data;
        return [data[0], data[1], data[2]];
      },
      [x, y],
    );
  };
  // Lit is the yellow of a lamp at 1; dark the grey at 0.
  const lit = ([red, green, blue]) => red > 200 && green > 180 && blue < 120;
  const dark = ([red, green, blue]) => red < 110 && green < 110 && blue < 120 && red > 40;
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  const until = (name, value) =>
    page.waitForFunction(([name, value]) => document.querySelector(`#sim [data-output="${name}"] output`)?.textContent === value, [name, value], { timeout: 5000 }).catch(() => {});

  // ---- A panel, drawn ----

  await page.click("#file-menu").then(() => page.click("#new"));
  await settled();
  await port("in", 4, 4, "sw", "switch");
  await port("in", 4, 8, "btn", "button");
  await port("in", 4, 12, "clk", "clock");
  await port("out", 30, 4, "on", "lamp");
  await port("out", 30, 8, "held", "lamp");
  await port("out", 30, 12, "count", "digit", "4");
  await block("buf", 16, 4, { "pin:A": "sw", "pin:Y": "on" });
  await block("buf", 16, 8, { "pin:A": "btn", "pin:Y": "held" });
  await block("counter", 16, 12, { "param:WIDTH": "4", "pin:clk": "clk", "pin:en": "sw", "pin:rst": "btn", "pin:q": "count" });
  expect("a lamp cannot be an input", await page.locator('#properties [data-field="show"] select option').count(), 0);
  await page.click("#fit");
  await settled();

  // ---- Simulated ----

  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  await page.waitForFunction(() => !document.querySelector("#sim-edge")?.disabled, null, { timeout: 5000 }).catch(() => {});
  expect("it is a circuit", await texts("#sim-error"), []);
  expect("the input shown as a clock is a clock from the start", await page.isEnabled("#sim-edge"), true);
  await settled();
  const lamp = [30.5, 4];
  expect("the lamp is dark while the switch is off", dark(await pixel(...lamp)), true);
  // The switch, pressed on the sheet.
  await press(3.5, 4);
  await until("on", "1");
  await settled();
  const now = await pixel(...lamp);
  expect(`pressed, the lamp is lit on the next frame: ${now}`, lit(now), true);
  expect("and the output is 1", await output("on"), "1");
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // The button: 1 while held.
  const button = await point(3.5, 8);
  await page.mouse.move(...button);
  await page.mouse.down();
  await until("held", "1");
  await settled();
  expect("the button held: its lamp lit", [await output("held"), lit(await pixel(30.5, 8))], ["1", true]);
  await page.mouse.up();
  await until("held", "0");
  await settled();
  expect("let go: dark again", [await output("held"), dark(await pixel(30.5, 8))], ["0", true]);
  // The counter reset on a clock, from the panel: while the pointer
  // holds the button on the sheet, the sheet has it.
  const turn = async (name, to) => {
    const control = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(control);
    await page.waitForFunction(([control, to]) => document.querySelector(control).textContent === to, [control, to], { timeout: 5000 }).catch(() => {});
  };
  await turn("btn", "1");
  await page.click("#sim-cycle");
  await until("count", "0");
  await turn("btn", "0");
  expect("the counter, reset", await output("count"), "0");
  // Counted by the clock while the switch is on.
  await page.fill("#sim-many", "5");
  await page.click("#sim-n");
  await until("count", "5");
  expect("five clocks later, the digit is 5", await output("count"), "5");
  // Pressed again: off, and the lamp dark.
  await press(3.5, 4);
  await until("on", "0");
  await settled();
  expect("the switch off again: the lamp dark", dark(await pixel(...lamp)), true);
  await page.click("#sim-toggle");
  await settled();

  // ---- The files: ports ----

  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
  const zip = Buffer.concat(await (await download.createReadStream()).toArray());
  expect("the zip has the project and its two modules", ["creda.toml", "modules/main.ron", "modules/counter.ron"].every((name) => zip.includes(name)), true);
  // Read back in a fresh page: each is a port, shown as it was.
  await page.goto(`${url}?project=counter`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  await page.setInputFiles("#zip-input", { name: "panel.zip", mimeType: "application/zip", buffer: zip });
  await page.waitForFunction(() => document.querySelector('#modules [data-module="main"]') !== null, null, { timeout: 5000 }).catch(() => {});
  await settled();
  const kept = await page.evaluate(() => window.creda?.file?.("modules/main.ron") ?? null);
  await page.click("#fit");
  await settled();
  await press(3.2, 4);
  expect("opened again: the switch is a port, shown as a switch", [await trimmed("#properties h2"), await field("show")], [["port sw"], "switch"]);
  if (kept !== null) {
    expect("written as a port", kept.includes('Port(id: "p_sw"'), true);
  }

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`panel: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("panel test passed: a switch pressed and its lamp read from the pixels, a button held, a clock from the start, a counter as a digit, and saved as ports");
