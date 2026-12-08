// The Flow view, in a headless browser, against a stand-in for the
// LibreLane server that answers as it does, cross-origin, with CORS and
// `Cross-Origin-Resource-Policy`, as the page under COOP and COEP needs:
// the runs listed and filtered, one picked, its summary and reports, its
// log by steps followed to its end and no further, its file index with a
// text file and a picture opened, files ticked and downloaded as a zip,
// its layout drawn from the adder's own GDS and DEF, layers named,
// shown and hidden, what is under the mouse named, a run deleted, a new
// run started from Verilog picked or a job file
// and its log followed live as it comes, and a server that does not
// answer said so.
//
//   node tests/flow.mjs [screenshot.png]      after `npm run build`

import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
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

// The four-bit adder as the server hardened it: its GDS and DEF.
// A setup report of one path, as OpenSTA writes it: a register through a
// delay cell and a slow gate to a register, 0.88 ns late.
const SETUP_NOMINAL = [
  "Startpoint: _5_ (rising edge-triggered flip-flop clocked by clk)",
  "Endpoint: _9_ (rising edge-triggered flip-flop clocked by clk)",
  "Path Group: clk",
  "Path Type: max",
  "",
  "Fanout         Cap        Slew       Delay        Time   Description",
  "---------------------------------------------------------------------------------------------",
  "                                  0.000000    0.000000   clock clk (rise edge)",
  "                                  0.000000    0.000000   clock source latency",
  "                      0.100000    0.000000    0.300000 ^ _5_/CLK (sky130_fd_sc_hd__dfrtp_2)",
  "     2    0.010000    0.080000    0.400000    0.700000 ^ _5_/Q (sky130_fd_sc_hd__dfrtp_2)",
  "                                                         count[0] (net)",
  "                      0.080000    0.010000    0.710000 ^ fanout1/A (sky130_fd_sc_hd__clkdlybuf4s25_1)",
  "     9    0.050000    0.500000    0.900000    1.610000 ^ fanout1/X (sky130_fd_sc_hd__clkdlybuf4s25_1)",
  "                                                         net1 (net)",
  "                      0.500000    0.020000    1.630000 ^ _7_/A (sky130_fd_sc_hd__xor2_1)",
  "     1    0.003000    0.050000    9.200000   10.830000 v _7_/X (sky130_fd_sc_hd__xor2_1)",
  "                                                         _3_ (net)",
  "                      0.050000    0.000000   10.830000 v _9_/D (sky130_fd_sc_hd__dfrtp_2)",
  "                                             10.830000   data arrival time",
  "                                 10.000000   10.000000   clock clk (rise edge)",
  "                                  0.000000   10.000000   clock source latency",
  "                      0.100000    0.000000   10.300000 ^ _9_/CLK (sky130_fd_sc_hd__dfrtp_2)",
  "                                 -0.250000   10.050000   clock uncertainty",
  "                                  0.000000   10.050000   clock reconvergence pessimism",
  "                                 -0.100000    9.950000   library setup time",
  "                                              9.950000   data required time",
  "---------------------------------------------------------------------------------------------",
  "                                              9.950000   data required time",
  "                                            -10.830000   data arrival time",
  "---------------------------------------------------------------------------------------------",
  "                                             -0.880000   slack (VIOLATED)",
  "",
].join("\n");
const ADDER_FOLDER = new URL("../../tests/flow/adder4/", import.meta.url);
// The processes the stand-in server can draw, from the test data.
const TECH_FOLDER = new URL("../../crates/creda_layout/tests/data/", import.meta.url);
const TECH = { sky130A: { lyp: "sky130.lyp", stack: "sky130A.stack" } };
const GDS = readFileSync(new URL("top.gds", ADDER_FOLDER));
const DEF = readFileSync(new URL("top.def", ADDER_FOLDER), "utf8");
const SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>';
// A PNG of one pixel.
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==", "base64");
const FILES = {
  "flow.log": "the whole log\n",
  "job.json": JSON.stringify({ design_name: "top", name: "adder4", files: { "adder4.v": "module top(input [3:0] a, b, output [4:0] s);\n  assign s = a + b;\nendmodule\n" }, config: { CLOCK_PERIOD: 10, FP_CORE_UTIL: 40 }, pdk: "sky130A" }) + "\n",
  "project/src/adder4.v": "module top(input [3:0] a, b, output [4:0] s);\n  assign s = a + b;\nendmodule\n",
  // As LibreLane writes it, with Python's bare Infinity for a slack with no path.
  "project/runs/run/final/metrics.json": JSON.stringify({ ...ADDER.metrics, "timing__setup__ws__corner:nom_tt_025C_1v80": 3.747, design__die__bbox: "0.0 0.0 100.0 100.0" }).replace(/}$/, ', "timing__setup_r2r__ws": Infinity, "clock__skew__worst_hold": -Infinity, "note": "Infinity, NaN"}'),
  "project/runs/run/final/render/top.png": PNG,
  "project/runs/run/final/gds/top.gds": GDS,
  "project/runs/run/final/def/top.def": DEF,
  "project/runs/run/final/odb/top.odb": Buffer.from([0, 6, 0, 2, 0, 0x80, 0xff, 0xfe]),
  "results/top.svg": SVG,
  "reports/synthesis/stat.rpt": "Number of cells: 124\n",
  "reports/timing/summary.rpt": "worst setup slack 1.888\n",
  // The summary's files, as the server gathers them.
  "reports/synthesis/power.rpt": "Total power 2.994e-05 W\n",
  "reports/floorplan/core_area.rpt": "Die area 100 x 100 um\n",
  "reports/signoff/multi_corner_sta.summary.rpt": "corner  setup  hold\nnom_tt  1.888  4.254\n",
  "reports/timing/nom_tt_025C_1v80/max.rpt": SETUP_NOMINAL,
  "reports/timing/nom_tt_025C_1v80/violator_list.rpt": "Violator List\n[setup reg-reg] _5_/Q -> _9_/D : -0.880000\n",
  "project/runs/run/final/nl/top.nl.v": "module top ();\n sky130_fd_sc_hd__dfrtp_2 _5_ (.CLK(clk), .D(_1_), .Q(\\count[0] ));\n sky130_fd_sc_hd__dfrtp_2 _9_ (.CLK(clk), .D(_3_), .Q(\\total[1] ));\nendmodule\n",
  "reports/timing/nom_tt_025C_1v80/min.rpt": "hold path, nominal\n",
  "reports/timing/max_ss_100C_1v60/max.rpt": "setup path, slow\n",
  "reports/timing/max_ss_100C_1v60/min.rpt": "hold path, slow\n",
  "reports/runtime.txt": "total 26.5 s\n",
};
// In the order the server lists them, as the stand-in does: as written.
const REPORTS = Object.keys(FILES).filter((path) => path.startsWith("reports/"));
const OUTPUTS = { netlist: "project/runs/run/final/nl/top.nl.v", gds: "project/runs/run/final/gds/top.gds", def: "project/runs/run/final/def/top.def", odb: "project/runs/run/final/odb/top.odb", metrics: "project/runs/run/final/metrics.json", render: "project/runs/run/final/render/top.png" };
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

