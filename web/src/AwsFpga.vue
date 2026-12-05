<script setup lang="ts">
// The FPGA view, beside LibreLane's: a design built for an F2 FPGA by
// the agent (`creda-fpga serve`, in the server's repository), its build followed to an AFI; the AFI
// run on an F2, and the design driven there as in simulation: inputs set,
// cycles stepped, outputs read. The agent holds AWS; the page its token.
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { type AwsRun, type AwsSession, AwsAgent, type Check, type Costs, DEFAULT_AGENT, type DesignMap, dollars, runOver, runState } from "./aws";
import { modulesIn, sizeOf, topOf } from "./flow";
import FpgaLayout from "./FpgaLayout.vue";
import Said from "./Said.vue";
import { download } from "./storage";

const props = defineProps<{
  agent?: string;
  poll?: number;
  projectVerilog?: () => Record<string, string>;
  simulationRun?: () => Promise<{ top: string; vcd: string } | null>;
}>();
defineEmits<{ close: []; librelane: [] }>();

const AGENT_KEY = "creda.aws.agent";
const TOKEN_KEY = "creda.aws.token";
const kept = (key: string): string => {
  try {
    return localStorage.getItem(key) ?? "";
  } catch {
    return "";
  }
};
const keep = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Not kept: asked again next time.
  }
};

const agentUrl = ref(props.agent || kept(AGENT_KEY) || DEFAULT_AGENT);
/// Where a browser that does not trust the agent's certificate yet is sent to accept it.
const healthUrl = computed(() => `${agentUrl.value.replace(/\/+$/, "")}/api/aws/health`);
const token = ref(kept(TOKEN_KEY));
const agent = computed(() => new AwsAgent(agentUrl.value.trim(), token.value.trim()));
const answers = ref<boolean | null>(null);
const problem = ref("");
const checks = ref<Check[]>([]);
const ready = computed(() => checks.value.length > 0 && checks.value.every((check) => check.ok));
const setupWanted = computed(() => checks.value.some((check) => !check.ok && check.fix?.how === "setup"));
const costs = ref<Costs | null>(null);
const runs = ref<AwsRun[]>([]);
const sessions = ref<AwsSession[]>([]);

type Pane = { kind: "none" } | { kind: "new" } | { kind: "run"; id: string } | { kind: "session"; id: string };
const pane = ref<Pane>({ kind: "none" });

