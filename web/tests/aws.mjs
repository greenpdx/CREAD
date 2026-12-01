// The AWS FPGA view, in a headless browser, against the real agent
// (`creda aws serve`), which works through stand-ins: for `aws`, the
// script `creda_aws`'s own test uses, an account kept in a folder; for
// SSH to an F2, `creda fpga serve` on the counter, the FPGA's stand-in.
// The agent says what is ready; a design is sent from the page and built
// (the build machine's part played here: its log, its status, the AFI);
// the AFI is run on an F2 (its start played here); the counter is driven
// from the page, reset, counted and read; Icarus's run of its testbench
// replayed on the F2 and compared, cycle by cycle, an altered run's
// difference found; the F2 stopped. A wrong token
// and an agent that does not answer are said.
//
//   node tests/aws.mjs      after `npm run build`, with `creda` built

import { spawn, spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { preview } from "vite";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const creda = process.env.CREDA_BIN ?? join(root, "target/release/creda");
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
copyFileSync(join(root, "crates/creda_aws/tests/stand-in/aws"), join(world, "aws"));
chmodSync(join(world, "aws"), 0o755);
const counter = join(root, "tests/designs/counter/counter.v");
writeFileSync(join(world, "ssh"), `#!/bin/bash\nprintf '%s\\n' "$@" > ${world}/ssh.args\nexec ${creda} fpga serve ${counter}\n`);
chmodSync(join(world, "ssh"), 0o755);
writeFileSync(
  join(world, "world.json"),
  JSON.stringify({
    account: "123456789012",
    buckets: [],
    roles: [],
    profiles: {},
    images: [{ ImageId: "ami-rocky", Name: "FPGA Developer AMI(Rocky Linux)-1.19.3", CreationDate: "2026-02-01" }],
    quota: 96,
    fpga_images: {},
  }),
);
const env = {
  ...process.env,
  CREDA_AWS_CLI: join(world, "aws"),
  CREDA_AWS_WORLD: world,
  CREDA_AWS_CONFIG: join(world, "config/aws.json"),
  CREDA_SSH: join(world, "ssh"),
};
const set = spawnSync(creda, ["aws", "setup", "--region", "us-east-1", "--ssh-from", "203.0.113.7/32"], { env, encoding: "utf8" });
if (set.status !== 0) throw new Error(`setup: ${set.stderr}`);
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

const agent = spawn(creda, ["aws", "serve", "--listen", "127.0.0.1:0"], { env, stdio: ["ignore", "pipe", "inherit"] });
const agentUrl = await new Promise((resolve, reject) => {
  let said = "";
  agent.stdout.on("data", (chunk) => {
    said += chunk;
    const found = /the agent at (http:\/\/[^/]+)\/api\/aws\/, its token (\w+)/.exec(said);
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
  const page = await browser.newPage({ viewport: { width: 1400, height: 800 }, acceptDownloads: true });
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
  await until(() => document.querySelector("#aws-doctor.ready") !== null, "the agent ready");
  expect(
    "what is ready",
    await page.locator("#aws-doctor li").evaluateAll((items) => items.map((item) => item.className)),
    ["ok", "ok", "ok", "ok", "ok"],
  );
  expect("no problem", await page.locator("#aws-problem").count(), 0);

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
  expect("listed so", await page.textContent(`#aws-runs li[data-id="${run}"] .status`), "AFI available");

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

  // ---- stopped ----
  await page.click("#aws-session-stop");
  await until(() => document.querySelector("#aws")?.dataset.sessions === "0", "the F2 gone");
  expect("ended", readWorld().instances.find((each) => each.Tags.some((tag) => tag.Value === session)).State.Name, "terminated");
  expect("nothing picked", (await data("#aws")).pane, "none");

  // LibreLane's view and back.
  await page.click("#aws-librelane");
  await until(() => document.querySelector("#flow") !== null, "LibreLane's view");
  await page.click("#flow-aws");
  await until(() => document.querySelector("#aws")?.dataset.runs === "1", "back, the build listed");

  // An agent that does not answer: said so.
  await page.fill("#aws-agent", "http://127.0.0.1:9");
  await page.locator("#aws-agent").blur();
  await until(() => document.querySelector("#aws")?.dataset.answers === "false", "the light off");
  expect("said so", (await page.textContent("#aws-problem")).includes("does not answer"), true);
  await page.click("#aws-close");
  expect("closed", await page.locator("#aws").count(), 0);
  expect("errors in the page", errors, []);
  expect("nothing left in the bucket's runs but the one", readdirSync(join(world, "s3", bucket, "runs")), [run]);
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
console.log("aws: the agent's readiness, a build sent and followed to its AFI, the AFI on an F2, the counter reset, counted and wrapped from the page, Icarus's run of its testbench replayed on the F2 the same and an altered one found at its cycle, the F2 stopped; a wrong token and an agent away said");
