// The Verilog blocks, in a headless browser: on the project kept with the
// application (`?project=vblock`), whose `store` is a Verilog block placed
// twice. Its Verilog edited: imported again, its pins where they were put,
// still wired, still a circuit; Verilog that does not read refused, said,
// nothing changed; deleting it refused while it is placed. Put in the
// library of this browser; a Verilog file added to it; placed from it into
// the project; edited there; kept across a reload; carried out as a file
// and back after being deleted.
//
//   node tests/blocks.mjs      after `npm run build`

import { readFileSync } from "node:fs";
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
const url = `http://127.0.0.1:${server.httpServer.address().port}/?project=vblock`;
const browser = await chromium.launch({ executablePath });
try {
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 }, acceptDownloads: true });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("dialog", (dialog) => void dialog.accept());
  const open = async () => {
    await page.goto(url);
    await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 15000 });
  };
  await open();
  const until = async (test, arg, what) => {
    try {
      await page.waitForFunction(test, arg, { timeout: 5000 });
    } catch {
      failures.push(`waited for ${what}`);
    }
  };
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const hint = async () => [await page.textContent("#hint"), await page.getAttribute("#hint", "class")];
  const problems = () => page.locator("#problems li:not(.none)").allTextContents();
  const listed = (where) => page.locator(`${where} li[data-block]`).evaluateAll((all) => all.map((item) => item.dataset.block));
  const act = async (where, block, what) => {
    await page.click(`${where} li[data-block="${block}"] [data-act="${what}"]`);
    await settled();
  };
  const panel = async () => {
    if ((await page.locator("#blocks").count()) === 0) {
      await page.click("#blocks-toggle");
    }
    await page.waitForSelector("#blocks", { timeout: 5000 }).catch(() => {});
  };
  const pins = async () => ({
    left: await page.locator('#block-designer .pin[data-side="left"]').evaluateAll((all) => all.map((pin) => pin.dataset.pin)),
    right: await page.locator('#block-designer .pin[data-side="right"]').evaluateAll((all) => all.map((pin) => pin.dataset.pin)),
  });

  // ---- The project's ----

  await panel();
  expect("the project's blocks", await listed("#blocks-project"), ["store"]);
  expect("the library, empty in a new browser", await listed("#blocks-library"), []);

  // Its pins put, from the panel: rdata on the left.
  await act("#blocks-project", "store", "pins");
  await page.click('#block-designer .pin[data-pin="rdata"]');
  await page.click("#block-left");
  await settled();
  await page.click("#block-close");
  await settled();

  // Its Verilog edited: a comment more, imported again.
  await panel();
  await act("#blocks-project", "store", "edit");
  const source = await page.inputValue("#block-editor-text");
  expect("its Verilog to edit", source.includes("module store"), true);
  await page.fill("#block-editor-text", `// Kept in the library.\n${source}`);
  await page.click("#block-editor-save");
  await settled();
  const [said, bad] = await hint();
  expect("imported again", [said.startsWith("imported `store` as the block `store`"), bad], [true, ""]);
  expect("the editor closed", await page.locator("#block-editor").count(), 0);
  expect("still wired, still a circuit", await problems(), []);
  await act("#blocks-project", "store", "pins");
  expect("its pins where they were put", await pins(), { left: ["clk", "we", "waddr", "wdata", "raddr", "rdata"], right: [] });
  await page.click("#block-close");
  await settled();

  // Verilog that does not read: refused, said, nothing changed.
  await panel();
  await act("#blocks-project", "store", "edit");
  await page.fill("#block-editor-text", "module store (input a);\n  assign = a;\nendmodule\n");
  await page.click("#block-editor-save");
  await settled();
  expect("refused, where", (await page.textContent("#block-editor-problem"))?.includes(":2:"), true);
  await page.click("#block-editor-cancel");
  await settled();

  // Not deleted while it is placed.
  await act("#blocks-project", "store", "delete");
  const [refused, how] = await hint();
  expect("deleting it refused", [refused.includes("is used in `vblock`"), how], [true, "refused"]);
  expect("still there", await listed("#blocks-project"), ["store"]);

  // ---- The library ----

  await act("#blocks-project", "store", "library");
  await until(() => document.querySelectorAll('#blocks-library li[data-block]').length === 1, null, "store in the library");
  expect("in the library", await listed("#blocks-library"), ["store"]);
  // A Verilog file added to it.
  const wide = "module wide (input [7:0] a_rather_long_input_name, input clock_enable, output [15:0] an_even_longer_output_name, output done);\n  assign an_even_longer_output_name = {8'b0, a_rather_long_input_name};\n  assign done = clock_enable;\nendmodule\n";
  await page.setInputFiles("#library-file", { name: "wide.v", mimeType: "text/plain", buffer: Buffer.from(wide) });
  await until(() => document.querySelectorAll('#blocks-library li[data-block]').length === 2, null, "wide in the library");
  expect("a file added", await listed("#blocks-library"), ["store", "wide"]);
  // One that does not read: said, not added.
  await page.setInputFiles("#library-file", { name: "broken.v", mimeType: "text/plain", buffer: Buffer.from("module broken (input a);\n  assign = a;\nendmodule\n") });
  await settled();
  expect("a file that does not read refused", (await hint())[1], "refused");
  expect("not added", await listed("#blocks-library"), ["store", "wide"]);

  // Placed from it: brought into the project, and in hand.
  await act("#blocks-library", "wide", "place");
  expect("in the project", await page.locator("#modules li[data-module]").evaluateAll((all) => all.map((item) => item.dataset.module)), ["store", "vblock", "wide"]);
  expect("in hand, the panel closed", [await page.locator("#blocks").count(), JSON.parse(await page.getAttribute("#schematic", "data-status")).tool], [0, "wide"]);
  await page.keyboard.press("Escape");
  await settled();
  // Edited in the library.
  await panel();
  await act("#blocks-library", "wide", "edit");
  await page.fill("#block-editor-text", `// wider\n${wide}`);
  await page.click("#block-editor-save");
  await settled();
  expect("saved in the library", (await hint())[0], "`wide` saved in the library");
  // Placed again: the project's has other Verilog now, so refused.
  await act("#blocks-library", "wide", "place");
  expect("not placed over the project's own", (await hint())[0].startsWith("the project has a block `wide` already, with other Verilog"), true);

  // Kept across a reload, in this browser.
  await open();
  await panel();
  // The library is read back from the browser after the page opens.
  await until(() => document.querySelectorAll("#blocks-library li[data-block]").length === 2, null, "the library read back");
  expect("kept", await listed("#blocks-library"), ["store", "wide"]);

  // Carried out as a file; deleted; brought back.
  const [file] = await Promise.all([page.waitForEvent("download"), page.click("#library-export")]);
  expect("by its name", file.suggestedFilename(), "creda-library.json");
  const carried = readFileSync(await file.path(), "utf8");
  const kept = JSON.parse(carried);
  expect("the blocks in it, their pins", [kept.blocks.map((block) => block.name), kept.blocks[0].pins.at(-1)], [["store", "wide"], { name: "rdata", side: "left" }]);
  await act("#blocks-library", "store", "delete");
  await act("#blocks-library", "wide", "delete");
  await until(() => document.querySelectorAll('#blocks-library li[data-block]').length === 0, null, "the library emptied");
  await page.setInputFiles("#library-import-file", { name: "creda-library.json", mimeType: "application/json", buffer: Buffer.from(carried) });
  await until(() => document.querySelectorAll('#blocks-library li[data-block]').length === 2, null, "the library back");
  expect("brought back", await listed("#blocks-library"), ["store", "wide"]);
  await page.setInputFiles("#library-import-file", { name: "other.json", mimeType: "application/json", buffer: Buffer.from("{\"some\": 1}") });
  await settled();
  expect("a file not a library refused", await hint(), ["other.json: not a library of CReda's", "refused"]);

  expect("no errors on the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("blocks: a project's Verilog block edited, its pins and wiring kept, refusals said; the library of this browser filled, placed from, edited, kept across a reload, exported and imported");
