// The ALU, in a headless browser: placed in a new project, its pins put
// on ports by name, simulated, and a probe on what chooses its operation:
// the waveform row reads ADD in one cycle and SUB in the next.
//
//   node tests/alu.mjs [screenshot.png]      after `npm run build`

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

  // ---- An ALU on ports ----

  await page.click("#file-menu").then(() => page.click("#new"));
  await settled();
  await port("in", 4, 4, "clk", "clock");
  await port("in", 4, 8, "a", "plain", "8");
  await port("in", 4, 12, "b", "plain", "8");
  await port("in", 4, 16, "op", "plain", "4");
  await port("out", 30, 8, "y", "digit", "8");
  await port("out", 30, 12, "zero", "lamp");
  await page.fill("#palette-search", "alu");
  await block("alu", 16, 8, { "param:WIDTH": "8", "pin:A": "a", "pin:B": "b", "pin:OP": "op", "pin:Y": "y", "pin:ZERO": "zero" });
  await page.fill("#palette-search", "");
  expect("the alu, of 8 bits", [await field("of"), await field("param:WIDTH")], ["alu", "8"]);
  await page.click("#fit");
  await settled();

  // ---- Simulated, with a probe on op ----

  await page.click("#sim-toggle");
  await page.waitForFunction(() => document.querySelector("#sim")?.dataset.time === "0", null, { timeout: 5000 }).catch(() => {});
  await page.waitForFunction(() => !document.querySelector("#sim-edge")?.disabled, null, { timeout: 5000 }).catch(() => {});
  expect("it is a circuit", await texts("#sim-error"), []);
  await page.click("#fit");
  await settled();
  await press(3.2, 16);
  expect("the port op", await trimmed("#properties h2"), ["port op"]);
  // Pressed while simulating, an input of more than one bit puts the
  // cursor in its field in the panel; this key is for the sheet.
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press("p");
  await settled();
  const wave = () => page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status));
  await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows.length === 1, null, { timeout: 5000 }).catch(() => {});
  expect("a row for op, by the name of the operation", (await wave()).rows.map((row) => [row.name, row.radix]), [["op", "operation"]]);
  expect("which its properties say", await field("probe"), "operation");
  expect("and the waveform's own choice says", await page.inputValue("#wave-radix").catch(() => null), "operation");

  const type = async (name, value) => {
    const input = page.locator(`#sim [data-input="${name}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  await type("a", "5");
  await type("b", "3");
  await until("y", "08");
  expect("ADD: 5 + 3", await output("y"), "08");
  await page.click("#sim-cycle");
  await timeIs(10);
  await type("op", "8");
  await until("y", "02");
  expect("SUB: 5 - 3", await output("y"), "02");
  await page.click("#sim-cycle");
  await timeIs(20);

  // The cursor in each cycle: the row's value there.
  await page.click("#wave-fit");
  await settled();
  const waveBox = await page.locator("#waveform").boundingBox();
  const at = async (time) => {
    const { from, scale } = await wave();
    await page.mouse.click(waveBox.x + 130 + (time - from) * scale, waveBox.y + 22 + 11);
    await settled();
    await page.waitForFunction(() => JSON.parse(document.querySelector("#waveform").dataset.status).rows[0]?.value != null, null, { timeout: 5000 }).catch(() => {});
    return (await wave()).rows[0].value;
  };
  expect("the row reads ADD in the first cycle", await at(5), "ADD");
  expect("and SUB in the next", await at(15), "SUB");
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`alu: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("alu test passed: an ALU placed and simulated, 5 + 3 and 5 - 3, and its operation's row reads ADD and then SUB");
