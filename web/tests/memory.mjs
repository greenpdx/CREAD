// A memory, in a headless browser, on the project kept with the
// application (`?project=regfile`): a ram of 16 words whose first words
// are in a file of the project, `memory/regfile.mem.hex`.
//
// Simulated, it shows the words of its file; is written at one address
// while it is read at two others in the same cycle; and is saved to a
// zip with its file, opened again, and still has them.
//
//   node tests/memory.mjs [screenshot.png]      after `npm run build`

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
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=regfile`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  await page.goto(url);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const status = () => page.evaluate(() => JSON.parse(document.querySelector("#schematic").dataset.status));
  const texts = (selector) => page.locator(selector).allTextContents();
  const problems = () => texts("#problems li:not(.none)");
  const box = await page.locator("#schematic").boundingBox();
  const point = async (x, y) => {
    const { zoom, originX, originY } = await page.evaluate(() => ({ ...document.querySelector("#schematic").dataset }));
    return [box.x + (x - Number(originX)) * Number(zoom), box.y + (y - Number(originY)) * Number(zoom)];
  };
  const press = async (x, y) => {
    await page.mouse.click(...(await point(x, y)));
    await settled();
  };
  const field = (key) =>
    page.evaluate((key) => {
      const control = document.querySelector(`#properties [data-field="${key}"]`)?.querySelector("input, select, output");
      return control ? (control.value ?? control.textContent) : null;
    }, key);
  const choices = (key) => page.locator(`#properties [data-field="${key}"] select option`).allTextContents();
  const timeIs = async (time) => {
    await page.waitForFunction((time) => document.querySelector("#sim")?.dataset.time === String(time), time, { timeout: 5000 }).catch(() => {});
    await settled();
  };
  const turn = async (name, to) => {
    const button = `#sim [data-input="${name}"] [data-act="value"]`;
    await page.click(button);
    await page.waitForFunction(([button, to]) => document.querySelector(button).textContent === to, [button, to], { timeout: 5000 }).catch(() => {});
  };
  const type = async (name, value) => {
    const input = page.locator(`#sim [data-input="${name}"] input`);
    await input.fill(value);
    await input.press("Enter");
    await settled();
  };
  const output = (name) => page.textContent(`#sim [data-output="${name}"] output`);
  // What the two read ports show, once they show what is wanted, or
  // after a while what they show then.
  const reads = async (wanted) => {
    await page
      .waitForFunction(
        (wanted) => ["rdata", "rdata2"].every((name, index) => document.querySelector(`#sim [data-output="${name}"] output`)?.textContent === wanted[index]),
        wanted,
        { timeout: 5000 },
      )
      .catch(() => {});
    return [await output("rdata"), await output("rdata2")];
  };
  const start = async () => {
    await page.click("#sim-toggle");
    await timeIs(0);
    expect("it is a circuit", await texts("#sim-error"), []);
    await page.click('#sim [data-input="clk"] [data-act="clock"]');
    await page.waitForFunction(() => !document.querySelector("#sim-edge").disabled, null, { timeout: 5000 }).catch(() => {});
  };

  // ---- The kept design ----

  expect("one module, nothing unfinished, nothing unsaved", [await texts("#modules li .name"), await problems(), await page.getAttribute("#project-name", "data-dirty")], [["regfile"], [], "false"]);
  // The ram, and how it reads: a choice, by name.
  await press(16, 5);
  expect("the ram, read at once", [(await status()).selection, await field("param:READ"), await choices("param:READ")], [["u_mem"], "read at once", ["read at once", "read on the clock"]]);
  if (screenshot) {
    await page.screenshot({ path: screenshot });
  }

  // ---- Simulated ----

  await start();
  await type("raddr2", "1");
  expect("the first two words, from its file, at once", await reads(["0f", "1e"]), ["0f", "1e"]);
  // In one cycle: 0x99 written at 5, while 3 and 5 are read.
  await type("raddr", "3");
  await type("raddr2", "5");
  await turn("we", "1");
  await type("waddr", "5");
  await type("wdata", "0x99");
  expect("before the edge, 5 is a word its file does not give", (await reads(["3c", "xx"]))[0], "3c");
  await page.click("#sim-cycle");
  await timeIs(10);
  expect("after it, both ports read: one from the file and the one just written", await reads(["3c", "99"]), ["3c", "99"]);
  await page.click("#sim-toggle");
  await settled();

  // ---- Saved, and opened again ----

  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
  const zip = Buffer.concat(await (await download.createReadStream()).toArray());
  expect("the zip has the module and the memory's file", ["creda.toml", "modules/regfile.ron", "memory/regfile.mem.hex"].every((name) => zip.includes(name)), true);
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  expect("a page loaded afresh has the demo", await texts("#modules li .name"), ["alu_demo", "counter", "lfsr"]);
  await page.setInputFiles("#zip-input", { name: "regfile.zip", mimeType: "application/zip", buffer: zip });
  await page.waitForFunction(() => document.querySelector("#modules li .name")?.textContent === "regfile", null, { timeout: 5000 }).catch(() => {});
  await settled();
  expect("opened again, nothing unsaved, nothing unfinished", [await texts("#modules li .name"), await page.getAttribute("#project-name", "data-dirty"), await problems()], [["regfile"], "false", []]);
  await start();
  await type("raddr", "2");
  await type("raddr2", "3");
  expect("and the words of its file are there", await reads(["2d", "3c"]), ["2d", "3c"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`memory: ${failures.length} failed`);
  for (const failure of failures) {
    console.error(`  ${failure}`);
  }
  process.exit(1);
}
console.log("memory test passed: a ram's words from its file, written and read at two addresses in one cycle, saved with its file and opened again");