// A run started from the page: its log comes in pieces while it runs.
const LIVE_ID = "5e7f00000001";
const LIVE_LOG = [
  "LibreLane 3.0.17",
  "[12:30:00] Running 'Verilator.Lint' at 'runs/run/01-verilator-lint'…",
  ...Array.from({ length: 5 }, (_, at) => `lint ${at}`),
  "[12:30:01] Running 'Yosys.Synthesis' at 'runs/run/06-yosys-synthesis'…",
  ...Array.from({ length: 5 }, (_, at) => `synthesis ${at}`),
  "[12:30:05] Running 'OpenROAD.DetailedRouting' at 'runs/run/38-openroad-detailedrouting'…",
  ...Array.from({ length: 70 }, (_, at) => `routing pass ${at}`),
];
const TWO_MODULES = "// a full adder, and four of them\nmodule full(input a, b, c, output s, o);\n  assign {o, s} = a + b + c;\nendmodule\n\nmodule top(input [3:0] a, b, output [4:0] s);\n  wire [4:0] c;\n  assign c[0] = 1'b0;\n  full f0 (a[0], b[0], c[0], s[0], c[1]);\n  full f1 (a[1], b[1], c[1], s[1], c[2]);\n  full f2 (a[2], b[2], c[2], s[2], c[3]);\n  full f3 (a[3], b[3], c[3], s[3], c[4]);\n  assign s[4] = c[4];\nendmodule\n";
const JOB = { design_name: "top", name: "adder4 from the page", files: { "adder4.v": TWO_MODULES }, config: { FP_SIZING: "absolute", DIE_AREA: [0, 0, 100, 100], CLOCK_PERIOD: 10 }, pdk: "sky130A" };
const sent = [];
// What each run made again was asked to change; and LibreLane's settings,
// as the server lists them.
const againAsked = [];
const AGAIN_ID = "a9a1a0000001";
const VARIABLES = [
  { name: "CLOCK_PERIOD", type: "decimal.Decimal", default: 10, units: "ns", pdk: false, steps: [], description: "The clock period for the design." },
  { name: "FP_CORE_UTIL", type: "decimal.Decimal", default: 50, units: "%", pdk: false, steps: ["OpenROAD.Floorplan"], description: "The core utilization percentage." },
  { name: "PL_MAX_DISPLACEMENT_Y", type: "int", default: 100, units: "µm", pdk: false, steps: ["OpenROAD.DetailedPlacement"], description: "How far an instance can be moved along the Y-axis in detailed placement." },
];

