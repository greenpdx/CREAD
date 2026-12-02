// The serial console in a browser: a design whose line out is its line in
// a clock later, opened from a zip; the console attached to them, a line
// typed and sent, read back off the line out as the simulation runs;
// remembered for the project, and attached again when the simulation
// opens again.

import { crc32 } from "node:zlib";
import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";

const MODULE = `Module(
  name: "echo",
  note: "",
  params: [],
  ports: [
    Port(id: "p_clk", name: "clk", dir: In, width: 1, show: Clock),
    Port(id: "p_rx", name: "rx", dir: In, width: 1),
    Port(id: "p_tx", name: "tx", dir: Out, width: 1),
  ],
  instances: [
    Inst(id: "u_back", name: "back", of: "reg", params: {"WIDTH": 1}, conn: {"CLK": "p_clk", "D": "p_rx", "Q": "p_tx"}),
  ],
  nets: [],
)
`;

/// A zip of files stored as they are.
function zip(files) {
  const parts = [];
  const central = [];
  let offset = 0;
  for (const [name, text] of Object.entries(files)) {
    const data = Buffer.from(text);
    const path = Buffer.from(name);
    const sum = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4);
    local.writeUInt32LE(sum, 14);
    local.writeUInt32LE(data.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(path.length, 26);
    const entry = Buffer.alloc(46);
    entry.writeUInt32LE(0x02014b50, 0);
    entry.writeUInt16LE(20, 4);
    entry.writeUInt16LE(20, 6);
    entry.writeUInt32LE(sum, 16);
    entry.writeUInt32LE(data.length, 20);
    entry.writeUInt32LE(data.length, 24);
    entry.writeUInt16LE(path.length, 28);
    entry.writeUInt32LE(offset, 42);
    parts.push(local, path, data);
    central.push(entry, path);
    offset += local.length + path.length + data.length;
  }
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(central.length / 2, 8);
  end.writeUInt16LE(central.length / 2, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, directory, end]);
}

const failures = [];
const expect = (what, got, want) => {
  const [a, b] = [JSON.stringify(got), JSON.stringify(want)];
  if (a === b) {
    console.log(`  ok ${what}`);
  } else {
    failures.push(`${what}: got ${a}, expected ${b}`);
  }
};

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && !/Failed to load resource/.test(message.text()) && errors.push(message.text()));
  const until = (test, what, timeout = 10000) =>
    page.waitForFunction(test, undefined, { timeout }).catch(() => {
      failures.push(`not seen in time: ${what}`);
    });
  await page.goto(url);
  await page.setInputFiles("#zip-input", { name: "echo.zip", mimeType: "application/zip", buffer: zip({ "echo/creda.toml": 'name = "echo"\ntop = "echo"\nformat = 4\n', "echo/modules/echo.ron": MODULE }) });
  await until(() => document.querySelector("#project-name")?.value === "echo", "the echo project open");

  // Simulating, its clock a clock from the start.
  await page.click("#sim-toggle");
  await until(() => document.querySelector("#console-toggle") !== null, "simulating");
  await page.click("#console-toggle");
  await until(() => document.querySelector("#console") !== null, "the console open");
  expect("its lines guessed by name", [await page.inputValue("#console-tx"), await page.inputValue("#console-rx")], ["tx", "rx"]);
  expect("a clock is no line in", await page.locator("#console-rx option").allTextContents(), ["none", "rx"]);
  expect("not attached without a bit", await page.isDisabled("#console-attach"), true);
  expect("nothing to type into yet", await page.isDisabled("#console-input"), true);
  await page.fill("#console-cycles", "4");
  await page.click("#console-attach");
  await until(() => document.querySelector("#console")?.dataset.attached === "yes", "attached");
  expect("the line in idle, high", await page.textContent('#sim [data-input="rx"] [data-act="value"]'), "1");

  // A line typed and sent: queued, then read back as the run goes.
  await page.fill("#console-input", "hello, world");
  await page.press("#console-input", "Enter");
  await until(() => Number(document.querySelector("#console")?.dataset.queued) > 0, "queued");
  expect("13 bytes to send", await page.getAttribute("#console", "data-queued"), "13");
  await page.selectOption("#sim-speed", "0");
  await page.click("#sim-run");
  await until(() => document.querySelector("#console-text")?.textContent === "hello, world\n", "read back", 20000);
  await page.click("#sim-pause");
  expect("all sent", await page.getAttribute("#console", "data-queued"), "0");
  expect("what came back", await page.textContent("#console-text"), "hello, world\n");

  // Closed and opened again: still attached, what it read kept.
  await page.click("#console-close");
  expect("closed", await page.locator("#console").count(), 0);
  await page.click("#console-toggle");
  expect("still attached, its text kept", [await page.getAttribute("#console", "data-attached"), await page.textContent("#console-text")], ["yes", "hello, world\n"]);

  // Cleared, then more.
  await page.click("#console-clear");
  expect("cleared", await page.textContent("#console-text"), "");
  await page.selectOption("#console-ending", { label: "CR LF" });
  await page.fill("#console-input", "ok");
  await page.click("#console-send");
  await page.click("#sim-run");
  await until(() => document.querySelector("#console-text")?.textContent === "ok\r\n", "only the new", 20000);
  await page.click("#sim-pause");

  // Back to time zero: read afresh.
  await page.click("#sim-reset");
  await until(() => document.querySelector("#console-text")?.textContent === "", "reset: read afresh");
  expect("still attached after a reset", await page.getAttribute("#console", "data-attached"), "yes");

  // Detached: the lines left as they are, nothing typed.
  await page.click("#console-detach");
  await until(() => document.querySelector("#console")?.dataset.attached === "no", "detached");
  expect("nothing to type into", await page.isDisabled("#console-input"), true);

  // Remembered for the project: attached again when opened again.
  await page.click("#console-close");
  await page.click("#sim-toggle");
  await page.click("#sim-toggle");
  await until(() => document.querySelector("#console-toggle") !== null, "simulating again");
  await page.click("#console-toggle");
  await until(() => document.querySelector("#console")?.dataset.attached === "yes", "attached again from what was remembered");
  expect("as it was set", [await page.inputValue("#console-tx"), await page.inputValue("#console-rx"), await page.inputValue("#console-cycles")], ["tx", "rx", "4"]);

  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  await server.httpServer.close();
}

if (failures.length > 0) {
  console.log(`console: ${failures.length} failed`);
  for (const failure of failures) {
    console.log(`  ${failure}`);
  }
  process.exit(1);
}
console.log("console: a design's line out read as a UART's bytes and its line in sent typed lines, as the simulation runs; kept through closing, cleared, read afresh after a reset, let go, and attached again for the project");
