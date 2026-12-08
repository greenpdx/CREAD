<script setup lang="ts">
// The Flow view: the LibreLane server's runs, one picked, and what it
// made: its summary and reports, its log by steps, its file index with
// any file opened, and files picked from it downloaded as a zip. A new
// run started from here, its log followed as it comes.
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { flow_slow, flow_verdict, zip_files } from "../pkg/creda_web.js";
import { DEFAULT_SERVER, FlowServer, type Job, type Outputs, RUN_FILES, type RunFile, type RunStatus, finished, jobOf, jobProblems, levelOf, modulesIn, parseLenient, sizeOf, stepOf, topOf, treeRows, changesOf, unknownSettings, type Variable } from "./flow";
import Layout from "./Layout.vue";
import { download } from "./storage";

const props = defineProps<{
  server?: string;
  projectVerilog?: () => Record<string, string>;
  /// The whole design as Verilog, its top, and its clocks.
  projectDesign?: () => { top: string; verilog: string; clocks: string[] } | { error: string } | null;
}>();
defineEmits<{ close: []; aws: [] }>();

const SERVER_KEY = "creda.flow.server";
const TOKEN_KEY = "creda.flow.token";
const CONFIG_KEY = "creda.flow.config";
/// The run last picked, picked again when the panel is opened again.
const PICKED_KEY = "creda.flow.picked";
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

const serverUrl = ref(props.server || kept(SERVER_KEY) || DEFAULT_SERVER);
const token = ref(kept(TOKEN_KEY));
const server = computed(() => new FlowServer(serverUrl.value.trim(), token.value.trim()));
const answers = ref<boolean | null>(null);
const problem = ref("");

const runs = ref<RunStatus[]>([]);
const filter = ref({ design: "", status: "", name: "" });
const picked = ref<RunStatus | null>(null);
const tab = ref<"summary" | "log" | "files" | "layout">("summary");

// ---- the summary's files, a tab each ----

/// The reports a run sums itself up in, as the server gathers them: each
/// a tab of the summary, shown where the run has it.
const SUMMARIES = [
  { key: "synthesis", label: "Synthesis", path: "reports/synthesis/stat.rpt", title: "Cells and area after synthesis" },
  { key: "power", label: "Power", path: "reports/synthesis/power.rpt", title: "Power of the synthesized netlist, nominal corner" },
  { key: "area", label: "Area", path: "reports/floorplan/core_area.rpt", title: "Die and core, their areas and utilization" },
  { key: "timing", label: "Timing", path: "reports/signoff/multi_corner_sta.summary.rpt", title: "Timing after routing, every corner" },
  { key: "paths", label: "Paths", path: "", title: "The worst setup and hold paths of a corner, cell by cell" },
  { key: "runtime", label: "Run time", path: "reports/runtime.txt", title: "Seconds each step took" },
] as const;
type SummaryKey = "overview" | (typeof SUMMARIES)[number]["key"];
const summaryTab = ref<SummaryKey>("overview");
/// What has been read of the summary's files, by path.
const summaryTexts = ref<Record<string, string>>({});
const pathCorner = ref("");
/// The corners the run has worst paths for, the nominal typical first.
const pathCorners = computed(() => {
  const found = new Set<string>();
  for (const file of files.value) {
    const parts = /^reports\/timing\/([^/]+)\/(max|min)\.rpt$/.exec(file.path);
    if (parts) found.add(parts[1]);
  }
  return [...found].sort((a, b) => Number(b.startsWith("nom_tt")) - Number(a.startsWith("nom_tt")) || a.localeCompare(b));
});
const summaryTabs = computed(() =>
  SUMMARIES.filter((each) => (each.key === "paths" ? pathCorners.value.length > 0 : files.value.some((file) => file.path === each.path))),
);
const pathFiles = computed(() => (pathCorner.value ? [`reports/timing/${pathCorner.value}/max.rpt`, `reports/timing/${pathCorner.value}/min.rpt`] : []));
/// The failing endpoints of the corner, read with its paths for what is slow.
const violatorFile = computed(() => (pathCorner.value ? `reports/timing/${pathCorner.value}/violator_list.rpt` : ""));

// ---- why it is slow: the setup report taken apart, in Rust ----

interface SlowPart {
  0: string;
  1: number;
  2: number;
}
interface SlowAnalysis {
  met: boolean;
  failing: number;
  total: number;
  worst: number | null;
  allowed: number | null;
  groups: { check: string; start: string; end: string; count: number; worst: number }[];
  starts: { start: string; count: number; worst: number }[];
  slowest: {
    start: string;
    end: string;
    slack: number;
    allowed: number;
    arrival: number;
    required: number;
    parts: SlowPart[];
    stages: { pin: string; cell: string; net: string; fanout: number | null; delay: number; wire: number; kind: string }[];
  }[];
  suggestions: { title: string; why: string; fix: string; setting: { key: string; value: unknown } | null; gain: number | null }[];
}
const slow = computed((): SlowAnalysis | null => {
  const corner = pathCorner.value;
  if (!corner) return null;
  const report = summaryTexts.value[`reports/timing/${corner}/max.rpt`];
  if (report === undefined) return null;
  const netlist = outputs.value.netlist ? summaryTexts.value[outputs.value.netlist] : undefined;
  const said = JSON.parse(flow_slow(report, summaryTexts.value[violatorFile.value], netlist)) as SlowAnalysis;
  return said.worst === null ? null : said;
});
const ns = (value: number) => value.toFixed(2);
const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;
/// How the time of a path is spent, each part as a share of when it arrives.
const partShare = (part: SlowPart, arrival: number) => `${Math.max(0, Math.min(100, (part[2] / Math.max(arrival, 1e-9)) * 100)).toFixed(1)}%`;

/// Reads the summary's files not read yet, many to a request.
async function readSummaries(id: string, paths: string[]) {
  const wanted = paths.filter((path) => !(path in summaryTexts.value) && files.value.some((file) => file.path === path));
  if (wanted.length === 0) return;
  const read = await server.value.readMany(id, wanted);
  const texts = { ...summaryTexts.value };
  for (const [at, path] of wanted.entries()) {
    const bytes = read[at] ?? (await server.value.file(id, path));
    texts[path] = new TextDecoder().decode(bytes);
  }
  if (picked.value?.id === id) summaryTexts.value = texts;
}

watch(pathCorner, (corner) => {
  if (corner && picked.value) void attempt(() => readSummaries(picked.value!.id, [...pathFiles.value, violatorFile.value]));
});