const asked = [];
// The paths of each request for many files.
const batches = [];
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
  if (parts[0] === "api" && parts[1] === "variables") return send(200, VARIABLES);
  if (parts[0] === "api" && parts[1] === "pdks") return send(200, { pdks: ["sky130A", "ptm22", "ptm7"], default: "sky130A" });
  // What each process is drawn with: the server keeps them, the page asks.
  if (parts[0] === "api" && parts[1] === "tech" && parts[2]) {
    const files = TECH[decodeURIComponent(parts[2])];
    if (!files) return send(404, { error: `no drawing for pdk ${parts[2]}` });
    const read = (name) => (name ? readFileSync(new URL(name, TECH_FOLDER), "utf8") : null);
    return send(200, { pdk: parts[2], lyp: read(files.lyp), stack: read(files.stack) });
  }
  if (parts[0] !== "api" || parts[1] !== "runs") return send(404, { error: "not found" });
  if (parts.length === 2 && request.method === "POST") {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      const job = JSON.parse(body);
      sent.push({ type: request.headers["content-type"], job });
      // As the server refuses what it does not know.
      if (job.pdk !== "sky130A") return send(400, { error: `pdk: unknown ${job.pdk}` });
      const run = { id: LIVE_ID, name: job.name, design_name: job.design_name, pdk: job.pdk, status: "queued", submitted_by: "anonymous", created: 1795920000 };
      runs = [run, ...runs];
      send(201, run);
    });
    return undefined;
  }
  if (parts.length === 2) {
    const status = url.searchParams.get("status");
    return send(200, runs.filter((run) => !status || run.status === status));
  }
  const run = runs.find((each) => each.id === parts[2]);
  if (!run) return send(404, { error: "no such run" });
  // Made again: what it is asked to change kept, a new run queued.
  if (parts[3] === "again" && request.method === "POST") {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      againAsked.push(JSON.parse(body));
      const made = { id: AGAIN_ID, name: "adder4 again", design_name: run.design_name, pdk: "sky130A", status: "queued", submitted_by: "anonymous", created: 1795930000, again_of: run.id };
      runs = [made, ...runs];
      send(201, made);
    });
    return undefined;
  }
  // Stopped: one queued is let go before it runs; one ended is refused.
  if (parts[3] === "stop" && request.method === "POST") {
    if (run.status !== "queued") return send(409, { error: `run is ${run.status}` });
    Object.assign(run, { status: "failed", error: "stopped before it ran", finished: 1795930100 });
    return send(200, run);
  }
  if (parts.length === 3 && request.method === "DELETE") {
    runs = runs.filter((each) => each !== run);
    return send(200, { deleted: run.id });
  }
  if (parts.length === 3) return send(200, run);
  // As the server says it: not yet while a run is queued or running.
  if (parts[3] === "outputs" && ["queued", "running"].includes(run.status)) return send(409, { error: `run is ${run.status}` });
  if (parts[3] === "outputs") return send(200, run === ADDER || run.status === "succeeded" ? OUTPUTS : {});
  if (parts[3] === "log" && run.id === LIVE_ID && !["succeeded", "failed"].includes(run.status)) {
    // Live: running from the moment its log is asked for, the lines a
    // little apart, then done.
    run.status = "running";
    response.writeHead(200, { ...isolated, "Content-Type": "text/event-stream", "Cache-Control": "no-cache" });
    response.write("retry: 50\n: ping\n\n");
    let at = 0;
    const next = () => {
      if (at < LIVE_LOG.length) {
        response.write(`data: ${LIVE_LOG[at]}\n\n`);
        at += 1;
        setTimeout(next, 12);
      } else {
        Object.assign(run, { status: "succeeded", runtime_s: 1.5, size_bytes: 4300000, metrics: ADDER.metrics, timing: ADDER.timing });
        response.end("event: end\ndata: [job succeeded]\n\n");
      }
    };
    next();
    return undefined;
  }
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
  // Many at once: text as it is, the rest as base64; one too large to
  // send so, as the server says it.
  if (parts[3] === "files" && parts.length === 4 && request.method === "POST") {
    let body = "";
    request.on("data", (chunk) => (body += chunk));
    request.on("end", () => {
      const { paths } = JSON.parse(body);
      batches.push(paths);
      send(200, paths.map((path) => {
        if (!(path in FILES)) return { path, error: "no such file" };
        if (path === "reports/timing/summary.rpt") return { path, error: "file too large for a batch" };
        const data = Buffer.from(FILES[path]);
        const text = path.endsWith(".rpt");
        return { path, size: data.length, encoding: text ? "utf-8" : "base64", content: text ? data.toString("utf8") : data.toString("base64") };
      }));
    });
    return undefined;
  }
  if (parts[3] === "files" && parts.length === 4) {
    const prefix = url.searchParams.get("prefix") ?? "";
    // A failed run has its job and its log, and no reports.
    const kept = run === BROKEN ? ["job.json", "flow.log"] : Object.keys(FILES);
    return send(
      200,
      Object.entries(FILES)
        .filter(([path]) => kept.includes(path) && path.startsWith(prefix))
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
    REPORTS.map((path) => path.slice("reports/".length)),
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

  // The summary's files, a tab each, after the overview; read in one
  // request when the run was picked.
  expect(
    "the summary's tabs",
    await page.locator("#flow-summary-tabs button").allTextContents(),
    ["Overview", "Synthesis", "Power", "Area", "Timing", "Paths", "Run time"],
  );
  const summary = batches.find((paths) => paths.includes("reports/runtime.txt"));
  expect("the summary read in one request", summary && [...summary].sort(), [
    "reports/floorplan/core_area.rpt",
    "reports/runtime.txt",
    "reports/signoff/multi_corner_sta.summary.rpt",
    "reports/synthesis/power.rpt",
    "reports/synthesis/stat.rpt",
    "reports/timing/nom_tt_025C_1v80/max.rpt",
    "reports/timing/nom_tt_025C_1v80/min.rpt",
    "reports/timing/nom_tt_025C_1v80/violator_list.rpt",
  ]);
  for (const [tab, path] of [["synthesis", "reports/synthesis/stat.rpt"], ["power", "reports/synthesis/power.rpt"], ["area", "reports/floorplan/core_area.rpt"], ["timing", "reports/signoff/multi_corner_sta.summary.rpt"], ["runtime", "reports/runtime.txt"]]) {
    await page.click(`#flow-summary-tabs [data-summary="${tab}"]`);
    await page.waitForFunction((path) => document.querySelector(".flow-summary-text")?.dataset.path === path && !document.querySelector(".flow-summary-text").textContent.startsWith("…"), path, { timeout: 10000 }).catch(() => failures.push(`not seen in time: the ${tab} tab`));
    expect(`the ${tab} tab: its file as the server has it`, await page.textContent(".flow-summary-text"), FILES[path]);
  }
  // The worst paths: the nominal corner first, another chosen.
  await page.click('#flow-summary-tabs [data-summary="paths"]');
  await until(() => document.querySelectorAll(".flow-summary-text").length === 2, "the paths tab");
  expect("the corners, nominal first", await page.locator("#flow-path-corner option").allTextContents(), ["nom_tt_025C_1v80", "max_ss_100C_1v60"]);
  expect("setup and hold, nominal", await page.locator(".flow-summary-text").allTextContents(), [SETUP_NOMINAL, "hold path, nominal\n"]);
  // Why it is slow, worked out from the report, the failing endpoints and
  // the netlist, which names the registers.
  await until(() => document.querySelector("#flow-slow-groups td:nth-child(3)")?.textContent === "count[0]", "what is slow, by the registers' names");
  expect("the verdict", await page.textContent("#flow-slow-verdict"), "Timing not met: 1 path fails, worst -0.88 ns of 10.00 ns");
  expect("the failing paths, grouped", await page.locator("#flow-slow-groups tbody td").allTextContents(), ["1", "-0.880", "count[0]", "total[1]"]);
  expect(
    "what might help",
    await page.locator("#flow-slow-help .title").allTextContents(),
    ["Delay cells are used as buffers", "The logic alone is too slow for this clock", "As built, it works at 10.88 ns (91.9 MHz)"],
  );
  expect(
    "the slowest path, part by part",
    await page.locator(".flow-slow-path[open] .flow-slow-parts th").allTextContents(),
    ["clock to the start", "start (clock to output)", "logic", "buffers", "delay cells", "wires", "arrives"],
  );
  expect("its delay cell", await page.locator(".flow-slow-stages tr.kind-delay-cell td:first-child").allTextContents(), ["fanout1/X"]);
  await page.selectOption("#flow-path-corner", "max_ss_100C_1v60");
  await until(() => document.querySelector(".flow-summary-text")?.textContent === "setup path, slow\n", "the slow corner read");
  expect("setup and hold, slow", await page.locator(".flow-summary-text").allTextContents(), ["setup path, slow\n", "hold path, slow\n"]);
  expect("a report with no paths: nothing said of them", await page.locator("#flow-slow").count(), 0);

  await page.click('#flow-summary-tabs [data-summary="overview"]');
  await until(() => document.querySelector("#flow-reports") !== null, "the overview again");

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
  await page.click('#flow-tree li[data-path="project/runs/run/final/odb/"] button');
  await page.click('#flow-tree li[data-path="project/runs/run/final/odb/top.odb"] button');
  await until(() => document.querySelector("#flow-viewer")?.dataset.kind === "binary", "the database said not text");

  // Files ticked, a folder and a file, and downloaded as one zip.
  await page.check('#flow-tree li[data-path="reports/"] input');
  await page.check('#flow-tree li[data-path="project/runs/run/final/odb/top.odb"] input');
  const ticked = [...REPORTS, "project/runs/run/final/odb/top.odb"];
  const bytes = ticked.reduce((sum, path) => sum + Buffer.byteLength(FILES[path]), 0);
  const size = bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} kB`;
  expect("what the button says", (await page.textContent("#flow-download")).trim(), `Download ${ticked.length} (${size})`);
  const [saved] = await Promise.all([page.waitForEvent("download"), page.click("#flow-download")]);
  const folder = mkdtempSync(join(tmpdir(), "creda-flow-"));
  const zip = join(folder, saved.suggestedFilename());
  await saved.saveAs(zip);
  expect("the zip's name", saved.suggestedFilename(), `adder4_named_test-${ADDER.id}.zip`);
  const inside = JSON.parse(
    execFileSync("python3", ["-I", "-c", "import json,sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); print(json.dumps({n: z.read(n).hex() for n in z.namelist()}))", zip]).toString(),
  );
  const hex = (path) => Buffer.from(FILES[path]).toString("hex");
  const sorted = (entries) => Object.entries(entries).sort(([a], [b]) => a.localeCompare(b));
  expect("the zip's files, as the server has them", sorted(inside), sorted(Object.fromEntries(ticked.map((path) => [`${ADDER.id}/${path}`, hex(path)]))));
  expect("the files ticked, read in one request", [...batches.at(-1)].sort(), [...ticked].sort());
  expect("the one it could not send so, read on its own", asked.filter((line) => line.startsWith(`GET /api/runs/${ADDER.id}/files/reports/timing/summary.rpt`)).length >= 1, true);
  writeFileSync(join(folder, "ok"), "");

  // The layout: the adder's GDS, drawn by layer.
  await page.click('#flow-tabs [data-tab="layout"]');
  await until(() => document.querySelector("#flow-layout")?.dataset.state === "ready", "the GDS read");
  await until(() => document.querySelector("#flow-tech")?.dataset.named === "yes", "the process's files from the server");
  const layout = await data("#flow-layout");
  expect("the layers, those with texts only too", layout.layers, "38");
  expect("all drawn, as KLayout counts their polygons", [layout.drawnLayers, layout.drawnPolygons], ["30", "61175"]);
  const named = (spec) => page.getAttribute(`#flow-layers li[data-spec="${spec}"]`, "data-name");
  expect("named as sky130 names them", [await named("68/20"), await named("122/16"), await named("81/4"), await named("236/0")], ["met1.drawing", "pwell.pin", "areaid.standardc", "OUTLINE"]);
  {
    const said = await data("#flow-tech");
    expect("the run's process, from the server: named and stacked", [said.pdk, said.named, said.stacked], ["sky130A", "yes", "yes"]);
    expect("said to be the server's", (await page.textContent("#flow-tech")).includes("the server's sky130A"), true);
    expect("asked of the server", asked.includes("GET /api/tech/sky130A"), true);
  }
  expect("the DEF not read until something is pointed at", (await page.textContent("#flow-layout .bar")).includes("DEF:"), false);
  expect("the whole adder in view, every cell gone into", (await data("#flow-layout")).boxes, "0");
  expect("the flow's own SVG beside it, before the render", (await page.textContent("#flow-layout-picture figcaption")).trim(), "results/top.svg");
  await until(() => document.querySelector("#flow-layout-picture img")?.naturalWidth === 20, "the SVG drawn");
  // The middle of the die, under the mouse: 50 µm each way, and a cell there.
  const canvas = await page.locator("#flow-layout canvas").boundingBox();
  await page.mouse.move(canvas.x + canvas.width / 2, canvas.y + canvas.height / 2);
  await until(() => document.querySelector("#flow-layout")?.dataset.here !== "", "a cell under the mouse");
  expect("the DEF read, every component in the GDS", (await page.textContent("#flow-layout .bar")).includes("DEF: 1864 components, 18 pins"), true);
  expect("none missing", (await page.textContent("#flow-layout .bar")).includes("not in the GDS"), false);
  const middle = (await page.textContent("#flow-layout .bar")).match(/(-?[\d.]+), (-?[\d.]+) µm/);
  expect("the middle, in microns", Math.abs(Number(middle[1]) - 50) < 3 && Math.abs(Number(middle[2]) - 50) < 3, true);
  const here = (await data("#flow-layout")).here;
  expect("a component the DEF names", DEF.includes(`- ${here} sky130_fd_sc_hd__`), true);
  expect("its cell said", (await page.textContent("#flow-here")).includes("sky130_fd_sc_hd__"), true);
  // Off the diagonal: the cell named is the one whose box the pointer is in.
  await page.mouse.move(canvas.x + canvas.width * 0.25, canvas.y + canvas.height * 0.4);
  await until(() => /µm/.test(document.querySelector("#flow-here-area")?.textContent ?? "") && document.querySelector("#flow-layout")?.dataset.here !== "", "a cell off the diagonal");
  const pointerAt = (await page.textContent("#flow-layout .bar")).match(/(-?[\d.]+), (-?[\d.]+) µm/).slice(1).map(Number);
  const area = (await page.textContent("#flow-here-area")).match(/-?[\d.]+/g).map(Number);
  expect("off the diagonal", Math.abs(pointerAt[0] - pointerAt[1]) > 5, true);
  expect("the pointer in the box of the cell named", area[0] <= pointerAt[0] && pointerAt[0] <= area[2] && area[1] <= pointerAt[1] && pointerAt[1] <= area[3], true);
  await page.mouse.move(canvas.x + canvas.width + 50, canvas.y);
  // How many of the canvas's pixels are not the background.
  const pixels = () =>
    page.evaluate(() => {
      const canvas = document.querySelector("#flow-layout canvas");
      const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
      let lit = 0;
      for (let at = 0; at < data.length; at += 4) if (data[at] + data[at + 1] + data[at + 2] > 0) lit += 1;
      return lit;
    });
  const frames = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  // All hidden: nothing drawn.
  await page.uncheck("#flow-layers-all");
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "0", "nothing drawn");
  await frames();
  expect("all hidden: the canvas empty", await pixels(), 0);
  // met2 alone: only magenta.
  await page.check('#flow-layers li[data-spec="69/20"] input');
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "1", "met2 drawn");
  await frames();
  expect("met2 alone: its 70 polygons", (await data("#flow-layout")).drawnPolygons, "70");
  const met2 = await page.evaluate(() => {
    const canvas = document.querySelector("#flow-layout canvas");
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    let lit = 0;
    let magenta = 0;
    for (let at = 0; at < data.length; at += 4) {
      const [r, g, b] = [data[at], data[at + 1], data[at + 2]];
      if (r + g + b === 0) continue;
      lit += 1;
      if (g < 40 && Math.abs(r - b) < 40) magenta += 1;
    }
    return { lit, magenta };
  });
  expect("met2 alone: drawn, and in met2's colour only", met2.lit > 1000 && met2.magenta === met2.lit, true);
  // Hidden again: gone from the canvas.
  await page.uncheck('#flow-layers li[data-spec="69/20"] input');
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "0", "met2 hidden");
  await frames();
  expect("met2 hidden: gone from the canvas", await pixels(), 0);
  // nwell alone: its pattern held to the screen's pixels, as KLayout
  // dithers, whatever the zoom: its lit pixels, but for its outlines,
  // where its pattern has a dot.
  await page.check('#flow-layers li[data-spec="64/20"] input');
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "1", "nwell drawn");
  // Zoomed in, so its fill is most of it, not its outlines.
  await page.mouse.move(canvas.x + canvas.width / 2, canvas.y + canvas.height / 2);
  for (let step = 0; step < 6; step += 1) await page.mouse.wheel(0, -300);
  await frames();
  const rows = (await page.getAttribute('#flow-layers li[data-spec="64/20"]', "data-pattern")).split("/");
  expect("nwell's pattern: neither blank nor solid", rows.join("").includes("*") && rows.join("").includes("."), true);
  const onPattern = await page.evaluate((rows) => {
    const canvas = document.querySelector("#flow-layout canvas");
    const { data } = canvas.getContext("2d").getImageData(0, 0, canvas.width, canvas.height);
    let lit = 0;
    let dotted = 0;
    for (let y = 0; y < canvas.height; y += 1) {
      for (let x = 0; x < canvas.width; x += 1) {
        const at = 4 * (y * canvas.width + x);
        if (data[at] + data[at + 1] + data[at + 2] === 0) continue;
        lit += 1;
        const row = rows[y % rows.length];
        if (row[x % row.length] === "*") dotted += 1;
      }
    }
    return dotted / lit;
  }, rows);
  expect(`nwell's lit pixels on its pattern's dots (${onPattern.toFixed(2)})`, onPattern > 0.55, true);
  await page.uncheck('#flow-layers li[data-spec="64/20"] input');
  await page.click('#flow-layout button:text("Fit")');

  // Shown only, by a double click on its name.
  await page.check("#flow-layers-all");
  await page.dblclick('#flow-layers li[data-spec="68/20"] .name');
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnPolygons === "3839", "met1 only, by a double click");
  // The heading's box: some shown, mixed; ticked, all; unticked, none;
  // ticked again, all.
  const heading = () => page.evaluate(() => {
    const box = document.querySelector("#flow-layers-all");
    return [box.checked, box.indeterminate, document.querySelector("#flow-layout").dataset.drawnLayers];
  });
  expect("one layer shown: the heading's box mixed", await heading(), [false, true, "1"]);
  await page.check("#flow-layers-all");
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "30", "all, from mixed");
  expect("ticked from mixed: all shown", await heading(), [true, false, "30"]);
  await page.uncheck("#flow-layers-all");
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "0", "none, by the heading's box");
  expect("unticked: none shown", [await heading(), await page.locator("#flow-layers li input:checked").count()], [[false, false, "0"], 0]);
  await page.check("#flow-layers-all");
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "30", "all again, by the heading's box");
  expect("ticked again: every layer back", [await heading(), await page.locator("#flow-layers li input:not(:checked)").count()], [[true, false, "30"], 0]);
  expect("no All or None buttons", await page.locator('#flow-layout button:text-is("All"), #flow-layout button:text-is("None")').count(), 0);
  await page.dblclick('#flow-layers li[data-spec="68/20"] .name');
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnPolygons === "3839", "met1 only again");

  // ---- 3D ----

  // sky130A's stack as magic's extraction gives it (open_pdks,
  // sky130/magic/sky130-extract.tech, without ReRAM): bottom and thickness,
  // in microns; a pin a sheet on its metal.
  const STACK = {
    "64/20": [0, 0.2062],
    "65/20": [0.2062, 0.12],
    "65/44": [0.2062, 0.12],
    "66/20": [0.3262, 0.18],
    "66/44": [0.3262, 0.61],
    "67/20": [0.9361, 0.1],
    "67/44": [1.0361, 0.34],
    "68/20": [1.3761, 0.36],
    "68/44": [1.7361, 0.27],
    "69/20": [2.0061, 0.36],
    "69/44": [2.3661, 0.42],
    "70/20": [2.7861, 0.845],
    "70/44": [3.6311, 0.39],
    "71/20": [4.0211, 0.845],
    "71/44": [4.8661, 0.505],
    "72/20": [5.3711, 1.26],
    "68/16": [1.7361, 0],
    "72/16": [6.6311, 0],
  };
  const heights = await page.locator("#flow-layers li").evaluateAll((items) => Object.fromEntries(items.map((item) => [item.dataset.spec, [item.dataset.z, item.dataset.thickness, item.dataset.polygons]])));
  for (const [spec, [z, thickness]] of Object.entries(STACK)) {
    expect(`${spec} in the stack`, heights[spec].slice(0, 2).map(Number), [z, thickness]);
  }
  // Those with polygons: a layer of texts alone has nothing to raise.
  const withHeight = Object.entries(heights).filter(([, [z, , polygons]]) => z !== "" && polygons !== "0");
  expect("implants and markers with no height", ["81/4", "93/44", "94/20", "236/0", "235/4"].map((spec) => heights[spec][0]), ["", "", "", "", ""]);
  await page.click("#flow-layout-3d");
  await until(() => document.querySelector("#flow-3d")?.dataset.state === "ready", "3D drawn");
  expect("3D: the shown kept from 2D, met1 alone", (await data("#flow-3d")).drawnLayers, "1");
  await page.check("#flow-layers-all");
  await until(`document.querySelector("#flow-3d")?.dataset.drawnLayers === "${withHeight.length}"`, "every layer with a height drawn");
  expect("the layers with heights", withHeight.length, 23);
  // The 3D canvas's pixels: how many are lit, where their middle is, and
  // how many in each colour asked.
  const look = (blue = false) =>
    page.evaluate((blue) => {
      const source = document.querySelector("#flow-3d canvas");
      const copy = document.createElement("canvas");
      copy.width = source.width;
      copy.height = source.height;
      const context = copy.getContext("2d");
      context.drawImage(source, 0, 0);
      const { data } = context.getImageData(0, 0, copy.width, copy.height);
      let lit = 0;
      let x = 0;
      let y = 0;
      let coloured = 0;
      const shades = new Map();
      let columns = [Infinity, -Infinity];
      let rows = [Infinity, -Infinity];
      for (let at = 0; at < data.length; at += 4) {
        const [r, g, b] = [data[at], data[at + 1], data[at + 2]];
        if (r + g + b === 0) continue;
        lit += 1;
        const row = Math.floor(at / 4 / copy.width);
        x += (at / 4) % copy.width;
        y += row;
        rows = [Math.min(rows[0], row), Math.max(rows[1], row)];
        if (blue && r === 0 && g === 0 && b > 0) coloured += 1;
        if (blue) shades.set(b, (shades.get(b) ?? 0) + 1);
        const column = (at / 4) % copy.width;
        columns = [Math.min(columns[0], column), Math.max(columns[1], column)];
      }
      // The blues each of a twentieth of the pixels or more: faces lit apart.
      const shaded = [...shades.values()].filter((count) => count >= lit / 20).length;
      return { lit, middle: [Math.round(x / Math.max(lit, 1)), Math.round(y / Math.max(lit, 1))], coloured, shaded, rows, columns, width: copy.width, height: copy.height };
    }, blue);
  const cameraNow = async () => JSON.parse((await data("#flow-3d")).camera);
  await frames();
  const first = await look();
  expect("3D: drawn", first.lit > 10000, true);
  // Turned by dragging.
  const box3 = await page.locator("#flow-3d canvas").boundingBox();
  const [cx, cy] = [box3.x + box3.width / 2, box3.y + box3.height / 2];
  const before = await cameraNow();
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 120, cy + 40, { steps: 4 });
  await page.mouse.up();
  await frames();
  const turned = await cameraNow();
  expect("turned: yaw and pitch moved", Math.abs(turned.yaw - before.yaw) > 1 && Math.abs(turned.pitch - before.pitch) > 0.3, true);
  const turnedLook = await look();
  expect("turned: drawn otherwise", JSON.stringify(turnedLook.middle) !== JSON.stringify(first.middle) || turnedLook.lit !== first.lit, true);
  // Moved by dragging with shift.
  await page.keyboard.down("Shift");
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 150, cy, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await frames();
  const moved = await cameraNow();
  expect("moved: the target, the angles kept", moved.yaw === turned.yaw && moved.target.some((value, at) => Math.abs(value - turned.target[at]) > 1), true);
  const movedLook = await look();
  // As far as the drag, at the target's distance.
  const shift = Math.hypot(...moved.target.map((value, at) => value - turned.target[at]));
  expect("moved: as far as dragged", Math.abs(shift * turned.pixelsPerMicron - 150) < 1, true);
  expect("moved: drawn otherwise", JSON.stringify(movedLook.middle) !== JSON.stringify(turnedLook.middle), true);
  // Moved down: the target up the screen by as much, so what is drawn goes down.
  await page.keyboard.down("Shift");
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx, cy + 100, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await frames();
  const lowered = await cameraNow();
  const loweredLook = await look();
  const upward = [-Math.sin(lowered.pitch) * Math.sin(lowered.yaw), Math.sin(lowered.pitch) * Math.cos(lowered.yaw), Math.cos(lowered.pitch)];
  const rise = upward.reduce((sum, value, at) => sum + value * (lowered.target[at] - moved.target[at]), 0);
  expect("moved down: the target up the screen as far as dragged", Math.abs(rise * moved.pixelsPerMicron - 100) < 1, true);
  // Zoomed by the wheel, about the mouse: at the middle, the target kept.
  await page.mouse.move(cx, cy);
  await page.mouse.wheel(0, -400);
  await frames();
  const zoomed = await cameraNow();
  expect("zoomed in: nearer", zoomed.distance < lowered.distance * 0.7, true);
  // To within the mouse's pixel of the middle.
  expect("zoomed in at the middle: the target kept", zoomed.target.every((value, at) => Math.abs(value - lowered.target[at]) < 1 / lowered.pixelsPerMicron), true);
  expect("zoomed in: more lit", (await look()).lit > loweredLook.lit, true);
  // A layer hidden: met1 alone, in its blue; then hidden, gone, and hidden in 2D too.
  await page.uncheck("#flow-layers-all");
  await page.check('#flow-layers li[data-spec="68/20"] input');
  await page.dblclick("#flow-3d canvas");
  await until(() => document.querySelector("#flow-3d")?.dataset.drawnLayers === "1", "met1 alone in 3D");
  await frames();
  const met1 = await look(true);
  expect("met1 alone in 3D: drawn, in its blue only", met1.lit > 1000 && met1.coloured === met1.lit, true);
  // Lit alike, one blue and its edges' blend: two.
  expect(`met1 lit by each face's slope: its tops and walls apart (${met1.shaded} blues)`, met1.shaded >= 3, true);
  await page.uncheck('#flow-layers li[data-spec="68/20"] input');
  await until(() => document.querySelector("#flow-3d")?.dataset.drawnLayers === "0", "met1 hidden in 3D");
  await frames();
  expect("met1 hidden: gone from the 3D canvas", (await look()).lit, 0);
  await page.click("#flow-layout-2d");
  await until(() => document.querySelector("#flow-layout")?.dataset.drawnLayers === "0", "hidden in 2D too");
  await frames();
  expect("hidden in 2D too: its canvas empty", await pixels(), 0);
  await page.click("#flow-layout-3d");
  await until(() => document.querySelector("#flow-3d")?.dataset.state === "ready", "3D again");
  // From the side, orthographic, heights ten times: each layer alone where
  // the stack puts it, to a pixel or so.
  await page.check("#flow-3d-ortho");
  // From above, all of it: the die in the middle, filling the view.
  await page.check("#flow-layers-all");
  await page.click("#flow-3d-top");
  await frames();
  const above = await look();
  expect(
    `from above: the die in the middle (${above.middle}), filling the view (${above.columns}, ${above.rows})`,
    Math.abs(above.middle[0] - above.width / 2) < above.width * 0.06 &&
      Math.abs(above.middle[1] - above.height / 2) < above.height * 0.06 &&
      Math.max((above.columns[1] - above.columns[0]) / above.width, (above.rows[1] - above.rows[0]) / above.height) > 0.85,
    true,
  );
  // From below, li1 nearer than met1: it hides most of met1 (the rails
  // are on both), drawn first
  // though it is.
  await page.uncheck("#flow-layers-all");
  await page.check('#flow-layers li[data-spec="68/20"] input');
  // Turned over in two drags, each within the canvas.
  for (let drag = 0; drag < 2; drag += 1) {
    await page.mouse.move(cx, cy + 120);
    await page.mouse.down();
    await page.mouse.move(cx, cy - 120, { steps: 4 });
    await page.mouse.up();
  }
  await until(() => document.querySelector("#flow-3d")?.dataset.drawnLayers === "1", "met1 alone, from below");
  await frames();
  expect("from below", (await cameraNow()).pitch, -Math.PI / 2);
  const met1Below = (await look(true)).coloured;
  await page.check('#flow-layers li[data-spec="67/20"] input');
  await until(() => document.querySelector("#flow-3d")?.dataset.drawnLayers === "2", "li1 and met1, from below");
  await frames();
  const behindLi1 = (await look(true)).coloured;
  expect(`from below: li1 hides most of met1 (${behindLi1} of ${met1Below} pixels seen)`, met1Below > 1000 && behindLi1 < met1Below * 0.2, true);
  await page.locator("#flow-3d-stretch").fill("10");
  await page.click("#flow-3d-side");
  // Zoomed in about where the metals are: met1's top, from the camera.
  {
    await frames();
    const camera = await cameraNow();
    const row = cy - (1.7361 * camera.stretch - camera.target[2]) * camera.pixelsPerMicron;
    await page.mouse.move(cx, row);
    await page.mouse.wheel(0, -500);
    await frames();
    const nearer = await cameraNow();
    expect("zoomed about the mouse: met1's top still under it", Math.abs(cy - (1.7361 * nearer.stretch - nearer.target[2]) * nearer.pixelsPerMicron - row) < 0.5, true);
    expect("zoomed in: a stretched micron at least 9 pixels", nearer.pixelsPerMicron > 9, true);
  }
  for (const spec of ["67/20", "67/44", "68/20", "69/20"]) {
    await page.dblclick(`#flow-layers li[data-spec="${spec}"] .name`);
    await until(() => document.querySelector("#flow-3d")?.dataset.drawnLayers === "1", `${spec} alone from the side`);
    await frames();
    const seen = await look();
    const camera = await cameraNow();
    const ratio = await page.evaluate(() => window.devicePixelRatio);
    // Rows to microns: the target's height at the middle row.
    const perPixel = 1 / (camera.pixelsPerMicron * ratio);
    const zOf = (row) => (camera.target[2] + (seen.height / 2 - row) * perPixel) / camera.stretch;
    const [z, thickness] = STACK[spec];
    const said = [zOf(seen.rows[1] + 1), zOf(seen.rows[0])];
    const slack = (1.5 * perPixel) / camera.stretch;
    expect(
      `${spec} from the side: ${seen.lit} pixels, ${said.map((v) => v.toFixed(4)).join(" to ")} µm, the stack ${z} to ${z + thickness}`,
      seen.lit > 200 && Math.abs(said[0] - z) < slack && Math.abs(said[1] - (z + thickness)) < slack,
      true,
    );
  }
  await page.click("#flow-layout-2d");

  // Another process's files given: its .lyp names and colours the layers,
  // its stack raises them; a stack with a mistake said, and nothing changed.
  await page.setInputFiles("#flow-tech-files", [
    { name: "mine.lyp", mimeType: "application/xml", buffer: Buffer.from('<?xml version="1.0"?><layer-properties><properties><fill-color>#123456</fill-color><source>M1 68/20@1</source></properties></layer-properties>') },
    { name: "mine.stack", mimeType: "text/plain", buffer: Buffer.from("# mine\nM1 2 0.25\n") },
  ]);
  await until(() => document.querySelector('#flow-layers li[data-spec="68/20"]')?.dataset.name === "M1", "the layers named by the .lyp given");
  expect("met1 as the files given have it", [await named("68/20"), await page.getAttribute('#flow-layers li[data-spec="68/20"]', "data-z"), await named("69/20")], ["M1", "2", ""]);
  expect("where the process came from", (await page.textContent("#flow-tech")).includes("mine.lyp, mine.stack"), true);
  await page.setInputFiles("#flow-tech-files", [{ name: "wrong.stack", mimeType: "text/plain", buffer: Buffer.from("M9 1 1\n") }]);
  await until(() => !!document.querySelector("#flow-tech-problem"), "the stack's mistake said");
  expect("the mistake, by line", (await page.textContent("#flow-tech-problem")).includes("stack line 1: no layer `M9`"), true);
  expect("nothing changed by it", await page.getAttribute('#flow-layers li[data-spec="68/20"]', "data-z"), "2");

  // The failed run: said so, then deleted, after asking.
  await page.click(`#flow-list li[data-id="${BROKEN.id}"]`);
  await until(() => document.querySelector("#flow-layout")?.dataset.state === "none", "a failed run: no GDS");
  await page.click('#flow-tabs [data-tab="summary"]');
  await until(() => document.querySelector("#flow")?.dataset.picked === "0badc0ffee00", "the failed run picked");
  expect("the failure", (await page.textContent("#flow-verdict")).trim(), "Failed: Yosys: syntax error");
  expect("a run with no reports: the overview alone", await page.locator("#flow-summary-tabs button").allTextContents(), ["Overview"]);
  await page.click("#flow-delete");
  await until(() => document.querySelector("#flow")?.dataset.runs === "1", "the run deleted");
  expect("asked first", dialogs, 1);
  expect("deleted on the server", asked.includes(`DELETE /api/runs/${BROKEN.id}`), true);
  expect("nothing picked after", (await data("#flow")).picked, "");

  // A new run: Verilog picked, what is wrong said before it is sent.
  await page.click("#flow-new");
  await until(() => document.querySelector("#flow-start") !== null, "the new run's form");
  expect("FPGA: in the FPGA view, not here", await page.locator('#flow-kind input[value="fpga"]').isDisabled(), true);
  expect("nothing to send yet", await page.locator("#flow-job-problems li").allTextContents(), ["which module is the top?", "no Verilog to send"]);
  expect("not sent so", await page.locator("#flow-send").isDisabled(), true);
  // The design on the sheet, the page's own: all of it as Verilog, its top
  // the top, its clock the flow's.
  await page.click("#flow-from-design");
  await until(() => document.querySelector('#flow-job-files li[data-name="alu_demo.v"]') !== null, "the design taken");
  expect("the design's top", await page.inputValue("#flow-top"), "alu_demo");
  expect("its clock, its period", JSON.parse(await page.inputValue("#flow-config")), { CLOCK_PORT: "clk", CLOCK_PERIOD: 10 });
  expect("its modules, its blocks' too", (await page.textContent('#flow-job-files li[data-name="alu_demo.v"]')).includes("alu_demo"), true);
  expect("nothing wrong with it", await page.locator("#flow-job-problems").count(), 0);
  await page.click('#flow-job-files li[data-name="alu_demo.v"] button');
  await page.setInputFiles("#flow-add-files", [
    { name: "adder4.v", mimeType: "text/plain", buffer: Buffer.from(TWO_MODULES) },
    { name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("not Verilog") },
  ]);
  await until(() => document.querySelector('#flow-job-files li[data-name="adder4.v"]') !== null, "the Verilog taken");
  expect("what is not taken, said", (await page.textContent("#flow-rejected")).includes("notes.txt"), true);
  expect("only the Verilog", await page.locator("#flow-job-files li[data-name]").evaluateAll((all) => all.map((item) => item.dataset.name)), ["adder4.v"]);
  expect("its modules", (await page.textContent('#flow-job-files li[data-name="adder4.v"]')).includes("full, top"), true);
  expect("the top found: the module no other uses", await page.inputValue("#flow-top"), "top");
  await page.fill("#flow-config", "{ not json");
  await until(() => /not JSON/.test(document.querySelector("#flow-job-problems")?.textContent ?? ""), "the config said not JSON");
  expect("not sent so", await page.locator("#flow-send").isDisabled(), true);
  await page.fill("#flow-config", '{"DESIGN_NAME": "x"}');
  await page.fill("#flow-top", "nosuch");
  expect("the server's own, and a top not there", await page.locator("#flow-job-problems li").allTextContents(), ["DESIGN_NAME: the server sets it", "no module nosuch in the files"]);

  // A job file loaded: all of it, as `creda flow run` takes it.
  await page.setInputFiles("#flow-load-job", { name: "job.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(JOB)) });
  await until(() => document.querySelector("#flow-name")?.value === "adder4 from the page", "the job loaded");
  expect("its top", await page.inputValue("#flow-top"), "top");
  expect("its config", JSON.parse(await page.inputValue("#flow-config")), JOB.config);
  expect("nothing wrong", await page.locator("#flow-job-problems").count(), 0);

  // The processes the server runs, offered in the PDK field; its default in it.
  await until(() => document.querySelectorAll("#flow-pdks option").length === 3, "the server's processes offered");
  expect("the processes offered", await page.locator("#flow-pdks option").evaluateAll((options) => options.map((o) => o.value)), ["sky130A", "ptm22", "ptm7"]);
  expect("the server's default", await page.inputValue("#flow-pdk"), "sky130A");

  // Refused by the server: said as it says it.
  await page.fill("#flow-pdk", "gf180");
  await page.click("#flow-send");
  await until(() => document.querySelector("#flow-send-problem") !== null, "the refusal");
  expect("the refusal", await page.textContent("#flow-send-problem"), "/api/runs: 400 pdk: unknown gf180");
  expect("still the form", await page.locator("#flow-start").count(), 1);
  await page.fill("#flow-pdk", "sky130A");

  // Sent: in the list, picked, its log coming as it runs.
  await page.click("#flow-send");
  await until(() => document.querySelector("#flow")?.dataset.picked === "5e7f00000001", "the new run picked");
  expect("sent as JSON, as the job file has it", sent.at(-1), { type: "application/json", job: JOB });
  expect("the new run first in the list", await page.locator("#flow-list li").evaluateAll((items) => items.map((item) => item.dataset.id)), [LIVE_ID, ADDER.id]);
  expect("its log", (await data("#flow")).tab, "log");
  const seen = await page.evaluate(
    () =>
      new Promise((done) => {
        const counts = new Set();
        let following = false;
        const look = () => {
          const log = document.querySelector("#flow-log");
          if (log?.dataset.state === "following") {
            following = true;
            counts.add(log.dataset.lines);
          }
          if (log?.dataset.state === "ended") done({ following, counts: counts.size });
          else setTimeout(look, 20);
        };
        look();
      }),
  );
  expect("followed as it came: seen growing", seen.following && seen.counts >= 3, true);
  expect("the whole log", (await data("#flow-log")).lines, String(LIVE_LOG.length));
  // Scrolled a frame after the lines are drawn.
  await until(() => {
    const box = document.querySelector("#flow-log .lines");
    return box.scrollHeight > box.clientHeight && box.scrollHeight - box.scrollTop - box.clientHeight < 2;
  }, "a long log kept to its end as it came", 1000);
  // Asked when the log ends, not left to the next poll, seconds away.
  await until(() => document.querySelector("#flow-run .status")?.textContent === "succeeded", "succeeded, when the log ended", 1000);
  expect("succeeded in the list too", await page.textContent(`#flow-list li[data-id="${LIVE_ID}"] .status`), "succeeded");
  await page.click('#flow-tabs [data-tab="summary"]');
  await until(() => /^Clean/.test(document.querySelector("#flow-verdict")?.textContent.trim() ?? ""), "its verdict, once done");
  expect("its outputs asked for once, when done, not while it ran", asked.filter((line) => line === `GET /api/runs/${LIVE_ID}/outputs`).length, 1);
  expect("its log asked for once", asked.filter((line) => line === `GET /api/runs/${LIVE_ID}/log`).length, 1);

  // A suggestion of why it is slow, tried: the run form, its setting
  // added to the job's config.
  await page.click(`#flow-list li[data-id="${ADDER.id}"]`);
  await until(`document.querySelector("#flow")?.dataset.picked === "${ADDER.id}" && document.querySelector("#flow-summary-tabs") !== null`, "the adder picked, for a suggestion");
  await page.click('#flow-summary-tabs [data-summary="paths"]');
  await until(() => document.querySelector('#flow-slow-help [data-setting="EXTRA_EXCLUDED_CELLS"]') !== null, "the suggestions");
  await page.click('#flow-slow-help [data-setting="EXTRA_EXCLUDED_CELLS"]');
  await until(() => document.querySelector("#flow-config")?.value.includes("EXTRA_EXCLUDED_CELLS"), "the run form with the setting");
  expect(
    "run again with the setting, the rest as it was",
    JSON.parse(await page.inputValue("#flow-config")),
    { CLOCK_PERIOD: 10, FP_CORE_UTIL: 40, EXTRA_EXCLUDED_CELLS: ["sky130_fd_sc_hd__clkdlybuf4s25*"] },
  );

  // Run again: the adder's job in the form, a setting changed, one looked
  // up and added, one LibreLane has not flagged, a time limit; sent as
  // the changes to its job.
  await page.click(`#flow-list li[data-id="${ADDER.id}"]`);
  await until(`document.querySelector("#flow")?.dataset.picked === "${ADDER.id}"`, "the adder picked again");
  expect("no Stop on a run that has ended", await page.locator("#flow-stop").count(), 0);
  await page.click("#flow-again");
  await until(`document.querySelector("#flow-start h2")?.textContent === "Run ${ADDER.id} again"`, "the form, with the adder's job");
  expect("its top, name and settings", [await page.inputValue("#flow-top"), await page.inputValue("#flow-name"), JSON.parse(await page.inputValue("#flow-config"))], ["top", "adder4", { CLOCK_PERIOD: 10, FP_CORE_UTIL: 40 }]);
  expect("its files", await page.locator("#flow-job-files li").evaluateAll((items) => items.map((item) => item.dataset.name)), ["adder4.v"]);
  await page.fill("#flow-setting", "PL_MAX_DISPLACEMENT_Y");
  expect("a setting looked up: its type, units, default and use", (await page.textContent("#flow-setting-about")).replace(/\s+/g, " ").trim(), "PL_MAX_DISPLACEMENT_Y · int · µm · default 100: How far an instance can be moved along the Y-axis in detailed placement.");
  await page.fill("#flow-config", '{"CLOCK_PERIOD": 40, "CLOCK_PERIODE": 40}');
  expect("one LibreLane has not", await page.textContent("#flow-unknown"), "Not one of LibreLane's settings: CLOCK_PERIODE");
  await page.fill("#flow-config", '{"CLOCK_PERIOD": 40}');
  expect("none now", await page.locator("#flow-unknown").count(), 0);
  await page.click("#flow-setting-add");
  expect("added with its default", JSON.parse(await page.inputValue("#flow-config")), { CLOCK_PERIOD: 40, PL_MAX_DISPLACEMENT_Y: 100 });
  await page.fill("#flow-timeout", "nope");
  expect("a time limit is hours", await page.locator("#flow-job-problems li").allTextContents(), ["the time limit is a number of hours, more than 0"]);
  await page.fill("#flow-timeout", "4");
  await page.click("#flow-send");
  await until(`document.querySelector("#flow")?.dataset.picked === "${AGAIN_ID}"`, "the run made again, picked");
  expect("sent as changes: one set otherwise, one taken away, one added", againAsked.at(-1), { config: { CLOCK_PERIOD: 40, PL_MAX_DISPLACEMENT_Y: 100, FP_CORE_UTIL: null }, name: "adder4", pdk: "sky130A", timeout_s: 14400 });
  // Stopped while it waits: asked first, then failed as stopped.
  await page.click("#flow-stop");
  await until(() => document.querySelector("#flow-run .status")?.textContent === "failed", "stopped");
  expect("stopped on the server", asked.includes(`POST /api/runs/${AGAIN_ID}/stop`), true);
  expect("no Stop now", await page.locator("#flow-stop").count(), 0);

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
console.log("flow: runs listed and filtered, a run's summary, log by steps, files read and zipped, its layout drawn by layer, a run deleted, a run started and followed live, as the server has them");
