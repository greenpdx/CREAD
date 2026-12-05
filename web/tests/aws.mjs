// The FPGA view, in a headless browser, against the real agent
// (`creda-fpga serve`, from the server's repository: CReda keeps no FPGA
// code), which works through stand-ins: for `aws`, the script the agent's
// own test uses, an account kept in a folder; for SSH to an F2,
// `creda-fpga stand-in serve` on the counter, the FPGA's stand-in.
// The agent says what is ready; a design is sent from the page and built
// (the build machine's part played here: its log, its status, the AFI);
// the AFI is run on an F2 (its start played here); the counter is driven
// from the page, reset, counted and read; Icarus's run of its testbench
// replayed on the F2 and compared, cycle by cycle, an altered run's
// difference found; the F2 stopped. A wrong token
// and an agent that does not answer are said.
//
//   CREDA_FPGA_DIR=<the server's fpga/ folder> node tests/aws.mjs
//
// after `npm run build`, and `cargo build --release` in that folder.

import { spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { preview } from "vite";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const fpgaDir = process.env.CREDA_FPGA_DIR;
if (!fpgaDir) {
  console.error("aws: CREDA_FPGA_DIR is not set: the agent is in the server's repository, its fpga/ folder");
  process.exit(1);
}
const creda = join(fpgaDir, "target/release/creda-fpga");
const executablePath = process.env.CHROMIUM ?? "/usr/bin/chromium-headless-shell";
const failures = [];
const expect = (what, got, wanted) => {
  if (JSON.stringify(got) !== JSON.stringify(wanted)) {
    failures.push(`${what}: got ${JSON.stringify(got)}, expected ${JSON.stringify(wanted)}`);
  }
};

// ---- the account, kept in a folder ----

const world = join(root, "target/aws/page");
rmSync(world, { recursive: true, force: true });
mkdirSync(world, { recursive: true });
copyFileSync(join(fpgaDir, "crates/creda_aws/tests/stand-in/aws"), join(world, "aws"));
chmodSync(join(world, "aws"), 0o755);
const counter = join(root, "tests/designs/counter/counter.v");
writeFileSync(join(world, "ssh"), `#!/bin/bash\nprintf '%s\\n' "$@" > ${world}/ssh.args\nexec ${creda} stand-in serve ${counter}\n`);
chmodSync(join(world, "ssh"), 0o755);
writeFileSync(
  join(world, "world.json"),
  JSON.stringify({
    account: "123456789012",
    buckets: [],
    roles: [],
    profiles: {},
    images: [{ ImageId: "ami-rocky", Name: "FPGA Developer AMI(Rocky Linux)-1.19.3", CreationDate: "2026-02-01" }],
    // No F instances yet, as a new account.
    quota: 0,
    fpga_images: {},
    prices: { "us-east-1": { "r6i.2xlarge": 0.504, "f2.6xlarge": 1.98 } },
  }),
);
const env = {
  ...process.env,
  CREDA_AWS_CLI: join(world, "aws"),
  CREDA_AWS_WORLD: world,
  CREDA_AWS_CONFIG: join(world, "config/aws.json"),
  CREDA_SSH: join(world, "ssh"),
  CREDA_SSH_FROM: "203.0.113.7/32",
};
// Nothing set up: the page does it.
const readWorld = () => JSON.parse(readFileSync(join(world, "world.json"), "utf8"));
const editWorld = (change) => {
  const now = readWorld();
  change(now);
  writeFileSync(join(world, "world.json"), JSON.stringify(now));
};
const bucket = "creda-fpga-123456789012-us-east-1";
const object = (key, text) => {
  const path = join(world, "s3", bucket, key);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
};

// ---- the agent ----

const agent = spawn(creda, ["serve", "--listen", "127.0.0.1:0"], { env, stdio: ["ignore", "pipe", "inherit"] });
const agentUrl = await new Promise((resolve, reject) => {
  let said = "";
  agent.stdout.on("data", (chunk) => {
    said += chunk;
    const found = /the agent at (https:\/\/[^/]+)\/api\/aws\/, its token (\w+)/.exec(said);
    if (found) resolve(found[1]);
  });
  agent.on("exit", (code) => reject(new Error(`the agent ended: ${code}`)));
});
const token = readFileSync(join(world, "config/aws_token"), "utf8").trim();

const server = await preview({ preview: { port: 0, host: "127.0.0.1" }, logLevel: "error" });
// Looked at again every half second, not 15.
const url = `http://127.0.0.1:${server.httpServer.address().port}/?aws=${encodeURIComponent(agentUrl)}&awspoll=500`;
const browser = await chromium.launch({ executablePath });
try {
  // The agent's certificate is self-signed, made for this run: trusted here
  // as a person trusts it once, by accepting it.
  const page = await browser.newPage({ viewport: { width: 1400, height: 800 }, acceptDownloads: true, ignoreHTTPSErrors: true });
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => message.type() === "error" && !/Failed to load resource/.test(message.text()) && errors.push(message.text()));
  await page.goto(url);
  const data = (selector) => page.evaluate((selector) => ({ ...document.querySelector(selector)?.dataset }), selector);
  const until = (test, what, arg, timeout = 15000) =>
    page.waitForFunction(test, arg, { timeout }).catch(() => {
      failures.push(`not seen in time: ${what}`);
    });

  // No token yet: the agent answers, but asks for it.
  await until(() => document.querySelector("#aws")?.dataset.answers === "true", "the agent answers");
  await until(() => document.querySelector("#aws-problem")?.textContent.includes("token"), "the token asked for");
  await page.fill("#aws-token", "wrong");
  await page.press("#aws-token", "Enter");
  await page.locator("#aws-token").blur();
  await until(() => document.querySelector("#aws-problem")?.textContent.includes("token is wanted"), "a wrong token said");
  await page.fill("#aws-token", token);
  await page.locator("#aws-token").blur();
  // ---- from nothing: set up from the page ----
  await until(() => document.querySelector("#aws-setup") !== null, "the setup asked for");
  const checks = () => page.locator("#aws-doctor li").evaluateAll((items) => items.map((item) => `${item.dataset.key}:${item.className}`));
  expect("what is ready", await checks(), ["credentials:ok", "setup:bad"]);
  expect("nothing to build with yet", await page.locator("#aws-new").isDisabled(), false);
  await page.fill("#aws-region", "us-east-1");
  await page.fill("#aws-setup-limit", "10");
  await page.click("#aws-setup-go");
  await until(() => document.querySelector("#aws-setup") === null, "set up");
  expect("ready but for F instances", await checks(), ["credentials:ok", "bucket:ok", "role:ok", "ami:ok", "quota:bad", "limit:ok"]);
  const quota = page.locator('#aws-doctor li[data-key="quota"]');
  expect("how to have them", (await quota.textContent()).includes('Ask AWS for 24 vCPUs or more of "Running On-Demand F instances" in us-east-1'), true);
  expect("where", await quota.locator("a.fix-link").getAttribute("href"), "https://us-east-1.console.aws.amazon.com/servicequotas/home/services/ec2/quotas/L-74FC7D96");
  expect("made in the account", [readWorld().buckets, readWorld().roles], [["creda-fpga-123456789012-us-east-1"], ["creda-fpga-build"]]);
  // AWS grants them; checked again.
  editWorld((now) => {
    now.quota = 96;
  });
  await page.click("#aws-check");
  await until(() => document.querySelector("#aws-doctor.ready") !== null, "the agent ready");
  expect("no problem", await page.locator("#aws-problem").count(), 0);
  // What it costs, before anything runs.
  expect("nothing runs", await page.locator("#aws-running li[data-kind]").count(), 0);
  expect("the prices", (await page.textContent("#aws-costs")).includes("A build: $0.50 an hour (r6i.2xlarge), an hour or two. An F2: $1.98 an hour (f2.6xlarge)"), true);
  expect("the limit", await page.textContent("#aws-cost-total"), "$0.00 an hour now, of a limit of $10.00");

  // ---- a build, sent from the page ----
  await page.click("#aws-new");
  await page.setInputFiles("#aws-add-files", counter);
  await until(() => document.querySelector("#aws-files li[data-name]") !== null, "the file taken");
  expect("the file taken", await page.locator("#aws-files li[data-name]").evaluateAll((items) => items.map((item) => item.dataset.name)), ["counter.v"]);
  expect("its top found", await page.inputValue("#aws-top"), "counter");
  await page.click("#aws-send");
  await until(() => document.querySelector("#aws")?.dataset.pane === "run", "the build shown");
  const run = (await data("#aws-run")).id;
  expect("the build listed", await page.locator("#aws-runs li").evaluateAll((items) => items.map((item) => item.dataset.id)), [run]);
  await until(() => document.querySelector("#aws-run")?.dataset.build === "starting", "the build starting");
  expect("not yet to be run", await page.locator("#aws-run-start").isDisabled(), true);
  const started = readWorld().started;
  expect("one build machine", started.length, 1);
  expect("of the build's type", started[0].args[started[0].args.indexOf("--instance-type") + 1], "r6i.2xlarge");
  await page.click("#aws-refresh");
  await until(() => document.querySelector("#aws-running li[data-kind='build']") !== null, "the build machine's cost shown");
  expect("its cost", (await page.textContent("#aws-running li[data-kind='build']")).includes("$0.50 an hour"), true);
  expect("the total", await page.textContent("#aws-cost-total"), "$0.50 an hour now, of a limit of $10.00");

  // The build machine's part: its log, then its AFI.
  object(`runs/${run}/build.log`, "HDK set up\nVivado: synthesis\n");
  object(`runs/${run}/status.json`, JSON.stringify({ status: "building", detail: "Vivado: synthesis, placement and routing" }));
  // Followed: no asking again by hand.
  await until(() => document.querySelector("#aws-run")?.dataset.build === "building" && document.querySelector("#aws-log")?.textContent !== "no log yet", "building, and its log");
  expect("its log", await page.textContent("#aws-log"), "HDK set up\nVivado: synthesis\n");
  object(`runs/${run}/status.json`, JSON.stringify({ status: "built", detail: "the AFI is being made" }));
  object(`runs/${run}/afi.json`, JSON.stringify({ FpgaImageId: "afi-0abc", FpgaImageGlobalId: "agfi-0def" }));
  editWorld((now) => {
    now.fpga_images["afi-0abc"] = { Code: "available" };
  });
  await until(() => document.querySelector("#aws-run")?.dataset.image === "available", "the AFI available");
  expect("its ids", (await page.textContent("#aws-run-state")).includes("afi-0abc agfi-0def"), true);
  await until((run) => document.querySelector(`#aws-runs li[data-id="${run}"] .status`)?.textContent === "AFI available", "listed so", run);

  // ---- where it is on the FPGA: its layout ----
  // Its interchange files not made yet: said, and how.
  await page.click("#aws-run-tab-layout");
  await until(() => document.querySelector("#aws-layout")?.dataset.state === "none", "no layout yet said");
  expect("how to have one", (await page.textContent("#aws-layout-problem")).includes(`creda-fpga interchange ${run}`), true);
  // The interchange job's part: the counter's real files, from the server's tests.
  const interchange = join(fpgaDir, "crates/creda_interchange/tests/data");
  for (const [from, key] of [
    ["counter.phys", `runs/${run}/interchange/cl_routed.phys`],
    ["counter_routes.tsv", `runs/${run}/interchange/cl_routes.tsv`],
    ["counter_utilization.rpt", `runs/${run}/interchange/cl_utilization.rpt`],
    ["counter.grid.json.gz", "devices/xcvu47p-fsvh2892-2-e.grid.json.gz"],
  ]) {
    mkdirSync(dirname(join(world, "s3", bucket, key)), { recursive: true });
    copyFileSync(join(interchange, from), join(world, "s3", bucket, key));
  }
  object(`runs/${run}/interchange/part.txt`, "xcvu47p-fsvh2892-2-e\n");
  object(`runs/${run}/interchange/status.json`, JSON.stringify({ status: "done", time: 1, detail: "the interchange files" }));
  await page.click("#aws-run-tab-log");
  await page.click("#aws-run-tab-layout");
  await until(() => document.querySelector("#aws-layout")?.dataset.state === "shown", "the layout shown", undefined, 30000);
  const laid = await data("#aws-layout");
  expect("its sites", laid.sites, "104");
  expect("its nets", Number(laid.nets) > 300, true);
  expect("the sites by type", await page.textContent("#aws-layout-sites"), "104 sites: BUFGCE 1, LAGUNA 4, SLICEL 43, SLICEM 56");
  expect("what it uses, as Vivado counts", await page.textContent("#aws-layout-use"), "193 LUTs, 158 flip-flops");
  expect("no tiles yet, zoomed out", laid.tiles, "0");
  // Zoomed in about a site the counter uses: the tiles in view asked for
  // and drawn; the site under the pointer named, its cells said, and its
  // tile.
  const onScreen = async (row, column) => {
    const [left, top, scale] = (await data("#aws-layout")).camera.split(" ").map(Number);
    const rect = await page.locator("#aws-layout canvas").boundingBox();
    return [rect.x + (column + 0.5 - left) * scale, rect.y + (row + 0.5 - top) * scale];
  };
  let [x, y] = await onScreen(436, 514);
  await page.mouse.move(x, y);
  await page.mouse.wheel(0, -1500);
  await until(() => Number(document.querySelector("#aws-layout")?.dataset.tiles) > 0, "the tiles in view asked for");
  [x, y] = await onScreen(436, 514);
  await page.mouse.move(x, y);
  await until(() => document.querySelector("#aws-layout")?.dataset.pointer === "436 514", "the pointer on the site's tile");
  await until(() => document.querySelector('#aws-layout-tip [data-site="SLICE_X151Y299"]') !== null, "a site's name under the pointer");
  expect("its cells", (await page.textContent('#aws-layout-tip [data-site="SLICE_X151Y299"]')).includes("FDRE"), true);
  await until(() => document.querySelector("#aws-layout-tip")?.textContent.includes("CLEL_R_X96Y299 (CLEL_R)"), "the tile under the pointer named");
  // A net found by name, and lit.
  await page.fill("#aws-layout-filter", "clk_main_a0");
  await until(() => document.querySelectorAll("#aws-layout-list li").length === 1, "the net found");
  await page.click("#aws-layout-list li");
  expect("lit", (await data("#aws-layout")).selected, "WRAPPER/IO_SHIM/RL_CLKS/clk_main_a0");
  await page.click("#aws-run-tab-log");
  expect("the log again", await page.locator("#aws-log").count(), 1);

  // ---- an F2 refused: over the limit, then by AWS ----
  await page.fill("#aws-limit", "1");
  await page.click("#aws-limit-set");
  await until(() => document.querySelector("#aws-cost-total")?.textContent.endsWith("of a limit of $1.00"), "the limit lowered");
  await page.click("#aws-run-start");
  await until(() => document.querySelector("#aws-run-problem") !== null, "the limit said");
  expect("over the limit", await page.textContent("#aws-run-problem"), "an f2.6xlarge costs $1.98 an hour, and with what runs now ($0.50 an hour) that is over the limit of $1.00 an hour: stop something, or raise the limit");
  await page.fill("#aws-limit", "10");
  await page.click("#aws-limit-set");
  await until(() => document.querySelector("#aws-cost-total")?.textContent.endsWith("of a limit of $10.00"), "the limit raised");
  editWorld((now) => {
    now.refuse = "An error occurred (VcpuLimitExceeded) when calling the RunInstances operation: You have requested more vCPU capacity than your current vCPU limit of 0 allows.";
  });
  await page.click("#aws-run-start");
  await until(() => document.querySelector("#aws-run-problem a") !== null, "AWS's refusal said");
  expect("in words", (await page.textContent("#aws-run-problem")).startsWith("AWS refused starting an f2.6xlarge to run on: the account may not run that many vCPUs of that kind in us-east-1."), true);
  expect("where to ask", await page.getAttribute("#aws-run-problem a", "href"), "https://us-east-1.console.aws.amazon.com/servicequotas/home/services/ec2/quotas/L-74FC7D96");
  editWorld((now) => {
    now.refuse = null;
  });

  // ---- on an F2 ----
  await page.click("#aws-run-start");
  await until(() => document.querySelector("#aws")?.dataset.pane === "session", "the session shown");
  const session = (await data("#aws-session")).id;
  if (!session) throw new Error("no session shown");
  expect("the F2 starting", (await data("#aws-session")).status, "starting");
  // The build, over, is not looked at again: the F2 stays shown.
  await page.waitForTimeout(2000);
  expect("the F2 still shown", (await data("#aws")).pane, "session");
  const f2 = readWorld().started[1];
  expect("an F2", f2.args[f2.args.indexOf("--instance-type") + 1], "f2.6xlarge");
  expect("its AFI", f2.user_data.includes("fpga-load-local-image -S 0 -I agfi-0def"), true);
  expect("no drive yet", await page.locator("#aws-drive").count(), 0);
  // Its start's part: ready.
  object(`sessions/${session}/status.json`, JSON.stringify({ status: "ready", detail: "the AFI loaded on slot 0" }));
  await until(() => (document.querySelector("#aws-outputs td.value")?.textContent ?? "") !== "", "the outputs read");
  expect("its inputs", await page.locator("#aws-inputs tr[data-name]").evaluateAll((rows) => rows.map((row) => row.dataset.name)), ["rst", "en"]);
  expect("its outputs", await page.locator("#aws-outputs tr[data-name]").evaluateAll((rows) => rows.map((row) => row.dataset.name)), ["q", "wrap"]);
  const ssh = readFileSync(join(world, "ssh.args"), "utf8").trim().split("\n");
  expect("over SSH as the agent's user", ssh.slice(-6), ["creda@198.51.100.20", "sudo", "/usr/bin/python3", "/opt/creda/creda_fpga.py", "--slot", "0"]);

  const output = (name) => page.textContent(`#aws-outputs tr[data-name="${name}"] td.value`);
  const stepped = async (cycles, what) => {
    const before = (await page.textContent("#aws-cycles")) ?? "";
    await page.fill("#aws-step", String(cycles));
    await page.click("#aws-step-go");
    await until((before) => document.querySelector("#aws-cycles")?.textContent !== before, what, before);
  };
  // Reset, then five counted.
  await page.fill('#aws-inputs tr[data-name="rst"] input', "1");
  await stepped(2, "reset");
  expect("reset", await output("q"), "0x0");
  await page.fill('#aws-inputs tr[data-name="rst"] input', "0");
  await page.fill('#aws-inputs tr[data-name="en"] input', "1");
  await stepped(5, "counted");
  expect("five counted", [await output("q"), await page.textContent("#aws-cycles")], ["0x5", "7 cycles"]);
  // To 255: wrap.
  await stepped(250, "to the top");
  expect("at the top", [await output("q"), await output("wrap")], ["0xff", "0x1"]);
  expect("what was done, newest first", (await page.locator("#aws-history li").first().textContent()).startsWith("257: rst=0 en=1 → q=0xff wrap=0x1"), true);
  // A value too wide: said, nothing done.
  await page.fill('#aws-inputs tr[data-name="en"] input', "2");
  await page.click("#aws-apply");
  await until(() => document.querySelector("#aws-session-problem") !== null, "a value too wide said");
  expect("said", await page.textContent("#aws-session-problem"), "`en`: `2` is wider than 1 bits");

  // ---- beside the simulation: Icarus's run of the counter's testbench ----
  const reference = readFileSync(join(root, "target/ref/counter/ref.vcd"), "utf8");
  const pick = async (name, text) => {
    await page.setInputFiles("#aws-replay-file", { name, mimeType: "text/plain", buffer: Buffer.from(text) });
  };
  // Where the design is, not said: the top's name taken, and not there.
  await pick("ref.vcd", reference);
  await until(() => document.querySelector("#aws-replay-problem") !== null, "the scope not found said");
  expect("said", await page.textContent("#aws-replay-problem"), "the run has no `counter.clk`: is `counter` where the design is in it?");
  await page.fill("#aws-replay-scope", "tb.dut");
  await pick("ref.vcd", reference);
  await until(() => document.querySelector("#aws-compare") !== null, "the run compared");
  expect("the same", [(await data("#aws-compare")).same, (await data("#aws-compare")).cycles], ["true", "261"]);
  expect("said so", (await page.textContent("#aws-compare p")).trim().replace(/\s+/g, " "), "ref.vcd, 261 cycles of tb.dut, 2340 bits the run knew: the F2 the same");
  // Both runs saved.
  const [saved] = await Promise.all([page.waitForEvent("download"), page.click("#aws-both")]);
  expect("both saved", saved.suggestedFilename(), "counter_fpga.vcd");
  const both = readFileSync(await saved.path(), "utf8");
  expect("both in it", [both.includes("$scope module fpga $end"), both.includes("$scope module simulation $end")], [true, true]);
  // A run whose q is 7 where the counter gives 5: found there, and for
  // the 3 idle cycles after, until q next changes in the run.
  const altered = reference.replace(/^b101 '$/m, "b111 '");
  expect("the run altered", altered !== reference, true);
  await pick("altered.vcd", altered);
  await until(() => document.querySelector("#aws-compare")?.dataset.same === "false", "the difference found");
  const first = await page.locator("#aws-differences li").first();
  expect("in q", await first.getAttribute("data-output"), "q");
  expect("q seen as 7 against 5", (await first.textContent()).includes("is 00000111 in the run, 00000101 on the F2"), true);
  expect("four cycles", (await page.textContent("#aws-compare p")).trim().replace(/\s+/g, " "), "altered.vcd, 261 cycles of tb.dut, 2340 bits the run knew: 4 cycles differ");
  // The page's own run: it simulates the demo, not the counter.
  await page.click("#aws-replay-sim");
  await until(() => document.querySelector("#aws-replay-problem") !== null, "the page's own run refused");
  expect("why", /^the page (is not simulating|simulates `\w+`, and the F2 has `counter`)/.test(await page.textContent("#aws-replay-problem")), true);

  // ---- a build that does not meet timing: said, its report shown ----
  await page.click("#aws-new");
  await page.click("#aws-send");
  await until((first) => document.querySelector("#aws")?.dataset.pane === "run" && document.querySelector("#aws-run")?.dataset.id !== first, "a second build", run);
  const late = (await data("#aws-run")).id;
  object(`runs/${late}/reports/cl_creda.2026_11_30.post_route_timing.rpt`, "Timing constraints are not met.\nWNS -1.234 ns: CREDA/dut/q_reg[7]\n");
  object(`runs/${late}/reports/cl_creda.2026_11_30.post_route_util.rpt`, "CLB LUTs 0.01%\n");
  object(`runs/${late}/status.json`, JSON.stringify({ status: "failed", detail: "timing not met: see the timing reports" }));
  await until(() => document.querySelector("#aws-trouble")?.dataset.key === "timing", "timing not met said");
  expect("what to do", (await page.textContent("#aws-trouble")).includes("shorten the longest path"), true);
  await until(() => document.querySelector("#aws-report")?.textContent.startsWith("Timing"), "its timing report shown");
  expect("the report", await page.textContent("#aws-report"), "Timing constraints are not met.\nWNS -1.234 ns: CREDA/dut/q_reg[7]\n");
  expect("and the others to open", await page.locator("#aws-reports button").evaluateAll((items) => items.map((item) => item.textContent)), ["post_route_timing.rpt", "post_route_util.rpt"]);
  await page.click('#aws-reports button[data-name="cl_creda.2026_11_30.post_route_util.rpt"]');
  await until(() => document.querySelector("#aws-report")?.textContent === "CLB LUTs 0.01%\n", "another report");

  // ---- a build machine stopped by hand, from what runs ----
  await page.click("#aws-refresh");
  await until(() => document.querySelectorAll("#aws-running li[data-kind='build']").length === 2, "both build machines running");
  await page.click(`#aws-running li[data-id="${late}"] .aws-stop-build`);
  await until(() => document.querySelectorAll("#aws-running li[data-kind='build']").length === 1, "one stopped");
  expect("ended", readWorld().instances.find((each) => each.Tags.some((tag) => tag.Key === "creda-run" && tag.Value === late) && !each.Tags.some((tag) => tag.Key === "creda-session")).State.Name, "terminated");

  // ---- a build deleted ----
  // The first: its machine still up (and on an F2): refused, in words.
  const runs = join(world, "s3", bucket, "runs");
  await page.click(`#aws-runs li[data-id="${run}"]`);
  await until((run) => document.querySelector("#aws-run")?.dataset.id === run && document.querySelector("#aws-run")?.dataset.image === "available", "the first build shown", run);
  page.once("dialog", (dialog) => dialog.accept());
  await page.click("#aws-run-delete");
  await until(() => document.querySelector("#aws-run-problem")?.textContent.includes("has a machine running"), "a build still up not deleted");
  expect("kept", readdirSync(runs).includes(run), true);
  // The second: asked first. No: nothing deleted. Yes: gone.
  await page.click(`#aws-runs li[data-id="${late}"]`);
  await until((late) => document.querySelector("#aws-run")?.dataset.id === late && document.querySelector("#aws-run")?.dataset.build === "failed", "the second build shown", late);
  let asked = "";
  page.once("dialog", (dialog) => {
    asked = dialog.message();
    void dialog.dismiss();
  });
  await page.click("#aws-run-delete");
  await page.waitForTimeout(500);
  expect("asked first", asked.startsWith(`Delete build ${late}`) && asked.endsWith("It cannot be undone."), true);
  expect("not deleted when not wanted", readdirSync(runs).includes(late), true);
  page.once("dialog", (dialog) => void dialog.accept());
  await page.click("#aws-run-delete");
  await until(() => document.querySelector("#aws")?.dataset.pane === "none" && document.querySelector(".aws-deleted") !== null, "the second build deleted");
  expect("said what went", await page.textContent(".aws-deleted"), `its files deleted: s3://${bucket}/runs/${late}/`);
  expect("not listed", await page.locator(`#aws-runs li[data-id="${late}"]`).count(), 0);
  expect("its files gone", readdirSync(runs).includes(late), false);

  // ---- stopped ----
  await page.click(`#aws-sessions li[data-id="${session}"]`);
  await until(() => document.querySelector("#aws")?.dataset.pane === "session" && (document.querySelector("#aws-outputs td.value")?.textContent ?? "") !== "", "the F2 shown again, read");
  // Looked at, its inputs left as they were (en at 1 still, though the
  // field was left at 2).
  expect("a look", /^\d+: looked → q=0x[0-9a-f]+ wrap=0x[01]$/.test(await page.locator("#aws-history li").first().textContent()), true);
  await page.click("#aws-session-stop");
  await until(() => document.querySelector("#aws")?.dataset.sessions === "0", "the F2 gone");
  expect("ended", readWorld().instances.find((each) => each.Tags.some((tag) => tag.Value === session)).State.Name, "terminated");
  expect("nothing picked", (await data("#aws")).pane, "none");

  // LibreLane's view and back.
  await page.click("#aws-librelane");
  await until(() => document.querySelector("#flow") !== null, "LibreLane's view");
  await page.click("#flow-aws");
  await until(() => document.querySelector("#aws")?.dataset.runs === "1", "back, the builds listed");

  // An agent that does not answer: said so.
  await page.fill("#aws-agent", "https://127.0.0.1:9");
  await page.locator("#aws-agent").blur();
  await until(() => document.querySelector("#aws")?.dataset.answers === "false", "the light off");
  expect("said so", (await page.textContent("#aws-problem")).includes("does not answer"), true);
  expect("and the certificate's part", (await page.textContent("#aws-no-agent")).includes("https://127.0.0.1:9/api/aws/health"), true);
  await page.click("#aws-close");
  expect("closed", await page.locator("#aws").count(), 0);
  expect("errors in the page", errors, []);
  expect("the bucket's runs", readdirSync(join(world, "s3", bucket, "runs")), [run]);
} catch (error) {
  failures.push(`stopped: ${error.message}`);
} finally {
  await browser.close();
  server.httpServer.close();
  agent.kill();
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
console.log("aws: set up from the page from nothing, F instances asked for, the costs and limit shown, an F2 refused over the limit and by AWS in words, the agent's readiness, a build sent and followed to its AFI, the AFI on an F2, the counter reset, counted and wrapped from the page, its layout on the FPGA drawn from its interchange files (its sites, tiles and nets), Icarus's run of its testbench replayed on the F2 the same and an altered one found at its cycle, the F2 stopped; a wrong token and an agent away said");