async function refresh() {
  keep(AGENT_KEY, agentUrl.value.trim());
  keep(TOKEN_KEY, token.value.trim());
  problem.value = "";
  try {
    await agent.value.health();
    answers.value = true;
  } catch (error) {
    answers.value = false;
    problem.value = error instanceof Error ? error.message : String(error);
    return;
  }
  try {
    checks.value = (await agent.value.doctor()).checks;
    // Builds, F2s and costs once there is a setup to have them of.
    if (!checks.value.some((check) => check.key === "setup" || check.key === "credentials" && !check.ok)) {
      [runs.value, sessions.value, costs.value] = await Promise.all([agent.value.runs(), agent.value.sessions(), agent.value.costs()]);
      limitText.value = String(costs.value.limit);
    }
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
  if (pane.value.kind === "run") await showRun(pane.value.id);
  if (pane.value.kind === "session") await showSession(pane.value.id);
}

// ---- made ready: the setup, the limit ----

const region = ref("us-east-1");
const limitText = ref("10");
const settingUp = ref(false);
const setupSaid = ref<string[]>([]);
const setupProblem = ref("");

async function setUp() {
  settingUp.value = true;
  setupProblem.value = "";
  setupSaid.value = [];
  try {
    const limit = Number(limitText.value);
    setupSaid.value = (await agent.value.setup(region.value.trim(), Number.isFinite(limit) && limit > 0 ? limit : null)).said;
    await refresh();
  } catch (error) {
    setupProblem.value = error instanceof Error ? error.message : String(error);
  } finally {
    settingUp.value = false;
  }
}

async function setLimit() {
  problem.value = "";
  try {
    await agent.value.limit(Number(limitText.value));
    costs.value = await agent.value.costs();
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
}

async function stopBuild(id: string) {
  problem.value = "";
  try {
    await agent.value.stopBuild(id);
    await refresh();
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
}

/// How long since, as `1 h 5 min`.
const since = (seconds: number): string => {
  const minutes = Math.max(0, Math.round((Date.now() / 1000 - seconds) / 60));
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
};

// ---- a new build ----

const files = ref<Record<string, string>>({});
const top = ref("");
const sending = ref(false);
const sendProblem = ref("");
const said = ref<string[]>([]);
const modulesOffered = computed(() => Object.values(files.value).flatMap(modulesIn));
const bytesOf = (text: string) => new TextEncoder().encode(text).length;

function newBuild() {
  stopTimer();
  pane.value = { kind: "new" };
  sendProblem.value = "";
  said.value = [];
  if (Object.keys(files.value).length === 0) withFiles(props.projectVerilog?.() ?? {});
}
function withFiles(more: Record<string, string>) {
  files.value = { ...files.value, ...more };
  top.value = topOf(files.value) || top.value;
}
async function addFiles(event: Event) {
  const input = event.target as HTMLInputElement;
  const more: Record<string, string> = {};
  for (const file of Array.from(input.files ?? [])) {
    if (/\.(v|sv|vh|svh)$/.test(file.name)) more[file.name] = await file.text();
  }
  withFiles(more);
  input.value = "";
}
function dropFile(name: string) {
  const left = { ...files.value };
  delete left[name];
  files.value = left;
}
async function send() {
  sending.value = true;
  sendProblem.value = "";
  try {
    const started = await agent.value.build(files.value, top.value.trim());
    said.value = started.said;
    await refresh();
    await showRun(started.id);
  } catch (error) {
    sendProblem.value = error instanceof Error ? error.message : String(error);
  } finally {
    sending.value = false;
  }
}

// ---- a run: its build, its log, its AFI ----

const run = ref<AwsRun | null>(null);
const log = ref("");
const runProblem = ref("");
const reports = ref<string[]>([]);
const reportName = ref("");
const reportText = ref("");
/// The run's log, or its placement and routing on the part.
const runTab = ref<"log" | "layout">("log");
/// What went wrong with a build, in words, and what to do.
const trouble = computed((): { key: string; text: string } | null => {
  const now = run.value;
  if (!now) return null;
  if (now.build === "failed" && now.detail.startsWith("timing not met")) {
    return {
      key: "timing",
      text: "The design does not meet timing on the FPGA, even with its clock paced (8 of the shell's 250 MHz cycles for every path through it): some path is too long. The timing report below names the worst; shorten the longest path (a register in its middle), then build again.",
    };
  }
  if (now.build === "failed" && now.detail.startsWith("not started:")) return { key: "start", text: now.detail.slice("not started: ".length) };
  if (now.build === "failed" && now.detail === "stopped by hand") return { key: "stopped", text: "Stopped by hand: build again to have an AFI." };
  if (now.build === "failed") return { key: "build", text: `The build stopped: ${now.detail}. The end of its log, below, says why.` };
  if (now.image === "failed" || now.image === "unavailable") {
    return { key: "afi", text: `AWS could not make an AFI of the build: ${now.detail}. AWS's logs of it are in the bucket, under runs/${now.id}/afi-logs/.` };
  }
  return null;
});
/// Whether the build's machine may still be running.
const building = computed(() => !!run.value && ["starting", "preparing", "building", "imaging"].includes(run.value.build));

async function openReport(name: string) {
  if (!run.value) return;
  reportName.value = name;
  reportText.value = "…";
  try {
    reportText.value = await agent.value.report(run.value.id, name);
  } catch (error) {
    reportText.value = error instanceof Error ? error.message : String(error);
  }
}
let timer: ReturnType<typeof setTimeout> | undefined;
const stopTimer = () => {
  if (timer !== undefined) clearTimeout(timer);
  timer = undefined;
};
/// Looked at again, while something is still to happen.
function later(again: () => Promise<void>) {
  stopTimer();
  timer = setTimeout(() => void again(), props.poll || 15000);
}

async function showRun(id: string) {
  // Whatever was to be looked at again is not, now: this is.
  stopTimer();
  pane.value = { kind: "run", id };
  runProblem.value = "";
  try {
    const [now, text] = await Promise.all([agent.value.run(id), agent.value.log(id)]);
    if (pane.value.kind !== "run" || pane.value.id !== id) return;
    const fresh = run.value?.id !== id;
    run.value = now;
    log.value = text;
    if (fresh) {
      reportName.value = "";
      reportText.value = "";
    }
    if (now.build !== "built") runTab.value = "log";
    if (runOver(now)) {
      reports.value = await agent.value.reports(id);
      // Timing not met: its report shown at once.
      const timing = reports.value.find((name) => name.endsWith("post_route_timing.rpt"));
      if (now.build === "failed" && now.detail.startsWith("timing not met") && timing && reportName.value === "") await openReport(timing);
    } else {
      reports.value = [];
    }
    // The list says what the build says now.
    runs.value = runs.value.map((each) => (each.id === id ? { ...each, ...now, top: each.top || now.top } : each));
    if (!runOver(now)) later(() => showRun(id));
  } catch (error) {
    runProblem.value = error instanceof Error ? error.message : String(error);
  }
}

/// What deleting the last run deleted, said where it was.
const deleted = ref<string[]>([]);
/// The run deleted, once asked: its AFI and its files go, and it cannot
/// be run again without building it again.
async function deleteRun() {
  const now = run.value;
  // Only the build shown: until its own state has come, `run` is the one
  // shown before it.
  if (!now || pane.value.kind !== "run" || now.id !== pane.value.id) return;
  const what = now.afi ? `its FPGA image ${now.afi} and its files` : "its files";
  if (!window.confirm(`Delete build ${now.id}${now.top ? ` (${now.top})` : ""}: ${what}? It cannot be undone.`)) return;
  runProblem.value = "";
  try {
    deleted.value = await agent.value.deleteRun(now.id);
    runs.value = runs.value.filter((each) => each.id !== now.id);
    stopTimer();
    pane.value = { kind: "none" };
    run.value = null;
    await refresh();
  } catch (error) {
    runProblem.value = error instanceof Error ? error.message : String(error);
  }
}

async function runOnF2() {
  // Only the build shown, as for deleting.
  if (!run.value || pane.value.kind !== "run" || run.value.id !== pane.value.id) return;
  runProblem.value = "";
  try {
    const started = await agent.value.start(run.value.id);
    sessions.value = await agent.value.sessions();
    await showSession(started.id);
  } catch (error) {
    runProblem.value = error instanceof Error ? error.message : String(error);
  }
}

// ---- a session: the design on an F2, driven ----

const session = computed(() => (pane.value.kind === "session" ? sessions.value.find((each) => each.id === (pane.value as { id: string }).id) : undefined));
const map = ref<DesignMap | null>(null);
const values = ref<Record<string, string>>({});
const step = ref(1);
const outputs = ref<Record<string, string>>({});
const cycles = ref<number | null>(null);
const history = ref<string[]>([]);
const driving = ref(false);
const sessionProblem = ref("");

async function showSession(id: string) {
  const fresh = pane.value.kind !== "session" || pane.value.id !== id;
  stopTimer();
  pane.value = { kind: "session", id };
  sessionProblem.value = "";
  if (fresh) {
    map.value = null;
    outputs.value = {};
    cycles.value = null;
    history.value = [];
  }
  try {
    sessions.value = await agent.value.sessions();
    const now = sessions.value.find((each) => each.id === id);
    if (!now) {
      sessionProblem.value = `session ${id}: its F2 is not up`;
      return;
    }
    if (now.status === "ready" && !map.value) {
      map.value = await agent.value.map(id);
      values.value = Object.fromEntries(map.value.inputs.map((port) => [port.name, values.value[port.name] ?? "0"]));
      // A look: what the design gives, its inputs left as they are.
      await drive(0, true);
    } else if (now.status !== "ready" && now.status !== "failed" && now.status !== "ended") {
      later(() => showSession(id));
    }
  } catch (error) {
    sessionProblem.value = error instanceof Error ? error.message : String(error);
  }
}

/// The inputs as set (unless only looking), `steps` cycles, the outputs
/// read.
async function drive(steps: number, look = false) {
  const id = session.value?.id;
  if (!id || !map.value) return;
  driving.value = true;
  sessionProblem.value = "";
  try {
    const reading = await agent.value.io(id, look ? {} : { ...values.value }, steps);
    outputs.value = reading.outputs;
    cycles.value = reading.cycles;
    const set = look ? "looked" : Object.entries(values.value).map(([name, value]) => `${name}=${value}`).join(" ");
    const got = Object.entries(reading.outputs).map(([name, value]) => `${name}=${value}`).join(" ");
    history.value = [`${reading.cycles}: ${set} → ${got}`, ...history.value].slice(0, 200);
  } catch (error) {
    sessionProblem.value = error instanceof Error ? error.message : String(error);
  } finally {
    driving.value = false;
  }
}

// ---- beside the simulation: a run replayed on the F2, compared ----

interface Compared {
  cycles: number;
  bits: number;
  differing: number;
  same: boolean;
  first: { cycle: number; time: number; output: string; simulation: string; fpga: string }[];
  both: string;
  scope: string;
  from: string;
}
const replayScope = ref("");
const replaying = ref("");
const compared = ref<Compared | null>(null);
const replayProblem = ref("");

/// A run (its VCD, named `from`) replayed on the F2 and compared with it.
async function replay(vcd: string, from: string) {
  const id = session.value?.id;
  if (!id || !map.value) return;
  compared.value = null;
  replayProblem.value = "";
  const scope = replayScope.value.trim();
  try {
    // The run's cycles and the comparison are the agent's to work out.
    const cycles = await agent.value.cycles(vcd, map.value, scope);
    replaying.value = `${cycles.count} cycles of ${from} on the F2…`;
    const read = await agent.value.replay(id, cycles);
    const said = await agent.value.compare<Compared>(vcd, map.value, scope, read);
    compared.value = { ...said, scope: cycles.scope, from };
  } catch (error) {
    replayProblem.value = error instanceof Error ? error.message : String(error);
  } finally {
    replaying.value = "";
  }
}

async function replaySimulation() {
  const run = await props.simulationRun?.();
  if (!run) {
    replayProblem.value = "the page is not simulating: start the simulation, run a testbench or step it, then replay it here";
    return;
  }
  if (map.value && run.top !== map.value.top) {
    replayProblem.value = `the page simulates \`${run.top}\`, and the F2 has \`${map.value.top}\`: open the project whose top it is`;
    return;
  }
  replayScope.value = "";
  await replay(run.vcd, "the simulation's run");
}

async function replayFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (file) await replay(await file.text(), file.name);
}

function saveBoth() {
  if (compared.value && map.value) download(`${map.value.top}_fpga.vcd`, compared.value.both, "text/plain");
}

async function stopSession(id: string) {
  sessionProblem.value = "";
  try {
    await agent.value.stop(id);
    sessions.value = await agent.value.sessions();
    if (pane.value.kind === "session" && pane.value.id === id) {
      stopTimer();
      pane.value = { kind: "none" };
    }
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
}

onMounted(refresh);
onBeforeUnmount(stopTimer);
</script>

<template>
  <div id="aws" :data-answers="answers" :data-runs="runs.length" :data-sessions="sessions.length" :data-pane="pane.kind">
    <aside id="aws-side">
      <div class="row">
        <h2>FPGA</h2>
        <span id="aws-light" :class="{ ok: answers === true, bad: answers === false }" :title="answers ? 'The agent answers' : answers === false ? 'The agent does not answer' : ''">●</span>
        <span class="spacer" />
        <button id="aws-librelane" type="button" title="LibreLane's runs: the design as a chip" @click="$emit('librelane')">LibreLane</button>
        <button id="aws-refresh" type="button" title="Ask the agent again" @click="refresh">Refresh</button>
        <button id="aws-close" type="button" title="Back to the sheet" @click="$emit('close')">Close</button>
      </div>
      <p class="transform-what">Transform the design: into a chip using LibreLane or FPGA development</p>
      <label class="field">Agent <input id="aws-agent" v-model="agentUrl" spellcheck="false" @change="refresh" /></label>
      <label class="field">Token <input id="aws-token" v-model="token" type="password" placeholder="as `creda-fpga serve` printed it" @change="refresh" /></label>
      <p v-if="problem" id="aws-problem" class="bad"><Said :text="problem" /></p>
      <div v-if="answers === false" id="aws-no-agent" class="dim">
        The agent runs on the server that holds the AWS credentials: <code>creda-fpga serve</code> there, or <code>creda-fpga service</code> once to keep it running. It prints its token, for the field above.
        If it runs and still does not answer, this browser may not trust its certificate yet: open <a :href="healthUrl" target="_blank" rel="noopener noreferrer">{{ healthUrl }}</a> once and accept it.
      </div>
      <ul v-if="checks.length" id="aws-doctor" :class="{ ready }">
        <li v-for="check in checks" :key="check.key" :data-key="check.key" :class="check.ok ? 'ok' : 'bad'">
          {{ check.ok ? "✓" : "✗" }} {{ check.text }}
          <div v-if="check.fix" class="fix" :data-how="check.fix.how">
            <Said :text="check.fix.text" />
            <a v-if="check.fix.link" class="fix-link" :href="check.fix.link" target="_blank" rel="noopener noreferrer">open in AWS</a>
          </div>
        </li>
      </ul>
      <div v-if="setupWanted" id="aws-setup">
        <label class="field">Region <input id="aws-region" v-model="region" list="aws-regions" spellcheck="false" title="A region with F2 FPGAs" /></label>
        <datalist id="aws-regions"><option value="us-east-1" /><option value="us-west-2" /><option value="eu-west-2" /><option value="ap-southeast-2" /></datalist>
        <label class="field">Spending limit, $ an hour <input id="aws-setup-limit" v-model="limitText" inputmode="decimal" /></label>
        <button id="aws-setup-go" type="button" :disabled="settingUp" @click="setUp">{{ settingUp ? "Setting up…" : "Set up" }}</button>
        <p v-for="line in setupSaid" :key="line" class="dim">{{ line }}</p>
        <p v-if="setupProblem" id="aws-setup-problem" class="bad"><Said :text="setupProblem" /></p>
      </div>
      <button v-if="checks.length && !ready" id="aws-check" type="button" title="After doing what is said: ask again" @click="refresh">Check again</button>

      <div v-if="costs" id="aws-costs" :data-hourly="costs.hourly.toFixed(2)">
        <h3>Running now</h3>
        <ul id="aws-running" class="plain">
          <li v-for="each in costs.running" :key="each.instance" :data-kind="each.kind" :data-id="each.id">
            <div class="row">
              <span>{{ each.kind === "build" ? "build" : "F2" }} {{ each.id }}</span>
              <span class="dim">{{ each.type }}</span>
              <span class="spacer" />
              <button v-if="each.kind === 'build'" type="button" class="aws-stop-build" title="End the build's machine now" @click="stopBuild(each.id)">Stop</button>
            </div>
            <div class="row dim">
              <span>{{ dollars(each.hourly) }} an hour</span>
              <span>{{ since(each.since) }}</span>
              <span>{{ dollars(each.so_far) }} so far</span>
            </div>
          </li>
          <li v-if="costs.running.length === 0" class="dim">nothing: nothing costs by the hour</li>
        </ul>
        <p id="aws-cost-total">{{ dollars(costs.hourly) }} an hour now, of a limit of {{ dollars(costs.limit) }}</p>
        <p class="dim">A build: {{ dollars(costs.prices.build) }} an hour ({{ costs.prices.build_type }}), an hour or two. An F2: {{ dollars(costs.prices.run) }} an hour ({{ costs.prices.run_type }}), until stopped or idle 30 minutes. Each ends itself; the bucket keeps a few MB a build.</p>
        <div class="row">
          <label class="field">Limit, $ an hour <input id="aws-limit" v-model="limitText" inputmode="decimal" /></label>
          <button id="aws-limit-set" type="button" @click="setLimit">Set</button>
        </div>
      </div>

      <div class="row">
        <h3>Builds</h3>
        <span class="spacer" />
        <button id="aws-new" type="button" :disabled="!answers" title="Build a design for an F2 FPGA" @click="newBuild">New build</button>
      </div>
      <ul id="aws-runs" class="list">
        <li v-for="each in runs" :key="each.id" :data-id="each.id" :class="{ on: pane.kind === 'run' && pane.id === each.id }" @click="showRun(each.id)">
          <div class="row">
            <span class="status" :data-status="each.image ?? each.build">{{ runState(each) }}</span>
            <strong>{{ each.top }}</strong>
            <span class="spacer" />
            <span class="dim">{{ each.id }}</span>
          </div>
        </li>
        <li v-if="answers && runs.length === 0" class="none">no builds</li>
      </ul>

      <h3>On F2s</h3>
      <ul id="aws-sessions" class="list">
        <li v-for="each in sessions" :key="each.id" :data-id="each.id" :class="{ on: pane.kind === 'session' && pane.id === each.id }" @click="showSession(each.id)">
          <div class="row">
            <span class="status" :data-status="each.status">{{ each.status }}</span>
            <span>run {{ each.run }}</span>
            <span class="spacer" />
            <button type="button" class="aws-stop" title="End the F2: it costs while it is up" @click.stop="stopSession(each.id)">Stop</button>
          </div>
          <div class="row dim">
            <span>{{ each.id }}</span>
            <span>{{ each.instance }}</span>
          </div>
        </li>
        <li v-if="answers && sessions.length === 0" class="none">none up</li>
      </ul>
    </aside>

    <section v-if="pane.kind === 'new'" id="aws-start" class="pane">
      <div class="row">
        <h2>New build</h2>
        <span class="spacer" />
        <button id="aws-start-cancel" type="button" @click="pane = { kind: 'none' }">Cancel</button>
      </div>
      <p class="dim">The design is put behind AXI4-Lite, built by Vivado on a machine of AWS's that ends itself when done (an hour or two), and made an AFI. Its clock runs at up to 15.6 MHz, stepped from here.</p>
      <div class="row">
        <label class="button">Add files… <input id="aws-add-files" type="file" multiple accept=".v,.sv,.vh,.svh" @change="addFiles" /></label>
        <button id="aws-from-project" type="button" title="The project's Verilog blocks" @click="withFiles(props.projectVerilog?.() ?? {})">From the project</button>
      </div>
      <ul id="aws-files">
        <li v-for="(text, name) in files" :key="name" :data-name="name">
          <strong>{{ name }}</strong>
          <span class="dim">{{ sizeOf(bytesOf(text)) }}</span>
          <span class="dim">{{ modulesIn(text).join(", ") }}</span>
          <span class="spacer" />
          <button type="button" class="link" title="Not sent" @click="dropFile(name as string)">remove</button>
        </li>
        <li v-if="Object.keys(files).length === 0" class="dim">none yet</li>
      </ul>
      <label class="field">Top module <input id="aws-top" v-model="top" list="aws-modules" spellcheck="false" /></label>
      <datalist id="aws-modules"><option v-for="name in modulesOffered" :key="name" :value="name" /></datalist>
      <div class="row">
        <button id="aws-send" type="button" :disabled="sending || Object.keys(files).length === 0 || !ready" :title="ready ? 'Start the build' : 'The agent is not ready: see what it says'" @click="send">{{ sending ? "Sending…" : "Build" }}</button>
      </div>
      <p v-if="sendProblem" id="aws-send-problem" class="bad"><Said :text="sendProblem" /></p>
    </section>

    <section v-else-if="pane.kind === 'run'" id="aws-run" class="pane" :data-id="pane.id" :data-build="run?.build" :data-image="run?.image ?? ''">
      <div class="row">
        <h2>Build {{ pane.id }}</h2>
        <strong>{{ run?.top }}</strong>
        <span class="spacer" />
        <button v-if="building" id="aws-run-stop" type="button" title="End the build's machine now" @click="stopBuild(pane.id)">Stop the build</button>
        <button id="aws-run-delete" type="button" :disabled="building || run?.id !== pane.id" :title="building ? 'Stop the build first' : 'Delete the build: its FPGA image and its files'" @click="deleteRun">Delete</button>
        <button id="aws-run-start" type="button" :disabled="run?.image !== 'available' || run?.id !== pane.id" :title="`Load its AFI on an F2 and drive the design there: ${dollars(costs?.prices.run)} an hour while it is up; it ends itself when idle`" @click="runOnF2">Run on an F2</button>
      </div>
      <p v-for="line in said" :key="line" class="dim">{{ line }}</p>
      <p v-if="run" id="aws-run-state">
        <span class="status" :data-status="run.image ?? run.build">{{ runState(run) }}</span>
        {{ run.detail }}
        <span v-if="run.agfi" class="dim">{{ run.afi }} {{ run.agfi }}</span>
      </p>
      <p v-if="runProblem" id="aws-run-problem" class="bad"><Said :text="runProblem" /></p>
      <p v-if="trouble" id="aws-trouble" class="bad" :data-key="trouble.key"><Said :text="trouble.text" /></p>
      <div v-if="reports.length" id="aws-reports" class="row">
        <span class="dim">Reports:</span>
        <button v-for="name in reports" :key="name" type="button" class="link" :class="{ on: name === reportName }" :data-name="name" @click="openReport(name)">{{ name.replace(/^cl_creda\.[^.]*\./, "") }}</button>
      </div>
      <pre v-if="reportName" id="aws-report" :data-name="reportName">{{ reportText }}</pre>
      <div id="aws-run-tabs" class="row">
        <button id="aws-run-tab-log" type="button" class="tab" :class="{ on: runTab === 'log' }" @click="runTab = 'log'">Log</button>
        <button id="aws-run-tab-layout" type="button" class="tab" :class="{ on: runTab === 'layout' }" :disabled="run?.build !== 'built'" title="Where the design is on the FPGA: its sites and routes, once built" @click="runTab = 'layout'">Layout</button>
      </div>
      <FpgaLayout v-if="runTab === 'layout'" :key="pane.id" :agent="agent" :run="pane.id" />
      <pre v-else id="aws-log">{{ log || "no log yet" }}</pre>
    </section>

    <section v-else-if="pane.kind === 'session'" id="aws-session" class="pane" :data-id="pane.id" :data-status="session?.status ?? ''">
      <div class="row">
        <h2>On an F2: {{ map?.top ?? `run ${session?.run ?? ""}` }}</h2>
        <span class="spacer" />
        <button id="aws-session-stop" type="button" @click="stopSession(pane.id)">Stop the F2</button>
      </div>
      <p v-if="session" class="row">
        <span class="status" :data-status="session.status">{{ session.status }}</span>
        {{ session.detail }}
      </p>
      <p v-if="sessionProblem" id="aws-session-problem" class="bad"><Said :text="sessionProblem" /></p>
      <div v-if="map" id="aws-drive">
        <table id="aws-inputs">
          <tr><th>Input</th><th>Bits</th><th>Value</th></tr>
          <tr v-for="port in map.inputs" :key="port.name" :data-name="port.name">
            <td>{{ port.name }}</td>
            <td class="dim">{{ port.width }}</td>
            <td><input v-model="values[port.name]" spellcheck="false" :title="'Decimal, or hex as 0x…'" @keydown.enter="drive(0)" /></td>
          </tr>
        </table>
        <div class="row">
          <button id="aws-apply" type="button" :disabled="driving" title="Set the inputs; read the outputs" @click="drive(0)">Set</button>
          <label>Cycles <input id="aws-step" v-model.number="step" type="number" min="1" /></label>
          <button id="aws-step-go" type="button" :disabled="driving || !(step > 0)" title="Set the inputs, step the design's clock, read the outputs" @click="drive(step)">Step</button>
          <span class="spacer" />
          <span id="aws-cycles" class="dim">{{ cycles === null ? "" : `${cycles} cycles` }}</span>
        </div>
        <table id="aws-outputs">
          <tr><th>Output</th><th>Bits</th><th>Value</th></tr>
          <tr v-for="port in map.outputs" :key="port.name" :data-name="port.name">
            <td>{{ port.name }}</td>
            <td class="dim">{{ port.width }}</td>
            <td class="value">{{ outputs[port.name] ?? "" }}</td>
          </tr>
        </table>
        <h3>Beside the simulation</h3>
        <p class="dim">A run of the design, replayed here cycle by cycle: its inputs given the F2 before each rise of the clock, the F2's outputs compared with the run's wherever the run knows a bit.</p>
        <div class="row">
          <button id="aws-replay-sim" type="button" :disabled="replaying !== ''" title="What the page's simulation has run so far: a testbench, or steps by hand" @click="replaySimulation">The simulation's run</button>
          <label class="button" title="A VCD of the design: a testbench's, creda play's, Icarus's">A VCD file… <input id="aws-replay-file" type="file" accept=".vcd" @change="replayFile" /></label>
          <label class="field">Where the design is <input id="aws-replay-scope" v-model="replayScope" spellcheck="false" :placeholder="`${map.top}; tb.dut for a testbench's`" /></label>
        </div>
        <p v-if="replaying" id="aws-replaying" class="dim">{{ replaying }}</p>
        <p v-if="replayProblem" id="aws-replay-problem" class="bad"><Said :text="replayProblem" /></p>
        <div v-if="compared" id="aws-compare" :data-same="compared.same" :data-cycles="compared.cycles">
          <p :class="compared.same ? 'ok' : 'bad'">
            {{ compared.from }}, {{ compared.cycles }} cycles of <code>{{ compared.scope }}</code>, {{ compared.bits }} bits the run knew:
            {{ compared.same ? "the F2 the same" : compared.differing === 1 ? "1 cycle differs" : `${compared.differing} cycles differ` }}
          </p>
          <ol v-if="!compared.same" id="aws-differences">
            <li v-for="each in compared.first" :key="`${each.cycle}:${each.output}`" :data-cycle="each.cycle" :data-output="each.output">
              cycle {{ each.cycle }} (time {{ each.time }}): <code>{{ each.output }}</code> is {{ each.simulation }} in the run, {{ each.fpga }} on the F2
            </li>
          </ol>
          <button id="aws-both" type="button" title="Both runs as one VCD: the run's inputs and outputs and the F2's outputs, cycle by cycle, for GTKWave or Surfer" @click="saveBoth">Save both runs</button>
        </div>
        <h3>What was done</h3>
        <ol id="aws-history">
          <li v-for="(line, at) in history" :key="history.length - at">{{ line }}</li>
        </ol>
      </div>
    </section>

    <section v-else class="pane dim" id="aws-none">
      <p v-for="line in deleted" :key="line" class="aws-deleted">{{ line }}</p>
      <p>Pick a build or an F2, or start a new build.</p>
    </section>
  </div>
</template>

<style scoped>
#aws {
  position: absolute;
  inset: 0;
  z-index: 5;
  display: flex;
  background: #0b0e11;
  font-size: 0.85rem;
}
.row {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  flex-wrap: wrap;
}
.spacer {
  flex: 1;
}
.dim {
  color: #8b949e;
}
.bad {
  color: #f85149;
}
.ok {
  color: #3fb950;
}
h2 {
  margin: 0;
  font-size: 1rem;
}
h3 {
  margin: 1rem 0 0.4rem;
  font-size: 0.9rem;
}
button.link {
  background: none;
  border: none;
  color: #58a6ff;
  padding: 0;
  cursor: pointer;
  font: inherit;
}
#aws-side {
  box-sizing: border-box;
  width: 22rem;
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
  padding: 0.6rem;
  border-right: 1px solid #30363d;
  overflow-y: auto;
}
#aws-light {
  color: #8b949e;
}
#aws-light.ok {
  color: #3fb950;
}
#aws-light.bad {
  color: #f85149;
}
.field {
  display: flex;
  gap: 0.4rem;
  align-items: center;
}
.field input {
  flex: 1;
  min-width: 0;
}
#aws-doctor .fix {
  margin: 0.2rem 0 0.4rem 1.2rem;
  color: #c9d1d9;
}
.fix-link {
  margin-left: 0.4rem;
  color: #58a6ff;
}
#aws-setup,
#aws-costs {
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
  padding: 0.4rem;
  border: 1px solid #30363d;
  border-radius: 4px;
}
ul.plain {
  list-style: none;
  margin: 0;
  padding: 0;
}
#aws-report {
  max-height: 20rem;
  overflow: auto;
  margin: 0;
  padding: 0.5rem;
  background: #010409;
  border: 1px solid #30363d;
  border-radius: 4px;
}
.tab {
  background: none;
  border: none;
  border-bottom: 2px solid transparent;
  color: #c9d1d9;
  padding: 0.2rem 0.4rem;
  cursor: pointer;
  font: inherit;
}
.tab.on {
  border-bottom-color: #58a6ff;
}
.tab:disabled {
  color: #484f58;
  cursor: default;
}
#aws-reports button.on {
  text-decoration: underline;
}
#aws-doctor {
  list-style: none;
  margin: 0;
  padding: 0.3rem 0.4rem;
  border: 1px solid #30363d;
  border-radius: 4px;
}
.list {
  list-style: none;
  margin: 0;
  padding: 0;
}
.list li {
  padding: 0.35rem 0.4rem;
  border-radius: 4px;
  cursor: pointer;
  border: 1px solid transparent;
}
.list li:hover {
  background: #161b22;
}
.list li.on {
  border-color: #58a6ff;
  background: #161b22;
}
.list li.none {
  cursor: default;
  color: #8b949e;
}
.status {
  font-size: 0.8rem;
  padding: 0 0.35rem;
  border-radius: 3px;
  background: #30363d;
}
.status[data-status="available"],
.status[data-status="ready"] {
  background: #1f6f3b;
}
.status[data-status="failed"] {
  background: #8e1519;
}
.pane {
  flex: 1;
  min-width: 0;
  box-sizing: border-box;
  padding: 0.6rem;
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
  overflow-y: auto;
}
label.button {
  display: inline-block;
  padding: 0.1rem 0.6rem;
  border: 1px solid #30363d;
  border-radius: 4px;
  cursor: pointer;
  background: #21262d;
}
label.button input {
  display: none;
}
#aws-files {
  list-style: none;
  margin: 0;
  padding: 0;
}
#aws-files li {
  display: flex;
  gap: 0.6rem;
}
#aws-log {
  flex: 1;
  margin: 0;
  padding: 0.5rem;
  background: #010409;
  border: 1px solid #30363d;
  border-radius: 4px;
  overflow: auto;
  white-space: pre-wrap;
  min-height: 10rem;
}
table {
  border-collapse: collapse;
}
th,
td {
  text-align: left;
  padding: 0.15rem 0.6rem 0.15rem 0;
}
td.value {
  font-family: monospace;
}
#aws-step {
  width: 5rem;
}
#aws-history {
  font-family: monospace;
  margin: 0;
  padding-left: 1.5rem;
}
.transform-what {
  margin: 2px 0 8px;
  color: #8b949e;
  font-size: 0.85rem;
}
</style>