const attempt = async (what: () => Promise<void>) => {
  try {
    problem.value = "";
    await what();
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
};

async function refresh() {
  keep(SERVER_KEY, serverUrl.value.trim());
  keep(TOKEN_KEY, token.value.trim());
  try {
    runs.value = await server.value.runs({ ...filter.value, limit: 200 });
    answers.value = true;
    problem.value = "";
  } catch (error) {
    answers.value = false;
    runs.value = [];
    problem.value = error instanceof Error ? error.message : String(error);
  }
  if (picked.value) {
    const again = runs.value.find((run) => run.id === picked.value!.id);
    if (again) picked.value = again;
  }
}

// ---- a run picked ----

const outputs = ref<Outputs>({});
const files = shallowRef<RunFile[]>([]);
const metrics = ref<Record<string, unknown>>({});
const metricFilter = ref("");
const picture = ref("");
const forgetPicture = () => {
  if (picture.value) URL.revokeObjectURL(picture.value);
  picture.value = "";
};

async function pick(run: RunStatus) {
  stopLog();
  starting.value = false;
  picked.value = run;
  outputs.value = {};
  files.value = [];
  metrics.value = {};
  forgetPicture();
  summaryTab.value = "overview";
  summaryTexts.value = {};
  pathCorner.value = "";
  viewing.value = null;
  chosen.value = new Set();
  open.value = new Set();
  log.value = [];
  logState.value = "idle";
  await attempt(async () => {
    picked.value = await server.value.status(run.id);
    await results(run.id);
  });
  if (tab.value === "log") followLog();
}

// What a run made, as far as it has: its files, and once it has
// succeeded, where its results are, its metrics and its picture.
async function results(id: string) {
  const listed = await server.value.files(id);
  if (picked.value?.id !== id) return;
  files.value = listed;
  pathCorner.value = pathCorners.value[0] ?? "";
  // The summary's files, all in one request.
  await readSummaries(id, [...SUMMARIES.map((each) => each.path).filter(Boolean), ...pathFiles.value, violatorFile.value]);
  if (picked.value.status !== "succeeded") return;
  const where = await server.value.outputs(id);
  if (picked.value?.id !== id) return;
  outputs.value = where;
  if (where.render) {
    const bytes = await server.value.file(id, where.render);
    if (picked.value?.id === id) {
      forgetPicture();
      picture.value = URL.createObjectURL(new Blob([bytes as BlobPart], { type: "image/png" }));
    }
  }
  if (where.metrics) {
    const read = parseLenient(new TextDecoder().decode(await server.value.file(id, where.metrics))) as Record<string, unknown>;
    if (picked.value?.id === id) metrics.value = read;
  }
}

// A run asked after again: its status, in the list too, and what it made
// once it has finished.
async function settle(id: string) {
  const status = await server.value.status(id);
  runs.value = runs.value.map((run) => (run.id === id ? status : run));
  if (picked.value?.id !== id) return;
  const was = picked.value.status;
  picked.value = status;
  if (finished(status.status) && !finished(was)) await attempt(() => results(id));
}

// The netlist, for the registers' own names, once the paths are looked at.
watch([summaryTab, () => outputs.value.netlist], ([tab, netlist]) => {
  if (tab === "paths" && netlist && picked.value) void attempt(() => readSummaries(picked.value!.id, [netlist]));
});

const verdict = computed(() => {
  if (!picked.value) return null;
  const said = JSON.parse(flow_verdict(JSON.stringify(picked.value.metrics ?? {}))) as { rows: [string, string][]; wrong: string[] };
  return said;
});
const corners = computed(() => Object.entries(picked.value?.timing?.corners ?? {}));
const reports = computed(() => files.value.filter((file) => file.path.startsWith("reports/")));
const metricRows = computed(() => {
  const wanted = metricFilter.value.trim().toLowerCase();
  return Object.entries(metrics.value).filter(([key]) => !wanted || key.toLowerCase().includes(wanted));
});
const number = (value: unknown): string => {
  if (typeof value === "string") return value;
  if (typeof value !== "number") return JSON.stringify(value);
  if (value !== 0 && Math.abs(value) < 0.01) return value.toExponential(3);
  return Number.isInteger(value) ? String(value) : value.toFixed(4);
};
const when = (seconds?: number): string => (seconds ? new Date(seconds * 1000).toLocaleString() : "");

async function removeRun() {
  const run = picked.value;
  if (!run || !confirm(`Delete run ${run.id}${run.name ? ` (${run.name})` : ""} from the server? This cannot be undone.`)) return;
  await attempt(async () => {
    await server.value.remove(run.id);
    stopLog();
    picked.value = null;
    await refresh();
  });
}

// A run not finished is asked after until it is.
let polling = 0;
watch(
  () => picked.value && !finished(picked.value.status) && picked.value.id,
  (id) => {
    window.clearInterval(polling);
    if (id) {
      polling = window.setInterval(() => void settle(id).catch(() => {}), 3000);
    }
  },
);

// ---- the log, by steps ----

interface Section {
  step: string;
  lines: string[];
  errors: number;
  warnings: number;
}
const log = shallowRef<Section[]>([]);
const logState = ref<"idle" | "following" | "ended" | "broken">("idle");
const logLines = ref(0);
const logBox = ref<HTMLElement | null>(null);
const stickToEnd = ref(true);
let stop: (() => void) | null = null;
let pending: string[] = [];
let flushing = 0;

function stopLog() {
  stop?.();
  stop = null;
  pending = [];
  cancelAnimationFrame(flushing);
  flushing = 0;
}

function flush() {
  flushing = 0;
  const sections = log.value.length ? [...log.value] : [{ step: "(before the first step)", lines: [], errors: 0, warnings: 0 }];
  for (const line of pending) {
    const step = stepOf(line);
    if (step) sections.push({ step, lines: [], errors: 0, warnings: 0 });
    const last = sections[sections.length - 1];
    last.lines.push(line);
    const level = levelOf(line);
    if (level === "error") last.errors += 1;
    if (level === "warning") last.warnings += 1;
  }
  logLines.value += pending.length;
  pending = [];
  log.value = sections;
  if (stickToEnd.value) {
    requestAnimationFrame(() => {
      if (logBox.value) logBox.value.scrollTop = logBox.value.scrollHeight;
    });
  }
}

function followLog() {
  const run = picked.value;
  if (!run || stop) return;
  log.value = [];
  logLines.value = 0;
  opened.value = new Map();
  logState.value = "following";
  stop = server.value.follow(
    run.id,
    (line) => {
      pending.push(line);
      if (!flushing) flushing = requestAnimationFrame(flush);
    },
    (whole) => {
      flush();
      stop = null;
      logState.value = whole ? "ended" : "broken";
      // The log ends as the run does: asked after now, not at the next poll.
      if (whole && !finished(run.status)) void settle(run.id).catch(() => {});
    },
  );
}

const lastSection = computed(() => log.value.length - 1);
// A step is open if it is the last or has errors, unless opened or closed
// by hand; a closed step's lines are not drawn, so a long log stays quick.
const opened = ref(new Map<number, boolean>());
const isOpen = (at: number) => opened.value.get(at) ?? (at === lastSection.value || log.value[at].errors > 0);
const toggled = (at: number, event: Event) => {
  const now = (event.target as HTMLDetailsElement).open;
  if (now !== isOpen(at)) opened.value = new Map(opened.value).set(at, now);
};
const errorsInLog = computed(() => log.value.reduce((sum, section) => sum + section.errors, 0));
const warningsInLog = computed(() => log.value.reduce((sum, section) => sum + section.warnings, 0));
const scrolled = () => {
  const box = logBox.value;
  if (box) stickToEnd.value = box.scrollHeight - box.scrollTop - box.clientHeight < 40;
};

watch(tab, (now) => {
  if (now === "log" && logState.value === "idle") followLog();
});

// ---- the file index ----

const open = ref(new Set<string>());
const chosen = ref(new Set<string>());
const rows = computed(() => treeRows(files.value, open.value));
const toggle = (path: string) => {
  const next = new Set(open.value);
  if (next.has(path)) next.delete(path);
  else next.add(path);
  open.value = next;
};
const under = (path: string) => (path.endsWith("/") ? files.value.filter((file) => file.path.startsWith(path)) : files.value.filter((file) => file.path === path));
const isChosen = (path: string) => {
  const these = under(path);
  return these.length > 0 && these.every((file) => chosen.value.has(file.path));
};
const choose = (path: string, on: boolean) => {
  const next = new Set(chosen.value);
  for (const file of under(path)) {
    if (on) next.add(file.path);
    else next.delete(file.path);
  }
  chosen.value = next;
};
const chosenSize = computed(() => files.value.filter((file) => chosen.value.has(file.path)).reduce((sum, file) => sum + file.size, 0));

interface Viewing {
  path: string;
  size: number;
  kind: "text" | "image" | "binary" | "large";
  text?: string;
  url?: string;
}
const viewing = ref<Viewing | null>(null);
const SHOWN_AT_MOST = 8 * 1024 * 1024;
const IMAGES: Record<string, string> = { png: "image/png", svg: "image/svg+xml", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif" };

async function view(path: string, anyway = false) {
  const run = picked.value;
  if (!run) return;
  if (viewing.value?.url) URL.revokeObjectURL(viewing.value.url);
  const size = files.value.find((file) => file.path === path)?.size ?? 0;
  if (size > SHOWN_AT_MOST && !anyway) {
    viewing.value = { path, size, kind: "large" };
    return;
  }
  tab.value = "files";
  await attempt(async () => {
    const bytes = await server.value.file(run.id, path);
    const type = IMAGES[path.split(".").pop()?.toLowerCase() ?? ""];
    if (type) {
      viewing.value = { path, size: bytes.length, kind: "image", url: URL.createObjectURL(new Blob([bytes as BlobPart], { type })) };
      return;
    }
    try {
      viewing.value = { path, size: bytes.length, kind: "text", text: new TextDecoder("utf-8", { fatal: true }).decode(bytes) };
    } catch {
      viewing.value = { path, size: bytes.length, kind: "binary" };
    }
  });
}

// The folders on the way to a file opened, so it is seen in the tree.
function reveal(path: string) {
  const next = new Set(open.value);
  const parts = path.split("/");
  for (let at = 1; at < parts.length; at += 1) next.add(`${parts.slice(0, at).join("/")}/`);
  open.value = next;
  void view(path);
}

async function save(path: string) {
  const run = picked.value;
  if (!run) return;
  await attempt(async () => download(path.split("/").pop() ?? path, await server.value.file(run.id, path), "application/octet-stream"));
}

const fetching = ref<{ done: number; of: number } | null>(null);
async function downloadChosen() {
  const run = picked.value;
  if (!run) return;
  const paths = files.value.map((file) => file.path).filter((path) => chosen.value.has(path));
  if (paths.length === 0) return;
  await attempt(async () => {
    fetching.value = { done: 0, of: paths.length };
    try {
      const parts: Uint8Array[] = [];
      // Many to a request, as many as the server takes (200, and well under
      // its 50 MB); one it cannot send so, or too large for it, on its own.
      const sizes = new Map(files.value.map((file) => [file.path, file.size]));
      const most = 200;
      const bytes = 40 * 1024 * 1024;
      let taken = 0;
      while (taken < paths.length) {
        const batch: number[] = [];
        let size = 0;
        while (taken < paths.length && batch.length < most) {
          const each = sizes.get(paths[taken]) ?? 0;
          if (batch.length > 0 && size + each > bytes) break;
          batch.push(taken);
          size += each;
          taken += 1;
        }
        const read = await server.value.readMany(run.id, batch.map((index) => paths[index]));
        for (const [place, index] of batch.entries()) {
          parts[index] = read[place] ?? (await server.value.file(run.id, paths[index]));
        }
        fetching.value = { done: taken, of: paths.length };
      }
      const whole = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
      let at = 0;
      for (const part of parts) {
        whole.set(part, at);
        at += part.length;
      }
      const zipped = zip_files(
        paths.map((path) => `${run.id}/${path}`),
        Uint32Array.from(parts.map((part) => part.length)),
        whole,
      );
      download(`${run.name ? `${run.name.replace(/[^\w.-]+/g, "_")}-` : ""}${run.id}.zip`, zipped);
    } finally {
      fetching.value = null;
    }
  });
}

const statusOptions = ["", "queued", "running", "succeeded", "failed"];

// ---- a new run ----

const starting = ref(false);
const kind = ref<"librelane" | "fpga">("librelane");
const jobFiles = ref<Record<string, string>>({});
const top = ref("");
const topByHand = ref(false);
const runName = ref("");
const pdk = ref("sky130A");
const configText = ref(kept(CONFIG_KEY) || '{\n  "CLOCK_PERIOD": 10\n}');
const rejected = ref<string[]>([]);
const fromTheProject = ref<Record<string, string>>({});
const fromTheDesign = ref<{ top: string; verilog: string; clocks: string[] } | { error: string } | null>(null);
const sending = ref(false);
const sendProblem = ref("");
/// How long the run may take, in hours; empty for the server's limit.
const hours = ref("");
/// The run this one is made again of, and its job as it was: sent as
/// changes to it, while its files and top are as they were.
const againOf = ref<{ id: string; job: Job } | null>(null);

function newRun() {
  stopLog();
  picked.value = null;
  starting.value = true;
  againOf.value = null;
  sendProblem.value = "";
  fromTheProject.value = props.projectVerilog?.() ?? {};
  fromTheDesign.value = props.projectDesign?.() ?? null;
  void readVariables();
  void readPdks();
}

/// The run form filled with a run's job, to change and send again.
async function runAgain() {
  const run = picked.value;
  if (!run) return;
  await attempt(async () => {
    const was = jobOf(new TextDecoder().decode(await server.value.file(run.id, "job.json")));
    newRun();
    againOf.value = { id: run.id, job: was };
    jobFiles.value = was.files;
    top.value = was.design_name;
    topByHand.value = true;
    runName.value = was.name ?? "";
    pdk.value = was.pdk ?? "sky130A";
    configText.value = JSON.stringify(was.config, null, 2);
    hours.value = was.timeout_s ? String(+(was.timeout_s / 3600).toFixed(2)) : "";
    rejected.value = [];
  });
}

/// The run form filled with the run picked, and one setting changed: a
/// suggestion of why it is slow, to try.
async function runAgainWith(key: string, value: unknown) {
  await runAgain();
  const settings = config.value.value;
  if (settings) configText.value = JSON.stringify({ ...settings, [key]: value }, null, 2);
}

/// Stops the run picked, once asked if it should.
async function stopRun() {
  const run = picked.value;
  if (!run || finished(run.status)) return;
  if (!confirm(`Stop run ${run.id}${run.name ? ` (${run.name})` : ""}? What it has done so far is kept.`)) return;
  await attempt(async () => {
    const said = await server.value.stop(run.id);
    picked.value = { ...run, ...said };
    await settle(run.id);
  });
}

// ---- LibreLane's settings, to look one up and add it ----

const variables = shallowRef<Variable[]>([]);
const settingName = ref("");
const setting = computed(() => variables.value.find((variable) => variable.name === settingName.value.trim()) ?? null);
async function readVariables() {
  if (variables.value.length > 0) return;
  try {
    variables.value = await server.value.variables();
  } catch {
    // A server that does not list them: no help, nothing checked.
  }
}
/// The setting looked up, added to the config with its default.
function addSetting() {
  const found = setting.value;
  const settings = config.value.value;
  if (!found || !settings) return;
  configText.value = JSON.stringify({ ...settings, [found.name]: settings[found.name] ?? found.default ?? "" }, null, 2);
  settingName.value = "";
}
const unknown = computed(() => unknownSettings(config.value.value ?? {}, variables.value));

// ---- the processes a run may ask for, offered in the PDK field ----

const pdks = shallowRef<string[]>([]);
async function readPdks() {
  if (pdks.value.length > 0) return;
  try {
    const listed = await server.value.pdks();
    if (!listed) return;
    pdks.value = listed.pdks;
    // A new run starts on the server's own default.
    if (!againOf.value && pdk.value === "sky130A") pdk.value = listed.default;
  } catch {
    // A server that does not list them: the field takes any name.
  }
}

/// The design on the sheet, all of it as Verilog: its top the top, and
/// its clock the flow's clock if the config has none.
function withDesign() {
  const design = fromTheDesign.value;
  if (!design) return;
  if ("error" in design) {
    sendProblem.value = `the design is not written as Verilog: ${design.error}`;
    return;
  }
  sendProblem.value = "";
  withFiles({ [`${design.top}.v`]: design.verilog });
  top.value = design.top;
  const settings = config.value.value;
  if (settings && design.clocks.length > 0 && !("CLOCK_PORT" in settings)) {
    configText.value = JSON.stringify({ CLOCK_PORT: design.clocks[0], CLOCK_PERIOD: 10, ...settings }, null, 2);
  }
}

const config = computed((): { value?: Record<string, unknown>; error?: string } => {
  try {
    const value = JSON.parse(configText.value.trim() || "{}") as unknown;
    if (typeof value !== "object" || value === null || Array.isArray(value)) return { error: "the config is a JSON object: { \"KEY\": value, ... }" };
    return { value: value as Record<string, unknown> };
  } catch (error) {
    return { error: `the config is not JSON: ${error instanceof Error ? error.message : String(error)}` };
  }
});
const job = computed((): Job => ({
  design_name: top.value.trim(),
  name: runName.value.trim() || undefined,
  files: jobFiles.value,
  config: config.value.value ?? {},
  pdk: pdk.value.trim() || undefined,
  timeout_s: limit.value ?? undefined,
}));
/// The time limit in seconds, if one is given; how it is wrong if it is.
const limit = computed((): number | null => {
  const text = hours.value.trim();
  if (!text) return null;
  const value = Number(text);
  return Number.isFinite(value) && value > 0 ? Math.round(value * 3600) : NaN;
});
const sendProblems = computed(() => [
  ...(config.value.error ? [config.value.error] : []),
  ...(Number.isNaN(limit.value) ? ["the time limit is a number of hours, more than 0"] : []),
  ...jobProblems(job.value),
]);
const bytesOf = (text: string) => new TextEncoder().encode(text).length;
const modulesOffered = computed(() => Object.values(jobFiles.value).flatMap(modulesIn));

function withFiles(more: Record<string, string>) {
  jobFiles.value = { ...jobFiles.value, ...more };
  if (!topByHand.value) top.value = topOf(jobFiles.value) || top.value;
}
async function addFiles(event: Event) {
  const input = event.target as HTMLInputElement;
  const more: Record<string, string> = {};
  const refused: string[] = [];
  for (const file of Array.from(input.files ?? [])) {
    if (RUN_FILES.test(file.name)) more[file.name] = await file.text();
    else refused.push(file.name);
  }
  input.value = "";
  rejected.value = refused;
  withFiles(more);
}
function dropFile(name: string) {
  const rest = { ...jobFiles.value };
  delete rest[name];
  jobFiles.value = rest;
}
async function loadJob(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) return;
  try {
    const loaded = jobOf(await file.text());
    jobFiles.value = loaded.files;
    top.value = loaded.design_name || topOf(loaded.files);
    topByHand.value = loaded.design_name !== "";
    runName.value = loaded.name ?? "";
    pdk.value = loaded.pdk ?? "sky130A";
    configText.value = JSON.stringify(loaded.config, null, 2);
    hours.value = loaded.timeout_s ? String(+(loaded.timeout_s / 3600).toFixed(2)) : "";
    rejected.value = [];
    sendProblem.value = "";
  } catch (error) {
    sendProblem.value = `${file.name}: ${error instanceof Error ? error.message : String(error)}`;
  }
}

// Sent; then the run in the list, picked, its log followed as it comes.
async function startRun() {
  if (sendProblems.value.length || sending.value) return;
  sending.value = true;
  sendProblem.value = "";
  try {
    // Made again of a run whose files and top are as they were: sent as
    // the changes to its job, the server keeping what it was made of.
    const was = againOf.value;
    const same = was && was.job.design_name === job.value.design_name && JSON.stringify(was.job.files) === JSON.stringify(job.value.files);
    const id = same
      ? await server.value.again(was.id, {
          config: changesOf(was.job.config, job.value.config),
          name: job.value.name ?? null,
          pdk: job.value.pdk ?? null,
          timeout_s: job.value.timeout_s ?? null,
        })
      : await server.value.submit(job.value);
    keep(CONFIG_KEY, configText.value);
    await refresh();
    const run = runs.value.find((each) => each.id === id) ?? (await server.value.status(id));
    tab.value = "log";
    await pick(run);
  } catch (error) {
    sendProblem.value = error instanceof Error ? error.message : String(error);
  } finally {
    sending.value = false;
  }
}

onMounted(async () => {
  await refresh();
  const last = kept(PICKED_KEY);
  const run = last ? runs.value.find((each) => each.id === last) : undefined;
  if (run && !picked.value && !starting.value) await pick(run);
});
watch(picked, (run) => keep(PICKED_KEY, run?.id ?? ""));
onBeforeUnmount(() => {
  stopLog();
  window.clearInterval(polling);
  if (viewing.value?.url) URL.revokeObjectURL(viewing.value.url);
  forgetPicture();
});
</script>

<template>
  <div id="flow" :data-runs="runs.length" :data-answers="answers" :data-picked="picked?.id ?? ''" :data-tab="tab">
    <aside id="flow-runs">
      <div class="row">
        <h2>Runs</h2>
        <span id="flow-light" :class="{ ok: answers === true, bad: answers === false }" :title="answers ? 'The server answers' : answers === false ? 'The server does not answer' : ''">●</span>
        <span class="spacer" />
        <button id="flow-new" type="button" title="Send Verilog to the server to be hardened" @click="newRun">New run</button>
        <button id="flow-refresh" type="button" title="Ask the server again" @click="refresh">Refresh</button>
        <button id="flow-aws" type="button" title="The design on an FPGA: built, and driven there" @click="$emit('aws')">FPGA</button>
        <button id="flow-close" type="button" title="Back to the sheet" @click="$emit('close')">Close</button>
      </div>
      <p class="transform-what">Transform the design: into a chip using LibreLane or FPGA development</p>
      <label class="field">Server <input id="flow-server" v-model="serverUrl" spellcheck="false" @change="refresh" /></label>
      <label class="field">Token <input id="flow-token" v-model="token" type="password" placeholder="none" @change="refresh" /></label>
      <div class="filters">
        <input id="flow-filter-name" v-model="filter.name" placeholder="name" @change="refresh" />
        <input id="flow-filter-design" v-model="filter.design" placeholder="design" @change="refresh" />
        <select id="flow-filter-status" v-model="filter.status" @change="refresh">
          <option v-for="option in statusOptions" :key="option" :value="option">{{ option || "any status" }}</option>
        </select>
      </div>
      <p v-if="problem" id="flow-problem" class="bad">{{ problem }}</p>
      <ul id="flow-list">
        <li v-for="run in runs" :key="run.id" :data-id="run.id" :class="{ on: picked?.id === run.id }" @click="pick(run)">
          <div class="row">
            <span class="status" :data-status="run.status">{{ run.status }}</span>
            <strong>{{ run.name || run.design_name }}</strong>
            <span class="spacer" />
            <span class="dim">{{ run.runtime_s ? `${Math.round(run.runtime_s)} s` : "" }}</span>
          </div>
          <div class="row dim">
            <span>{{ run.id }}</span>
            <span>{{ run.design_name }}</span>
            <span>{{ run.pdk }}</span>
            <span class="spacer" />
            <span>{{ run.metrics?.design__instance__count__stdcell !== undefined ? `${run.metrics.design__instance__count__stdcell} cells` : "" }}</span>
          </div>
        </li>
        <li v-if="answers && runs.length === 0" class="none">no runs</li>
      </ul>
    </aside>

    <section v-if="starting" id="flow-start" class="pane">
      <div class="row">
        <h2>{{ againOf ? `Run ${againOf.id} again` : "New run" }}</h2>
        <span class="spacer" />
        <button id="flow-start-cancel" type="button" @click="starting = false">Cancel</button>
      </div>
      <fieldset id="flow-kind">
        <legend>Flow</legend>
        <label><input v-model="kind" type="radio" value="librelane" /> LibreLane: a chip, on the server's PDK</label>
        <label class="dim" title="An FPGA build is the FPGA view's: the button at the top"><input v-model="kind" type="radio" value="fpga" disabled /> FPGA: in the FPGA view</label>
      </fieldset>
      <h3>Files</h3>
      <div class="row">
        <label class="button">Add files… <input id="flow-add-files" type="file" multiple accept=".v,.sv,.vh,.svh,.sdc,.cfg" @change="addFiles" /></label>
        <button id="flow-from-design" type="button" :disabled="!fromTheDesign" title="The design on the sheet, all of it as Verilog: its blocks and modules, and the top" @click="withDesign">The design</button>
        <button id="flow-from-project" type="button" :disabled="Object.keys(fromTheProject).length === 0" title="The project's Verilog blocks" @click="withFiles(fromTheProject)">From the project ({{ Object.keys(fromTheProject).length }})</button>
        <label class="button" title="A job file, as creda flow run takes it: design_name, name, files, config, pdk">Load a job file… <input id="flow-load-job" type="file" accept=".json,application/json" @change="loadJob" /></label>
      </div>
      <p v-if="rejected.length" id="flow-rejected" class="bad">Not taken, the server takes only .v .sv .vh .svh .sdc .cfg: {{ rejected.join(", ") }}</p>
      <ul id="flow-job-files">
        <li v-for="(text, name) in jobFiles" :key="name" :data-name="name">
          <strong>{{ name }}</strong>
          <span class="dim">{{ sizeOf(bytesOf(text)) }}</span>
          <span class="dim">{{ modulesIn(text).join(", ") }}</span>
          <span class="spacer" />
          <button type="button" class="link" title="Not sent" @click="dropFile(name as string)">remove</button>
        </li>
        <li v-if="Object.keys(jobFiles).length === 0" class="dim">none yet</li>
      </ul>
      <div class="form">
        <label>Top module <input id="flow-top" v-model="top" list="flow-modules" spellcheck="false" @input="topByHand = true" /></label>
        <datalist id="flow-modules"><option v-for="name in modulesOffered" :key="name" :value="name" /></datalist>
        <label>Name <input id="flow-name" v-model="runName" maxlength="100" placeholder="to find the run by, if wanted" /></label>
        <label>PDK <input id="flow-pdk" v-model="pdk" list="flow-pdks" spellcheck="false" :placeholder="pdks.length ? pdks.join(', ') : ''" /></label>
        <datalist id="flow-pdks"><option v-for="name in pdks" :key="name" :value="name" /></datalist>
        <label title="How long it may take before the server stops it; empty for the server's own limit">Time limit <input id="flow-timeout" v-model="hours" inputmode="decimal" placeholder="the server's" /> hours</label>
      </div>
      <h3>Config</h3>
      <p class="dim">LibreLane's settings as JSON: <code>CLOCK_PORT</code> (left out, for a design with no clock), <code>CLOCK_PERIOD</code> in ns, <code>FP_SIZING</code> and <code>DIE_AREA</code> in µm, and the rest. The server sets <code>DESIGN_NAME</code> and <code>VERILOG_FILES</code>.</p>
      <textarea id="flow-config" v-model="configText" rows="8" spellcheck="false" />
      <div v-if="variables.length" id="flow-settings" class="row">
        <label>Setting <input id="flow-setting" v-model="settingName" list="flow-variables" spellcheck="false" :placeholder="`one of LibreLane's ${variables.length}`" @keydown.enter.prevent="addSetting" /></label>
        <datalist id="flow-variables"><option v-for="variable in variables" :key="variable.name" :value="variable.name" /></datalist>
        <button id="flow-setting-add" type="button" :disabled="!setting || !config.value" title="Add it to the config, with its default" @click="addSetting">Add</button>
      </div>
      <p v-if="setting" id="flow-setting-about" class="dim">
        <code>{{ setting.name }}</code> · {{ setting.type }}<template v-if="setting.units"> · {{ setting.units }}</template><template v-if="setting.default !== null"> · default {{ JSON.stringify(setting.default) }}</template><template v-if="setting.pdk"> · given by the PDK</template>: {{ setting.description }}
      </p>
      <p v-if="unknown.length" id="flow-unknown" class="bad">Not one of LibreLane's settings: {{ unknown.join(", ") }}</p>
      <ul v-if="sendProblems.length" id="flow-job-problems" class="bad">
        <li v-for="said in sendProblems" :key="said">{{ said }}</li>
      </ul>
      <p v-if="sendProblem" id="flow-send-problem" class="bad">{{ sendProblem }}</p>
      <div class="row">
        <button id="flow-send" type="button" :disabled="sendProblems.length > 0 || sending" @click="startRun">{{ sending ? "Sending…" : "Start" }}</button>
      </div>
    </section>
    <section v-else-if="picked" id="flow-run">
      <div id="flow-run-head" class="row">
        <h2 :title="`${picked.name || picked.design_name} ${picked.id}`">{{ picked.name || picked.design_name }} <span class="dim">{{ picked.id }}</span></h2>
        <span class="status" :data-status="picked.status">{{ picked.status }}</span>
        <nav id="flow-tabs">
          <button v-for="name in ['summary', 'log', 'files', 'layout'] as const" :key="name" type="button" :data-tab="name" :class="{ on: tab === name }" @click="tab = name">{{ name[0].toUpperCase() + name.slice(1) }}</button>
        </nav>
        <button v-if="!finished(picked.status)" id="flow-stop" type="button" title="Stop this run: one waiting before it runs, one running where it is" @click="stopRun">Stop</button>
        <button id="flow-again" type="button" title="Run it again: its files and settings in the run form, to change and send" @click="runAgain">Run again</button>
        <button id="flow-delete" type="button" :disabled="!finished(picked.status)" title="Delete this run from the server" @click="removeRun">Delete</button>
      </div>

      <div v-if="tab === 'summary'" id="flow-summary" class="pane">
        <nav id="flow-summary-tabs">
          <button type="button" data-summary="overview" :class="{ on: summaryTab === 'overview' }" title="The verdict, the numbers, timing by corner, the picture and every metric" @click="summaryTab = 'overview'">Overview</button>
          <button v-for="each in summaryTabs" :key="each.key" type="button" :data-summary="each.key" :class="{ on: summaryTab === each.key }" :title="`${each.title}: ${each.path || 'reports/timing/<corner>/max.rpt, min.rpt'}`" @click="summaryTab = each.key">{{ each.label }}</button>
        </nav>
        <template v-if="summaryTab === 'paths'">
          <label class="row">corner
            <select id="flow-path-corner" v-model="pathCorner">
              <option v-for="corner in pathCorners" :key="corner" :value="corner">{{ corner }}</option>
            </select>
          </label>
          <section v-if="slow" id="flow-slow" :data-met="slow.met">
            <p id="flow-slow-verdict" :class="slow.met ? 'ok' : 'bad'">
              <template v-if="slow.met">Timing met: {{ ns(slow.worst!) }} ns to spare of {{ ns(slow.allowed ?? 0) }} ns</template>
              <template v-else>Timing not met: {{ plural(slow.failing, "path fails", "paths fail") }}, worst {{ ns(slow.worst!) }} ns<template v-if="slow.allowed"> of {{ ns(slow.allowed) }} ns</template></template>
            </p>
            <template v-if="slow.suggestions.length">
              <h3>What might help</h3>
              <ol id="flow-slow-help">
                <li v-for="(one, at) in slow.suggestions" :key="at" class="flow-slow-suggestion">
                  <b class="title">{{ one.title }}</b><span v-if="one.gain && one.gain > 0.05" class="dim"> · about {{ ns(one.gain) }} ns back</span>
                  <p>{{ one.why }}</p>
                  <p>{{ one.fix }}</p>
                  <p v-if="one.setting" class="setting">
                    <code>{{ one.setting.key }} = {{ JSON.stringify(one.setting.value) }}</code>
                    <button type="button" class="link" :data-setting="one.setting.key" title="Run this run again, with this setting changed: its files and settings in the run form, to look over and send" @click="runAgainWith(one.setting.key, one.setting.value)">Run again with this</button>
                  </p>
                </li>
              </ol>
            </template>
            <template v-if="slow.groups.length">
              <h3>Failing paths <span class="dim">{{ slow.failing }} in {{ plural(slow.groups.length, "group", "groups") }}, by where they start and end</span></h3>
              <div class="flow-slow-table">
                <table id="flow-slow-groups">
                  <thead>
                    <tr><th>paths</th><th>worst, ns</th><th>from</th><th>to</th></tr>
                  </thead>
                  <tbody>
                    <tr v-for="(group, at) in slow.groups" :key="at" :title="group.check">
                      <td>{{ group.count }}</td>
                      <td class="bad">{{ group.worst.toFixed(3) }}</td>
                      <td>{{ group.start }}</td>
                      <td>{{ group.end }}</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </template>
            <h3>{{ slow.met ? "The slowest paths" : "The slowest failing paths, one of each kind" }}</h3>
            <details v-for="(path, at) in slow.slowest" :key="at" class="flow-slow-path" :open="at === 0">
              <summary>{{ path.start }} → {{ path.end }} <span :class="path.slack < 0 ? 'bad' : 'dim'">{{ ns(path.slack) }} ns</span></summary>
              <table class="flow-slow-parts">
                <tbody>
                  <tr v-for="part in path.parts" :key="part[0]" :data-part="part[0]">
                    <th>{{ part[0] }}</th>
                    <td>{{ ns(part[2]) }}</td>
                    <td class="dim">{{ part[1] ? plural(part[1], "cell", "cells") : "" }}</td>
                    <td class="bar"><span :style="{ width: partShare(part, path.arrival) }"></span></td>
                  </tr>
                  <tr><th>arrives</th><td>{{ ns(path.arrival) }}</td><td colspan="2" class="dim">needed by {{ ns(path.required) }}, {{ ns(path.allowed) }} between clock edges</td></tr>
                </tbody>
              </table>
              <details class="flow-slow-stages">
                <summary>{{ plural(path.stages.length, "cell", "cells") }}, one by one</summary>
                <table>
                  <thead>
                    <tr><th>pin</th><th>cell</th><th>for</th><th>fanout</th><th>wire</th><th>delay</th><th>drives</th></tr>
                  </thead>
                  <tbody>
                    <tr v-for="(stage, n) in path.stages" :key="n" :class="`kind-${stage.kind.replace(' ', '-')}`">
                      <td>{{ stage.pin }}</td>
                      <td>{{ stage.cell }}</td>
                      <td>{{ stage.kind }}</td>
                      <td>{{ stage.fanout ?? "" }}</td>
                      <td>{{ ns(stage.wire) }}</td>
                      <td>{{ ns(stage.delay) }}</td>
                      <td>{{ stage.net }}</td>
                    </tr>
                  </tbody>
                </table>
              </details>
            </details>
          </section>
          <template v-for="(path, at) in pathFiles" :key="path">
            <h3>{{ at === 0 ? "Worst setup paths" : "Worst hold paths" }} <button type="button" class="link dim" @click="reveal(path)">{{ path }}</button></h3>
            <pre class="flow-summary-text" :data-path="path">{{ summaryTexts[path] ?? "…" }}</pre>
          </template>
        </template>
        <template v-else-if="summaryTab !== 'overview'">
          <template v-for="each in SUMMARIES.filter((one) => one.key === summaryTab)" :key="each.key">
            <h3>{{ each.title }} <button type="button" class="link dim" @click="reveal(each.path)">{{ each.path }}</button></h3>
            <pre class="flow-summary-text" :data-path="each.path">{{ summaryTexts[each.path] ?? "…" }}</pre>
          </template>
        </template>
        <template v-else>
        <p v-if="picked.status === 'succeeded' && verdict" id="flow-verdict" :class="verdict.wrong.length ? 'bad' : 'ok'">
          {{ verdict.wrong.length ? `Not clean: ${verdict.wrong.join("; ")}` : "Clean: no DRC, LVS or antenna errors, and timing met" }}
        </p>
        <p v-else-if="picked.status === 'failed'" id="flow-verdict" class="bad">Failed: {{ picked.error }}</p>
        <p v-else id="flow-verdict" class="dim">{{ picked.status }}…</p>
        <dl class="facts">
          <dt>design</dt>
          <dd>{{ picked.design_name }}</dd>
          <dt>PDK</dt>
          <dd>{{ picked.pdk }}</dd>
          <dt>by</dt>
          <dd>{{ picked.submitted_by }}</dd>
          <dt>sent</dt>
          <dd>{{ when(picked.created) }}</dd>
          <dt>run time</dt>
          <dd>{{ picked.runtime_s ? `${picked.runtime_s.toFixed(1)} s` : "" }}</dd>
          <dt>size</dt>
          <dd>{{ picked.size_bytes ? sizeOf(picked.size_bytes) : "" }}, {{ files.length }} files</dd>
        </dl>
        <table v-if="verdict?.rows.length" id="flow-numbers">
          <tbody>
            <tr v-for="[said, value] in verdict.rows" :key="said">
              <th>{{ said }}</th>
              <td>{{ value }}</td>
            </tr>
          </tbody>
        </table>
        <template v-if="corners.length">
          <h3>Timing by corner, ns</h3>
          <table id="flow-corners">
            <thead>
              <tr>
                <th>corner</th>
                <th>setup slack</th>
                <th>setup TNS</th>
                <th>setup violations</th>
                <th>hold slack</th>
                <th>hold TNS</th>
                <th>hold violations</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="[corner, timing] in corners" :key="corner">
                <th>{{ corner }}</th>
                <td :class="{ bad: timing.setup_ws < 0 }">{{ number(timing.setup_ws) }}</td>
                <td>{{ number(timing.setup_tns) }}</td>
                <td>{{ timing.setup_vio }}</td>
                <td :class="{ bad: timing.hold_ws < 0 }">{{ number(timing.hold_ws) }}</td>
                <td>{{ number(timing.hold_tns) }}</td>
                <td>{{ timing.hold_vio }}</td>
              </tr>
            </tbody>
          </table>
        </template>
        <template v-if="outputs.render">
          <h3>Picture</h3>
          <img v-if="picture" id="flow-picture" :src="picture" :alt="outputs.render" :title="outputs.render" @click="reveal(outputs.render)" />
        </template>
        <template v-if="reports.length">
          <h3>Reports</h3>
          <ul id="flow-reports">
            <li v-for="report in reports" :key="report.path">
              <button type="button" class="link" @click="reveal(report.path)">{{ report.path.slice("reports/".length) }}</button>
              <span class="dim">{{ sizeOf(report.size) }}</span>
            </li>
          </ul>
        </template>
        <template v-if="Object.keys(metrics).length">
          <h3>All metrics <span class="dim">{{ metricRows.length }} of {{ Object.keys(metrics).length }}</span></h3>
          <input id="flow-metric-filter" v-model="metricFilter" placeholder="filter by name, as timing__setup or corner:nom_tt" spellcheck="false" />
          <table id="flow-metrics">
            <tbody>
              <tr v-for="[key, value] in metricRows" :key="key">
                <th>{{ key }}</th>
                <td>{{ number(value) }}</td>
              </tr>
            </tbody>
          </table>
        </template>
        </template>
      </div>

      <div v-else-if="tab === 'log'" id="flow-log" class="pane log" :data-state="logState" :data-lines="logLines" :data-steps="log.length" :data-errors="errorsInLog">
        <div class="row">
          <span>{{ logLines }} lines, {{ Math.max(log.length - 1, 0) }} steps, <span :class="{ bad: errorsInLog }">{{ errorsInLog }} errors</span>, {{ warningsInLog }} warnings</span>
          <span class="dim">{{ logState === "following" ? "following…" : logState === "ended" ? "to its end" : logState === "broken" ? "broken off" : "" }}</span>
          <span class="spacer" />
          <label><input v-model="stickToEnd" type="checkbox" /> keep to the end</label>
          <button v-if="logState !== 'following'" type="button" @click="followLog">Read again</button>
        </div>
        <div ref="logBox" class="lines" @scroll="scrolled">
          <details v-for="(section, at) in log" :key="at" class="step" :open="isOpen(at)" :data-step="section.step" @toggle="toggled(at, $event)">
            <summary>
              <span>{{ section.step }}</span>
              <span class="dim">{{ section.lines.length }}</span>
              <span v-if="section.errors" class="bad">{{ section.errors }} errors</span>
              <span v-if="section.warnings" class="warn">{{ section.warnings }} warnings</span>
            </summary>
            <pre v-if="isOpen(at)"><template v-for="(line, number) in section.lines" :key="number"><span :class="levelOf(line)">{{ line }}</span>{{ "\n" }}</template></pre>
          </details>
        </div>
      </div>

      <Layout v-else-if="tab === 'layout'" :server="server" :id="picked.id" :outputs="outputs" :files="files" :pdk="picked.pdk" />

      <div v-else id="flow-files" class="pane split">
        <div class="tree">
          <div class="row">
            <span>{{ files.length }} files</span>
            <span class="spacer" />
            <span v-if="fetching" class="dim">fetching {{ fetching.done }} of {{ fetching.of }}</span>
            <button id="flow-download" type="button" :disabled="chosen.size === 0 || fetching !== null" title="Download the files ticked, as a zip" @click="downloadChosen">Download {{ chosen.size }} ({{ sizeOf(chosenSize) }})</button>
          </div>
          <ul id="flow-tree">
            <li v-for="row in rows" :key="row.path" :data-path="row.path" :class="{ folder: row.folder, on: viewing?.path === row.path }" :style="{ paddingLeft: `${row.depth * 1.1 + 0.3}rem` }">
              <input type="checkbox" :checked="isChosen(row.path)" :title="row.folder ? 'Tick everything in it' : 'Tick to download'" @change="choose(row.path, ($event.target as HTMLInputElement).checked)" />
              <button v-if="row.folder" type="button" class="link" @click="toggle(row.path)">{{ open.has(row.path) ? "▾" : "▸" }} {{ row.name }}/</button>
              <button v-else type="button" class="link" @click="view(row.path)">{{ row.name }}</button>
              <span class="spacer" />
              <span class="dim">{{ row.folder ? `${row.files} · ` : "" }}{{ sizeOf(row.size) }}</span>
            </li>
          </ul>
        </div>
        <div id="flow-viewer" class="viewer" :data-path="viewing?.path ?? ''" :data-kind="viewing?.kind ?? ''">
          <template v-if="viewing">
            <div class="row">
              <strong>{{ viewing.path }}</strong>
              <span class="dim">{{ sizeOf(viewing.size) }}</span>
              <span class="spacer" />
              <button type="button" @click="save(viewing.path)">Save</button>
            </div>
            <pre v-if="viewing.kind === 'text'">{{ viewing.text }}</pre>
            <img v-else-if="viewing.kind === 'image'" :src="viewing.url" :alt="viewing.path" />
            <p v-else-if="viewing.kind === 'large'" class="dim">Large ({{ sizeOf(viewing.size) }}). <button type="button" class="link" @click="view(viewing.path, true)">Show it anyway</button></p>
            <p v-else class="dim">Not text: save it to open it elsewhere.</p>
          </template>
          <p v-else class="dim">Pick a file to read it.</p>
        </div>
      </div>
    </section>
    <section v-else id="flow-run" class="empty">
      <p class="dim">Pick a run.</p>
    </section>
  </div>
</template>

<style scoped>
#flow {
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
#flow-slow-help {
  padding-left: 1.4rem;
}
#flow-slow-help li {
  margin-bottom: 0.6rem;
}
#flow-slow-help p {
  margin: 0.15rem 0;
}
#flow-slow-help .setting code {
  margin-right: 0.6rem;
}
.flow-slow-table {
  max-height: 18rem;
  overflow: auto;
}
#flow-slow-groups td,
#flow-slow-groups th,
.flow-slow-parts td,
.flow-slow-parts th,
.flow-slow-stages td,
.flow-slow-stages th {
  padding: 0.1rem 0.5rem;
  text-align: left;
  white-space: nowrap;
}
.flow-slow-path {
  margin-bottom: 0.5rem;
}
.flow-slow-path > summary {
  cursor: pointer;
}
.flow-slow-parts .bar {
  width: 12rem;
}
.flow-slow-parts .bar span {
  display: block;
  height: 0.6rem;
  background: #388bfd;
  border-radius: 2px;
}
.flow-slow-parts tr[data-part="delay cells"] .bar span,
.flow-slow-parts tr[data-part="hold buffers"] .bar span {
  background: #f85149;
}
.flow-slow-stages tr.kind-delay-cell td:nth-child(3) {
  color: #f85149;
}
.bad {
  color: #f85149;
}
.ok {
  color: #3fb950;
}
.warn,
.warning {
  color: #d29922;
}
.error {
  color: #f85149;
}
h2 {
  margin: 0;
  font-size: 1rem;
}
/* A run's head on one line, however long its name: the name cut short
   (all of it on hover), its status, tabs and buttons always in place. */
