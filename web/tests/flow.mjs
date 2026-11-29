// The Flow view, in a headless browser, against a stand-in for the
// LibreLane server that answers as it does, cross-origin, with CORS and
// `Cross-Origin-Resource-Policy`, as the page under COOP and COEP needs:
// the runs listed and filtered, one picked, its summary and reports, its
// log by steps followed to its end and no further, its file index with a
// text file and a picture opened, files ticked and downloaded as a zip,
// a run deleted, and a server that does not answer said so.
//
//   node tests/flow.mjs [screenshot.png]      after `npm run build`

import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

// ---- the stand-in server ----

const ADDER = {
  id: "694d90c1048c",
  name: "adder4 named test",
  design_name: "top",
  pdk: "sky130A",
  status: "succeeded",
  submitted_by: "anonymous",
  created: 1795919234.5,
  runtime_s: 26.5,
  size_bytes: 4300000,
  metrics: {
    design__instance__count__stdcell: 124,
    design__instance__area: 6761.48,
    timing__setup__ws: 1.8879636,
    timing__hold__ws: 4.2535363,
    power__total: 2.99377e-5,
    route__drc_errors: 0,
    magic__drc_error__count: 0,
    design__lvs_error__count: 0,
    antenna__violating__nets: 0,
  },
  timing: {
    setup_ws: 1.8879636,
    hold_ws: 4.2535363,
    corners: {
      nom_tt_025C_1v80: { setup_ws: 3.747, setup_tns: 0, setup_vio: 0, hold_ws: 4.518, hold_tns: 0, hold_vio: 0 },
      max_ss_100C_1v60: { setup_ws: 1.888, setup_tns: 0, setup_vio: 0, hold_ws: 5.2, hold_tns: 0, hold_vio: 0 },
    },
  },
};
const BROKEN = { id: "0badc0ffee00", name: "", design_name: "alu", pdk: "sky130A", status: "failed", error: "Yosys: syntax error", runtime_s: 3 };
let runs = [ADDER, BROKEN];

// A PNG of one pixel.
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==", "base64");
const FILES = {
  "flow.log": "the whole log\n",
  "job.json": '{"design_name": "top"}\n',
  "project/src/adder4.v": "module top(input [3:0] a, b, output [4:0] s);\n  assign s = a + b;\nendmodule\n",
  // As LibreLane writes it, with Python's bare Infinity for a slack with no path.
  "project/runs/run/final/metrics.json": JSON.stringify({ ...ADDER.metrics, "timing__setup__ws__corner:nom_tt_025C_1v80": 3.747, design__die__bbox: "0.0 0.0 100.0 100.0" }).replace(/}$/, ', "timing__setup_r2r__ws": Infinity, "clock__skew__worst_hold": -Infinity, "note": "Infinity, NaN"}'),
  "project/runs/run/final/render/top.png": PNG,
  "project/runs/run/final/gds/top.gds": Buffer.from([0, 6, 0, 2, 0, 0x80, 0xff, 0xfe]),
  "reports/synthesis/stat.rpt": "Number of cells: 124\n",
  "reports/timing/summary.rpt": "worst setup slack 1.888\n",
};
const OUTPUTS = { gds: "project/runs/run/final/gds/top.gds", metrics: "project/runs/run/final/metrics.json", render: "project/runs/run/final/render/top.png" };
const LOG = [
  "LibreLane 3.0.17",
  "[12:00:00] Running 'Verilator.Lint' at 'runs/run/01-verilator-lint'…",
  "lint ok",
  "[WARNING] a warning here",
  "[12:00:02] Running 'Yosys.Synthesis' at 'runs/run/06-yosys-synthesis'…",
  "124 cells",
  "ABC: Error: The network is combinational.",
  "[ERROR] an error, for the test",
  "[12:00:09] Running 'OpenROAD.DetailedRouting' at 'runs/run/38-openroad-detailedrouting'…",
  "routed",
];

