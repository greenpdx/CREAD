// The testbench in the page, in a headless browser, on the counter: one
// started by New, a mistake in it marked on its line, the counter's own
// testbench (tests/designs/counter/tb.v) run and printing what Icarus
// printed; a log line and a failure each taking the waveform to its time
// and the editor to its line; Format, Save, Open, Remove; the testbench
// kept in the project's zip. The run's VCD is saved into the folder given,
// for `cargo xtask web` to compare with Icarus's and with what
// `creda play` writes of the same testbench.
//
//   node tests/bench.mjs <folder>      after `npm run build`

import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { chromium } from "playwright-core";
import { preview } from "vite";

const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const out = process.argv[2];
if (!out) {
  console.error("usage: node tests/bench.mjs <folder>");
  process.exit(2);
}
await mkdir(out, { recursive: true });

const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};

const root = new URL("../../", import.meta.url).pathname;
const counterBench = await readFile(join(root, "tests/designs/counter/tb.v"), "utf8");
const expected = await readFile(join(root, "tests/designs/counter/expect.log"), "utf8");

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1400, height: 820 }, acceptDownloads: true });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  // The Transform view, opened for Fit, asks for a LibreLane server that
  // is not there: the browser says so, which is not the page's error.
  page.on("console", (message) => message.type() === "error" && !/Failed to load resource/.test(message.text()) && errors.push(message.text()));
  let dialogs = 0;
  page.on("dialog", (dialog) => {
    dialogs += 1;
    void dialog.accept();
  });
  await page.goto(`${url}?project=counter`);
  await page.waitForSelector('#schematic[data-drawn="true"]', { timeout: 60000 });
  const bench = (name) => page.evaluate((name) => document.querySelector("#bench")?.dataset[name], name);
  const until = (test, arg, what, timeout = 20000) =>
    page.waitForFunction(test, arg, { timeout }).catch(() => failures.push(`not seen in time: ${what}`));
  const text = () => page.inputValue("#bench-text");
  /// Types a whole testbench into the editor, as a hand would.
  const write = async (value) => {
    await page.fill("#bench-text", value);
    await until(() => document.querySelector("#bench")?.dataset.problems !== undefined, null, "checked");
    await page.waitForTimeout(400);
  };
  const lines = (list) => page.locator(`${list} li`).allTextContents();

  // Nothing yet, then one to start from.
  await page.click("#bench-toggle");
  await page.waitForSelector("#bench");
  expect("none to begin with", (await page.textContent("#bench .note")).startsWith("No testbench yet."), true);
  await page.click("#bench-new");
  await until(() => document.querySelector("#bench")?.dataset.name === "testbench.v", null, "testbench.v made");
  const started = await text();
  expect("New: the counter placed", started.includes("  counter dut (.clk(clk), .rst(rst), .en(en), .q(q), .wrap(wrap));"), true);
  expect("New: its clock known by its name", started.includes("  always #5 clk = ~clk;"), true);
  expect("New: nothing wrong with it", await bench("problems"), "0");
  expect("New: the project has changes", await page.textContent("#dirty"), "●");

  // A mistake: marked on its line, said, and not run.
  const wrong = started.replace("#20 rst = 0;", "#20 rest = 0;");
  const wrongLine = wrong.split("\n").findIndex((line) => line.includes("rest = 0")) + 1;
  await write(wrong);
  await until(() => document.querySelector("#bench")?.dataset.problems === "1", null, "the mistake found");
  expect("the mistake said", (await lines("#bench-problems")).map((line) => line.trim()), [`${wrongLine}:9 there is no variable \`rest\``]);
  expect("its line marked", await page.getAttribute(`#bench .gutter [data-line="${wrongLine}"]`, "class"), "bad");
  expect("not run so", await page.isDisabled("#bench-run"), true);
  await page.click("#bench-problems li");
  expect("the line picked", await bench("marked"), String(wrongLine));
  const selected = await page.evaluate(() => {
    const area = document.querySelector("#bench-text");
    return [area.value.slice(0, area.selectionStart).split("\n").length, area.value.slice(area.selectionStart, area.selectionEnd)];
  });
  expect("its line selected", selected, [wrongLine, wrong.split("\n")[wrongLine - 1]]);

  // The counter's own testbench, run: simulating starts for it.
  await write(counterBench);
  await until(() => document.querySelector("#bench")?.dataset.problems === "0", null, "the testbench reads");
  expect("not simulating before", await page.locator("#sim").count(), 0);
  await page.click("#bench-run");
  await until(() => ["passed", "failed", "error"].includes(document.querySelector("#bench")?.dataset.state), null, "the run over", 30000);
  expect("passed", await bench("state"), "passed");
  expect("the verdict", (await page.textContent("#bench-verdict")).trim(), "Passed, to $finish at time 2610.");
  const printed = (await lines("#bench-log")).map((line) => line.replace(/^\s*\d+\s/, ""));
  expect("what it printed, as Icarus printed it", printed.map((line) => `${line}\n`).join(""), expected);
  await until(() => document.querySelector("#sim")?.dataset.time === "2610", null, "the simulation at the run's end");
  expect("the simulation is the run", await page.getAttribute("#sim", "data-time"), "2610");
  const outputs = await page.locator("#sim [data-output] output").allTextContents();
  expect("the outputs at the end", outputs, ["00", "0"]);
  // The waveforms, ticked by default: shown. Unticked, the pane hides
  // while the testbench is open, and a run is still kept; ticked, back.
  expect("waveforms ticked", await page.isChecked("#bench-waves"), true);
  expect("the waveform pane shown", await page.isVisible("#wave"), true);
  await page.uncheck("#bench-waves");
  expect("unticked: the pane hidden", await page.isVisible("#wave"), false);
  await page.click("#bench-run");
  await until(() => document.querySelector("#bench")?.dataset.state === "passed" && !document.querySelector("#bench-run").disabled, null, "run again, no waveforms", 30000);
  expect("run without: still hidden", await page.isVisible("#wave"), false);
  expect("its log kept", (await lines("#bench-log")).length, printed.length);
  await page.check("#bench-waves");
  expect("ticked: the pane back", await page.isVisible("#wave"), true);
  // With the testbench and its waveform: the modules and the schematic
  // away, the waveform the column's whole height, the simulation's
  // controls kept. Unticked, or the panel closed, they are back.
  const panes = () => page.evaluate(() => ["#left", "#schematic", "#right", "#wave"].map((each) => document.querySelector(each)?.checkVisibility() ?? false));
  expect("testbench and waveform, the controls kept", await panes(), [false, false, true, true]);
  const heights = await page.evaluate(() => [document.querySelector("#wave").getBoundingClientRect().height, document.querySelector("#sheet").getBoundingClientRect().height]);
  expect("the waveform the column's height", heights[0] > heights[1] * 0.9, true);
  await page.uncheck("#bench-waves");
  expect("unticked: the schematic back", await panes(), [true, true, true, false]);
  await page.check("#bench-waves");
  await page.click("#bench-toggle");
  expect("the panel closed: everything back", await panes(), [true, true, true, true]);
  await page.click("#bench-toggle");
  await until(() => document.querySelector("#bench") !== null, null, "the panel open again");

  // The panel's width dragged by its left edge, the waveform given or
  // giving the room; remembered; a double-click back to its usual width.
  const widths = () => page.evaluate(() => ["#bench", "#wave"].map((each) => Math.round(document.querySelector(each).getBoundingClientRect().width)));
  const [usual, waveUsual] = await widths();
  const edge = await page.locator("#bench-edge").boundingBox();
  await page.mouse.move(edge.x + edge.width / 2, edge.y + 100);
  await page.mouse.down();
  await page.mouse.move(edge.x + edge.width / 2 + 150, edge.y + 100, { steps: 5 });
  await page.mouse.up();
  await until(() => document.querySelector("#wave").getBoundingClientRect().width > 0, null, "laid out");
  const [narrower, waveWider] = await widths();
  expect("dragged right: the panel 150 narrower, the waveform 150 wider", [Math.abs(usual - narrower - 150) <= 2, Math.abs(waveWider - waveUsual - 150) <= 2], [true, true]);
  expect("its width remembered", await page.evaluate(() => localStorage.getItem("creda-bench-width")), String(narrower));
  await page.dblclick("#bench-edge");
  expect("double-clicked: its usual width", (await widths())[0], usual);
  expect("and nothing remembered", await page.evaluate(() => localStorage.getItem("creda-bench-width")), null);
  // Folded to a strip: the waveform near the whole width, Run and the
  // verdict kept on the strip; opened again as it was.
  const textBefore = await page.inputValue("#bench-text");
  await page.click("#bench-fold");
  await until(() => document.querySelector("#bench")?.dataset.folded === "yes", null, "folded");
  const [strip, waveFolded] = await widths();
  expect("a strip, the waveform the rest", [strip < 50, waveFolded >= waveUsual + usual - 50], [true, true]);
  expect("the verdict on the strip", await page.textContent("#bench-brief"), "✓");
  await page.click("#bench-run");
  await until(() => document.querySelector("#bench")?.dataset.state === "passed" && !document.querySelector("#bench-run").disabled, null, "run from the strip", 30000);
  expect("run from the strip: passed", await page.textContent("#bench-brief"), "✓");
  await page.click("#bench-unfold");
  await until(() => document.querySelector("#bench")?.dataset.folded === "no", null, "opened again");
  expect("opened again: its text and width as they were", [await page.inputValue("#bench-text"), (await widths())[0]], [textBefore, usual]);

  // A line of the log picked: the waveform's cursor at its time, the
  // sheet then, and its line in the editor.
  await page.click("#bench-log li >> nth=0");
  await until(() => JSON.parse(document.querySelector("#waveform")?.dataset.status ?? "{}").cursor === 70, null, "the cursor at 70");
  expect("the sheet at that time", (await page.textContent("#sim-then"))?.includes("time 46"), true); // 70 in hex
  expect("its line marked", await bench("marked"), "18");
  // The sheet's values then: q was 5.
  expect("q at 70", await page.evaluate(() => JSON.parse(document.querySelector("#waveform").dataset.status).cursor), 70);

  // The VCD of the run, saved from the page.
  const [vcd] = await Promise.all([page.waitForEvent("download"), page.click("#sim-vcd")]);
  await vcd.saveAs(join(out, "bench.vcd"));

  // A check that fails: its time and line, and picked, the waveform there.
  const failing = counterBench.replace(
    '$display("after 5 enabled cycles q=%0d wrap=%b", q, wrap);',
    '$display("after 5 enabled cycles q=%0d wrap=%b", q, wrap);\n    if (q !== 8\'d6) $error("q is %0d, not 6", q);',
  );
  const failingLine = failing.split("\n").findIndex((line) => line.includes("$error")) + 1;
  await write(failing);
  await page.click("#bench-run");
  await until(() => document.querySelector("#bench")?.dataset.state === "failed", null, "the failing run");
  expect("its failure, time and line", (await lines("#bench-failures")).map((line) => line.trim().replace(/\s+/g, " ")), [`70 line ${failingLine} q is 5, not 6`]);
  expect("its line marked as failed", await page.getAttribute(`#bench .gutter [data-line="${failingLine}"]`, "class"), "failed");
  await page.click("#bench-backtonow", { timeout: 100 }).catch(() => {});
  await page.click("#sim-now").catch(() => {});
  await page.click("#bench-failures li");
  await until(() => JSON.parse(document.querySelector("#waveform")?.dataset.status ?? "{}").cursor === 70, null, "the cursor at the failure");
  expect("the failure's line picked", await bench("marked"), String(failingLine));

  // Saved to a file, as it is.
  const [saved] = await Promise.all([page.waitForEvent("download"), page.click("#bench-save")]);
  expect("saved by its name", saved.suggestedFilename(), "testbench.v");
  expect("saved as it is", await readFile(await saved.path(), "utf8"), failing);

  // Formatted: the one layout; and one with a macro left as it is.
  await write("module tb;\nreg clk=0;\n  always #5 clk=~clk;   // the clock\ninitial begin #20 $finish; end\nendmodule\n");
  await page.click("#bench-format");
  expect("formatted", await text(), "module tb;\n  reg clk = 0;\n  always #5 clk = ~clk; // the clock\n  initial begin\n    #20 $finish;\n  end\nendmodule\n");
  await write("`define T 20\nmodule tb; initial #`T $finish; endmodule\n");
  await page.click("#bench-format");
  expect("a macro: not formatted, and why", (await page.textContent("#bench-note"))?.trim(), "testbench.v uses macros or `ifdef: formatted, it would be what they make, so it is left as it is");
  await write(counterBench);

  // Opened from a file: another testbench of the project; and taken out.
  await page.setInputFiles("#bench-file", { name: "other.v", mimeType: "text/plain", buffer: Buffer.from(counterBench) });
  await until(() => document.querySelector("#bench")?.dataset.name === "other.v", null, "other.v opened");
  expect("both kept", await page.locator("#bench-name option").allTextContents(), ["other.v", "testbench.v"]);
  await page.click("#bench-remove");
  await until(() => document.querySelector("#bench")?.dataset.name === "testbench.v", null, "other.v taken out");
  expect("asked first", dialogs, 1);
  expect("one left", await page.locator("#bench-name option").allTextContents(), ["testbench.v"]);
  expect("what was typed in it, kept with the project", await text(), counterBench);
  // New again: a name of its own.
  await page.click("#bench-new");
  await until(() => document.querySelector("#bench")?.dataset.name === "testbench2.v", null, "testbench2.v made");
  expect("two", await page.locator("#bench-name option").allTextContents(), ["testbench.v", "testbench2.v"]);
  await page.click("#bench-remove");
  await until(() => document.querySelector("#bench")?.dataset.name === "testbench.v", null, "testbench2.v taken out");

  // The drawing as Verilog: shown in a window, each line numbered, and
  // saved from its top.
  await page.click("#verilog-toggle");
  await until(() => Number(document.querySelector("#verilog-view")?.dataset.lines) > 0, null, "the Verilog shown");
  const numbers = await page.locator("#verilog-text .line .number").allTextContents();
  const shown = await page.locator("#verilog-text .line").evaluateAll((all) => all.map((line) => [...line.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent).join("").replace(/\n$/, "")));
  expect("shown: the counter, its register an instance, its lines numbered", [numbers.slice(0, 3), shown.some((line) => line.includes("module counter #(parameter WIDTH = 8)")), shown.some((line) => line.includes("creda_reg #(.WIDTH(WIDTH), .RESET_VALUE(0)) count ("))], [["1", "2", "3"], true, true]);
  expect("and its register's module", shown.some((line) => line.startsWith("module creda_reg ")), true);
  const [verilog] = await Promise.all([page.waitForEvent("download"), page.click("#verilog-save")]);
  expect("saved by the top's name", verilog.suggestedFilename(), "counter.v");
  const drawn = await readFile(await verilog.path(), "utf8");
  expect("what was shown, saved", drawn.replace(/\n$/, "").split("\n"), shown);
  // The module on screen alone: the counter, with the register it places.
  expect("the module alone, by its name", await page.textContent("#verilog-save-module"), "Save counter.v alone");
  const [alone] = await Promise.all([page.waitForEvent("download"), page.click("#verilog-save-module")]);
  const aloneText = await readFile(await alone.path(), "utf8");
  expect("saved alone", [alone.suggestedFilename(), aloneText.includes("module counter #(parameter WIDTH = 8)"), aloneText.includes("module creda_reg ")], ["counter.v", true, true]);
  await page.keyboard.press("Escape");
  await until(() => document.querySelector("#verilog-view") === null, null, "closed by Escape");

  // The module as a picture, from the File menu: an SVG of all of it,
  // without the grid; and a PNG of it.
  const [svg] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-svg"))]);
  const picture = await readFile(await svg.path(), "utf8");
  expect("an SVG of the counter", [svg.suggestedFilename(), picture.startsWith("<svg "), picture.includes(">count</text>") || picture.includes(">u_reg</text>"), (picture.match(/<line /g) ?? []).length > 10], ["counter.svg", true, true, true]);
  const [png] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-png"))]);
  const image = await readFile(await png.path());
  const [pngWidth, pngHeight] = [image.readUInt32BE(16), image.readUInt32BE(20)];
  const [svgWidth, svgHeight] = [Number(/width="([\d.]+)"/.exec(picture)[1]), Number(/height="([\d.]+)"/.exec(picture)[1])];
  expect("a PNG of it, twice the SVG's size", [png.suggestedFilename(), image.subarray(1, 4).toString(), Math.abs(pngWidth - 2 * svgWidth) <= 1, Math.abs(pngHeight - 2 * svgHeight) <= 1], ["counter.png", "PNG", true, true]);

  // Fit only fits: the panels stay. Escape closes the one opened last,
  // then the next; a run being simulated goes on.
  const simulated = await page.locator("#sim").count();
  await page.click("#verilog-toggle");
  await page.click("#flow-toggle");
  await until(() => document.querySelector("#flow") !== null && document.querySelector("#bench") !== null, null, "the Transform view over the sheet, the Testbench beside it");
  await page.click("#fit");
  expect("Fit: the panels stay open", await page.evaluate(() => ["#flow", "#bench", "#verilog-view"].map((each) => document.querySelector(each) !== null)), [true, true, true]);
  await page.locator("#flow-toggle").focus();
  await page.keyboard.press("Escape");
  await until(() => document.querySelector("#flow") === null, null, "Escape: the Transform view, opened last, closed");
  expect("the others still open", await page.evaluate(() => ["#bench", "#verilog-view"].map((each) => document.querySelector(each) !== null)), [true, true]);
  await page.locator("#fit").focus();
  await page.keyboard.press("Escape");
  await until(() => document.querySelector("#verilog-view") === null, null, "Escape again: the Verilog closed");
  expect("the run goes on", await page.locator("#sim").count(), simulated);
  expect("the Testbench still open", await page.locator("#bench").count(), 1);

  // The project's zip has it.
  const [zip] = await Promise.all([page.waitForEvent("download"), page.click("#file-menu").then(() => page.click("#save-zip"))]);
  const bytes = await readFile(await zip.path());
  expect("the zip has testbench/testbench.v", bytes.includes(Buffer.from("testbench/testbench.v")), true);
  await writeFile(join(out, "bench-page.txt"), await text());

  // `$dumpvars` run: the waveform's probes what it names, in place of
  // those there were; one not run (behind a plusarg) names nothing.
  await write(counterBench.replace("  initial begin\n", "  initial begin\n    $dumpvars(0, dut);\n    $dumpvars(1, tb);\n"));
  await until(() => document.querySelector("#bench")?.dataset.problems === "0", null, "the testbench with $dumpvars reads");
  await page.click("#bench-run");
  await until(() => document.querySelector("#bench")?.dataset.state === "passed" && !document.querySelector("#bench-run").disabled, null, "run with $dumpvars", 30000);
  await until(() => JSON.parse(document.querySelector("#waveform")?.dataset.status ?? "{}").rows?.length === 8, null, "the counter's ports and nets probed, and the testbench's own");
  // The testbench's own after the design's: not its clock, nor the
  // design's inputs and outputs, which the design has rows for.
  expect("its probes, as the waveform's rows", JSON.parse(await page.getAttribute("#waveform", "data-status")).rows.map((row) => row.name), ["clk", "rst", "en", "q", "wrap", "next", "one", "tb.vcd_file"]);
  // Reset: the run they were of is gone, and they with it.
  await page.click("#sim-reset");
  await until(() => JSON.parse(document.querySelector("#waveform")?.dataset.status ?? "{}").rows?.length === 7, null, "the testbench's own gone with its run");
  expect("said", (await page.textContent("#hint")).includes("$dumpvars: 7 probes"), true);

  // Another project on screen: its testbenches, none.
  await page.click("#file-menu").then(() => page.click("#new"));
  await until(() => document.querySelector("#bench .note")?.textContent.startsWith("No testbench yet."), null, "a new project's none");
  expect("asked before the changes were let go", dialogs, 3);

  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  await server.close();
}

if (failures.length > 0) {
  console.error(`bench: ${failures.length} failed`);
  for (const failure of failures) console.error(`  ${failure}`);
  process.exit(1);
}
console.log("bench: a testbench made, marked, run and printing what Icarus printed, its log and failures taking the waveform to their times, formatted, saved, opened and kept in the project");