#flow-run-head {
  flex-wrap: nowrap;
}
#flow-run-head h2 {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
#flow-run-head > :not(h2) {
  flex-shrink: 0;
}
#flow-run-head #flow-tabs {
  display: flex;
  flex-wrap: nowrap;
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
  text-align: left;
  font: inherit;
}
#flow-runs {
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
#flow-light {
  color: #8b949e;
}
#flow-light.ok {
  color: #3fb950;
}
#flow-light.bad {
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
.filters {
  display: flex;
  gap: 0.3rem;
}
.filters input,
.filters select {
  flex: 1;
  min-width: 0;
}
#flow-list {
  list-style: none;
  margin: 0;
  padding: 0;
}
#flow-list li {
  padding: 0.35rem 0.4rem;
  border-radius: 4px;
  cursor: pointer;
  border: 1px solid transparent;
}
#flow-list li:hover {
  background: #161b22;
}
#flow-list li.on {
  border-color: #58a6ff;
  background: #161b22;
}
#flow-list li.none {
  cursor: default;
  color: #8b949e;
}
.status {
  font-size: 0.8rem;
  padding: 0 0.35rem;
  border-radius: 3px;
  background: #30363d;
}
.status[data-status="succeeded"] {
  background: #1f6f3b;
}
.status[data-status="failed"] {
  background: #8e1519;
}
.status[data-status="running"] {
  background: #6e5205;
}
#flow-run {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  padding: 0.6rem;
  gap: 0.5rem;
}
#flow-start {
  flex: 1;
  min-width: 0;
  box-sizing: border-box;
  padding: 0.6rem;
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
  max-width: 52rem;
}
#flow-kind {
  display: flex;
  gap: 1.2rem;
  border: 1px solid #30363d;
  border-radius: 4px;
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
#flow-job-files {
  list-style: none;
  margin: 0;
  padding: 0;
}
#flow-job-files li {
  display: flex;
  gap: 0.6rem;
}
.form {
  display: grid;
  grid-template-columns: max-content minmax(0, 24rem);
  gap: 0.3rem 0.6rem;
  margin-top: 0.6rem;
}
.form label {
  display: contents;
}
#flow-config {
  font-family: ui-monospace, monospace;
  font-size: 0.8rem;
  background: #0d1117;
  color: inherit;
  border: 1px solid #30363d;
}
#flow-job-problems {
  margin: 0;
  padding-left: 1.2rem;
}
#flow-run.empty {
  align-items: center;
  justify-content: center;
}
#flow-tabs button.on {
  border-color: #58a6ff;
}
#flow-summary-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 0.3rem;
  margin: 0 0 0.6rem;
  padding-bottom: 0.4rem;
  border-bottom: 1px solid #26303a;
}
#flow-summary-tabs button.on {
  border-color: #58a6ff;
}
.flow-summary-text {
  margin: 0 0 0.8rem;
  padding: 0.5rem 0.6rem;
  overflow: auto;
  background: #0b0f14;
  border: 1px solid #26303a;
  border-radius: 4px;
  font-size: 0.8rem;
  line-height: 1.35;
}
.pane {
  flex: 1;
  min-height: 0;
  overflow: auto;
}
#flow-verdict {
  font-weight: 600;
  margin: 0.2rem 0 0.6rem;
}
.facts {
  display: grid;
  grid-template-columns: max-content 1fr;
  gap: 0.15rem 0.8rem;
  margin: 0;
}
.facts dt {
  color: #8b949e;
}
.facts dd {
  margin: 0;
}
table {
  border-collapse: collapse;
  margin-top: 0.5rem;
}
th,
td {
  text-align: left;
  padding: 0.1rem 0.8rem 0.1rem 0;
  font-weight: normal;
}
td {
  font-variant-numeric: tabular-nums;
}
#flow-corners td,
#flow-numbers td {
  text-align: right;
}
thead th {
  color: #8b949e;
}
tbody th {
  color: #c9d1d9;
}
#flow-reports {
  list-style: none;
  padding: 0;
  margin: 0;
  columns: 2;
}
#flow-reports li {
  display: flex;
  gap: 0.5rem;
}
#flow-picture {
  display: block;
  max-width: min(100%, 32rem);
  background: #fff;
  cursor: zoom-in;
}
#flow-metric-filter {
  width: 100%;
  max-width: 30rem;
}
.log {
  display: flex;
  flex-direction: column;
  overflow: hidden;
}
.lines {
  flex: 1;
  min-height: 0;
  overflow: auto;
  margin-top: 0.4rem;
  border: 1px solid #30363d;
  border-radius: 4px;
}
.step summary {
  display: flex;
  gap: 0.6rem;
  cursor: pointer;
  padding: 0.1rem 0.4rem;
  position: sticky;
  top: 0;
  background: #0d1117;
}
pre {
  margin: 0;
  padding: 0.2rem 0.6rem;
  font-size: 0.8rem;
  white-space: pre-wrap;
  word-break: break-all;
}
.split {
  display: flex;
  gap: 0.6rem;
  overflow: hidden;
}
.tree {
  box-sizing: border-box;
  width: 40%;
  min-width: 18rem;
  display: flex;
  flex-direction: column;
}
#flow-tree {
  list-style: none;
  margin: 0.4rem 0 0;
  padding: 0;
  overflow: auto;
  flex: 1;
}
#flow-tree li {
  display: flex;
  align-items: center;
  gap: 0.35rem;
  white-space: nowrap;
}
#flow-tree li.on {
  background: #161b22;
}
.viewer {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  overflow: auto;
  border-left: 1px solid #30363d;
  padding-left: 0.6rem;
}
.viewer img {
  max-width: 100%;
  background: #fff;
  margin-top: 0.4rem;
}
.transform-what {
  margin: 2px 0 8px;
  color: #8b949e;
  font-size: 0.85rem;
}
</style>