const asked = [];
const isolated = { "Access-Control-Allow-Origin": "*", "Access-Control-Allow-Headers": "Authorization, Content-Type", "Access-Control-Allow-Methods": "GET, POST, DELETE, OPTIONS", "Cross-Origin-Resource-Policy": "cross-origin" };
const stand = createServer((request, response) => {
  const url = new URL(request.url, "http://here");
  const send = (status, body, type = "application/json") => {
    response.writeHead(status, { ...isolated, "Content-Type": type });
    response.end(typeof body === "string" || Buffer.isBuffer(body) ? body : JSON.stringify(body));
  };
  if (request.method === "OPTIONS") return send(204, "");
  asked.push(`${request.method} ${url.pathname}${url.search}`);
  const parts = url.pathname.split("/").slice(1);
  if (parts[0] !== "api" || parts[1] !== "runs") return send(404, { error: "not found" });
  if (parts.length === 2) {
    const status = url.searchParams.get("status");
    return send(200, runs.filter((run) => !status || run.status === status));
  }
  const run = runs.find((each) => each.id === parts[2]);
  if (!run) return send(404, { error: "no such run" });
  if (parts.length === 3 && request.method === "DELETE") {
    runs = runs.filter((each) => each !== run);
    return send(200, { deleted: run.id });
  }
  if (parts.length === 3) return send(200, run);
  if (parts[3] === "outputs") return send(200, run === ADDER ? OUTPUTS : {});
  if (parts[3] === "log") {
    response.writeHead(200, { ...isolated, "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
    // The lines in pieces, a little apart, as a run's log comes.
    let at = 0;
    const next = () => {
      if (at < LOG.length) {
        response.write(`data: ${LOG[at]}\n\n`);
        at += 1;
        setTimeout(next, 15);
      } else {
        response.end("event: end\ndata: [job succeeded]\n\n");
      }
    };
    // A browser connects again soon after a log ends, unless the page
    // closes it: soon enough here to be seen.
    response.write("retry: 50\n: ping\n\n");
    next();
    return undefined;
  }
  if (parts[3] === "files" && parts.length === 4) {
    const prefix = url.searchParams.get("prefix") ?? "";
    return send(
      200,
      Object.entries(FILES)
        .filter(([path]) => path.startsWith(prefix))
        .map(([path, data]) => ({ path, size: Buffer.byteLength(data), mtime: 1795919260 })),
    );
  }
  if (parts[3] === "files") {
    const path = parts.slice(4).map(decodeURIComponent).join("/");
    if (!(path in FILES)) return send(404, { error: "no such file" });
    return send(200, FILES[path], "application/octet-stream");
  }
  return send(404, { error: "not found" });
});
await new Promise((done) => stand.listen(0, "127.0.0.1", done));
const standUrl = `http://127.0.0.1:${stand.address().port}`;

// ---- the page ----

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
const url = `http://127.0.0.1:${server.httpServer.address().port}/?flow=${encodeURIComponent(standUrl)}`;
const browser = await chromium.launch({ executablePath });
try {
  const page = await browser.newPage({ viewport: { width: 1400, height: 800 }, acceptDownloads: true });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && !/Failed to load resource/.test(message.text()) && errors.push(message.text()));
  let dialogs = 0;
  page.on("dialog", (dialog) => {
    dialogs += 1;
    void dialog.accept();
  });
  await page.goto(url);
  const data = (selector) => page.evaluate((selector) => ({ ...document.querySelector(selector)?.dataset }), selector);
  const until = (test, what, timeout = 10000) =>
    page.waitForFunction(test, undefined, { timeout }).catch(() => {
      failures.push(`not seen in time: ${what}`);
    });

  await until(() => document.querySelector("#flow")?.dataset.runs === "2", "two runs listed");
  expect("isolated, so the simulator's worker may share memory", await page.evaluate(() => crossOriginIsolated), true);
  expect("the light", await page.locator("#flow-light").getAttribute("class"), "ok");
  expect(
    "the runs, newest first",
    await page.locator("#flow-list li").evaluateAll((items) => items.map((item) => item.dataset.id)),
    [ADDER.id, BROKEN.id],
  );

  // Filtered by status: the server asked, not the list cut here.
  await page.selectOption("#flow-filter-status", "failed");
  await until(() => document.querySelector("#flow")?.dataset.runs === "1", "one failed run");
  expect("asked by status", asked.includes("GET /api/runs?status=failed&limit=200"), true);
  await page.selectOption("#flow-filter-status", "");
  await until(() => document.querySelector("#flow")?.dataset.runs === "2", "both again");

  // The adder picked: its summary.
  await page.click(`#flow-list li[data-id="${ADDER.id}"]`);
  await until(() => document.querySelector("#flow-metrics") !== null, "all the metrics");
  expect("the verdict", (await page.textContent("#flow-verdict")).trim(), "Clean: no DRC, LVS or antenna errors, and timing met");
  const numbers = await page.locator("#flow-numbers tr").evaluateAll((rows) => rows.map((row) => [row.querySelector("th").textContent, row.querySelector("td").textContent]));
  expect("the numbers, as the command line says them", numbers.slice(0, 4), [
    ["cells", "124"],
    ["cell area, um^2", "6761.4800"],
    ["worst setup slack, ns", "1.8880"],
    ["worst hold slack, ns", "4.2535"],
  ]);
  expect("power", numbers.find(([said]) => said === "power, W"), ["power, W", "2.994e-5"]);
  expect("corners", await page.locator("#flow-corners tbody tr").count(), 2);
  expect(
    "the reports",
    await page.locator("#flow-reports li button").allTextContents(),
    ["synthesis/stat.rpt", "timing/summary.rpt"],
  );
  expect("all the metrics, Infinity too", await page.locator("#flow-metrics tr").count(), Object.keys(ADDER.metrics).length + 5);
  await page.fill("#flow-metric-filter", "r2r");
  expect("Infinity as it is", await page.locator("#flow-metrics td").allTextContents(), ["Infinity"]);
  await page.fill("#flow-metric-filter", "note");
  expect("a string with the words in it, as it is", await page.locator("#flow-metrics td").allTextContents(), ["Infinity, NaN"]);
  await page.fill("#flow-metric-filter", "corner:nom_tt");
  expect("the metrics filtered", await page.locator("#flow-metrics th").allTextContents(), ["timing__setup__ws__corner:nom_tt_025C_1v80"]);
  await until(() => document.querySelector("#flow-picture")?.naturalWidth === 1, "the picture in the summary");
  expect("the outputs asked, not searched for", asked.includes(`GET /api/runs/${ADDER.id}/outputs`), true);

  // A report opened from the summary: the file index, at that file.
  await page.click('#flow-reports button:text("synthesis/stat.rpt")');
  await until(() => document.querySelector("#flow-viewer")?.dataset.path === "reports/synthesis/stat.rpt", "the report opened");
  expect("the report's text", await page.textContent("#flow-viewer pre"), FILES["reports/synthesis/stat.rpt"]);
  expect("its folder open in the tree", await page.locator('#flow-tree li[data-path="reports/synthesis/stat.rpt"]').count(), 1);

  // The log: followed to its end, by steps, once.
  await page.click('#flow-tabs [data-tab="log"]');
  await until(() => document.querySelector("#flow-log")?.dataset.state === "ended", "the log to its end");
  const { state, lines, steps, errors: errorCount } = await data("#flow-log");
  expect("the log", { state, lines, steps, errors: errorCount }, { state: "ended", lines: String(LOG.length), steps: "4", errors: "1" });
  expect(
    "the steps",
    await page.locator("#flow-log details").evaluateAll((all) => all.map((step) => step.dataset.step)),
    ["(before the first step)", "Verilator.Lint", "Yosys.Synthesis", "OpenROAD.DetailedRouting"],
  );
  expect(
    "open: the last step, and the one with an error",
    await page.locator("#flow-log details").evaluateAll((all) => all.map((step) => step.open)),
    [false, false, true, true],
  );
  expect("the error marked", await page.locator("#flow-log span.error").allTextContents(), ["[ERROR] an error, for the test"]);
  await page.click('#flow-log details[data-step="Verilator.Lint"] summary');
  await until(() => document.querySelector('#flow-log details[data-step="Verilator.Lint"] pre') !== null, "a step's lines drawn when opened");
  expect("a step opened by hand", await page.locator('#flow-log details[data-step="Verilator.Lint"] span.warning').allTextContents(), ["[WARNING] a warning here"]);
  await page.waitForTimeout(500);
  expect("the log asked for once: not again when it ended", asked.filter((line) => line.endsWith("/log")).length, 1);

  // The file index: folders, a file read, a picture, a file that is not text.
  await page.click('#flow-tabs [data-tab="files"]');
  await page.click('#flow-tree li[data-path="project/"] button');
  await page.click('#flow-tree li[data-path="project/src/"] button');
  await page.click('#flow-tree li[data-path="project/src/adder4.v"] button');
  await until(() => document.querySelector("#flow-viewer")?.dataset.path === "project/src/adder4.v", "the Verilog opened");
  expect("the Verilog", await page.textContent("#flow-viewer pre"), FILES["project/src/adder4.v"]);
  await page.click('#flow-tree li[data-path="project/runs/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/final/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/final/render/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/final/render/top.png"] button');
  await until(() => document.querySelector("#flow-viewer img")?.complete && document.querySelector("#flow-viewer img").naturalWidth === 1, "the picture drawn");
  await page.click('#flow-tree li[data-path="project/runs/run/final/gds/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/final/gds/top.gds"] button');
  await until(() => document.querySelector("#flow-viewer")?.dataset.kind === "binary", "the GDS said not text");

  // Files ticked, a folder and a file, and downloaded as one zip.
  await page.check('#flow-tree li[data-path="reports/"] input');
  await page.check('#flow-tree li[data-path="project/runs/run/final/gds/top.gds"] input');
  expect("what the button says", (await page.textContent("#flow-download")).trim(), "Download 3 (53 B)");
  const [saved] = await Promise.all([page.waitForEvent("download"), page.click("#flow-download")]);
  const folder = mkdtempSync(join(tmpdir(), "creda-flow-"));
  const zip = join(folder, saved.suggestedFilename());
  await saved.saveAs(zip);
  expect("the zip's name", saved.suggestedFilename(), `adder4_named_test-${ADDER.id}.zip`);
  const inside = JSON.parse(
    execFileSync("python3", ["-I", "-c", "import json,sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); print(json.dumps({n: z.read(n).hex() for n in z.namelist()}))", zip]).toString(),
  );
  const hex = (path) => Buffer.from(FILES[path]).toString("hex");
  expect("the zip's files, as the server has them", inside, {
    [`${ADDER.id}/project/runs/run/final/gds/top.gds`]: hex("project/runs/run/final/gds/top.gds"),
    [`${ADDER.id}/reports/synthesis/stat.rpt`]: hex("reports/synthesis/stat.rpt"),
    [`${ADDER.id}/reports/timing/summary.rpt`]: hex("reports/timing/summary.rpt"),
  });
  writeFileSync(join(folder, "ok"), "");

  // The failed run: said so, then deleted, after asking.
  await page.click(`#flow-list li[data-id="${BROKEN.id}"]`);
  await page.click('#flow-tabs [data-tab="summary"]');
  await until(() => document.querySelector("#flow")?.dataset.picked === "0badc0ffee00", "the failed run picked");
  expect("the failure", (await page.textContent("#flow-verdict")).trim(), "Failed: Yosys: syntax error");
  await page.click("#flow-delete");
  await until(() => document.querySelector("#flow")?.dataset.runs === "1", "the run deleted");
  expect("asked first", dialogs, 1);
  expect("deleted on the server", asked.includes(`DELETE /api/runs/${BROKEN.id}`), true);
  expect("nothing picked after", (await data("#flow")).picked, "");

  if (screenshot) {
    await page.click(`#flow-list li[data-id="${ADDER.id}"]`);
    await until(() => document.querySelector("#flow-metrics") !== null, "the adder again");
    await page.screenshot({ path: screenshot });
  }

  // A server that does not answer: said so.
  await page.fill("#flow-server", "http://127.0.0.1:9");
  await page.press("#flow-server", "Enter");
  await page.locator("#flow-server").blur();
  await until(() => document.querySelector("#flow")?.dataset.answers === "false", "the light off");
  expect("said so", (await page.textContent("#flow-problem")).includes("does not answer"), true);

  // Closed: the sheet as it was.
  await page.click("#flow-close");
  expect("closed", await page.locator("#flow").count(), 0);
  expect("errors in the page", errors, []);
} finally {
  await browser.close();
  server.httpServer.close();
  stand.close();
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("flow: runs listed and filtered, a run's summary, log by steps, files read and zipped, a run deleted, as the server has them");
