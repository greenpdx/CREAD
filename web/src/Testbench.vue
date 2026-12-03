<script setup lang="ts">
// The project's testbenches, in Verilog: one edited at a time, what is
// wrong with it marked on its lines as it is typed, formatted, kept with
// the project, opened from a file and saved to one; run, and what it
// printed and what failed shown, each going to its time in the waveform
// and its line here.
import { computed, nextTick, onMounted, ref, watch } from "vue";
import type { Project } from "../pkg/creda_web.js";
import { Project as Projects } from "../pkg/creda_web.js";
import type { BenchRun } from "./sim";
import { download } from "./storage";

const props = defineProps<{
  /// The project on screen, if there is one.
  get: () => Project | null;
  /// Changes when another project is put on screen.
  version: number;
  /// The last run: what came of it, or why it could not be played.
  result: { run: BenchRun } | { error: string } | null;
  busy: boolean;
  /// Whether the waveform pane shows the run.
  waves: boolean;
}>();
const emit = defineEmits<{
  run: [name: string, text: string];
  waves: [shown: boolean];
  goto: [time: number];
  changed: [];
  close: [];
}>();

interface Said {
  line: number;
  column: number;
  message: string;
}

const names = ref<string[]>([]);
const name = ref("");
const text = ref("");
const problems = ref<Said[]>([]);
const note = ref("");
const marked = ref<number | null>(null);
const editor = ref<HTMLTextAreaElement | null>(null);
const gutter = ref<HTMLElement | null>(null);
const opener = ref<HTMLInputElement | null>(null);

// The panel's width, dragged by its left edge, and whether it is folded
// to a strip so the waveform has the width: both remembered in this
// browser. No width: as wide as it is laid out to be.
const WIDTH_KEY = "creda-bench-width";
const FOLDED_KEY = "creda-bench-folded";
const NARROWEST = 260;
function remembered(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function remember(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Not remembered; it holds for now.
  }
}
const width = ref<number | null>(Number(remembered(WIDTH_KEY)) || null);
const folded = ref(remembered(FOLDED_KEY) === "1");
const panel = ref<HTMLElement | null>(null);
function fold(to: boolean) {
  folded.value = to;
  remember(FOLDED_KEY, to ? "1" : null);
}
/// Its width as it may be: never so narrow its buttons wrap away, never
/// so wide nothing is left beside it.
const fitted = (wanted: number) => Math.round(Math.max(NARROWEST, Math.min(wanted, window.innerWidth - 240)));
let dragFrom: { x: number; width: number } | null = null;
function dragStart(event: PointerEvent) {
  (event.target as Element).setPointerCapture(event.pointerId);
  dragFrom = { x: event.clientX, width: panel.value?.getBoundingClientRect().width ?? NARROWEST };
}
function dragMove(event: PointerEvent) {
  if (!dragFrom) return;
  width.value = fitted(dragFrom.width + dragFrom.x - event.clientX);
}
function dragEnd() {
  if (!dragFrom) return;
  dragFrom = null;
  remember(WIDTH_KEY, width.value === null ? null : String(width.value));
}
/// Back to the width it is laid out to be.
function unsize() {
  width.value = null;
  remember(WIDTH_KEY, null);
}
const style = computed(() => (folded.value || width.value === null ? {} : { width: `${fitted(width.value)}px`, minWidth: "0", maxWidth: "none" }));
/// The verdict in a word or two, for the strip.
const brief = computed(() => {
  if (state.value === "running") return "…";
  if (!props.result) return "";
  if ("error" in props.result) return "!";
  if (state.value === "passed") return "✓";
  const failed = props.result.run.failures.length;
  return failed > 0 ? `✗ ${failed}` : "✗";
});

const lines = computed(() => text.value.split("\n").length);
const badLines = computed(() => {
  const bad = new Map<number, string>();
  for (const problem of problems.value) {
    if (problem.line > 0 && !bad.has(problem.line)) bad.set(problem.line, problem.message);
  }
  return bad;
});
const failedLines = computed(() => {
  const failed = new Set<number>();
  if (props.result && "run" in props.result) {
    for (const failure of props.result.run.failures) failed.add(failure.line);
  }
  return failed;
});
const state = computed(() => {
  if (props.busy) return "running";
  if (!props.result) return "idle";
  if ("error" in props.result) return "error";
  const { run } = props.result;
  return run.failures.length === 0 && run.finished ? "passed" : "failed";
});

/// The project's testbenches again, the one shown kept if it still is.
function reload() {
  const project = props.get();
  names.value = project ? project.testbenches() : [];
  if (!names.value.includes(name.value)) {
    name.value = names.value[0] ?? "";
  }
  text.value = name.value && project ? project.testbench(name.value) : "";
  note.value = "";
  check();
}

let timer = 0;
function check() {
  window.clearTimeout(timer);
  const project = props.get();
  if (!project || !name.value) {
    problems.value = [];
    return;
  }
  problems.value = JSON.parse(project.check_testbench(name.value, text.value)) as Said[];
}

/// Typed in: kept with the project, and checked once the typing stops.
function edited() {
  const project = props.get();
  if (!project || !name.value) return;
  project.set_testbench(name.value, text.value);
  emit("changed");
  window.clearTimeout(timer);
  timer = window.setTimeout(check, 250);
}

function choose(next: string) {
  name.value = next;
  reload();
}

/// A name not yet taken: `testbench.v`, then `testbench2.v` and on.
function freeName(base: string): string {
  const stem = base.replace(/\.s?v$/, "");
  const end = base.endsWith(".sv") ? ".sv" : ".v";
  let candidate = `${stem}${end}`;
  for (let count = 2; names.value.includes(candidate); count += 1) candidate = `${stem}${count}${end}`;
  return candidate;
}

function make() {
  const project = props.get();
  if (!project) return;
  try {
    const started = project.new_testbench();
    const fresh = freeName("testbench.v");
    project.set_testbench(fresh, started);
    name.value = fresh;
    emit("changed");
    reload();
  } catch (error) {
    note.value = error instanceof Error ? error.message : String(error);
  }
}

async function open(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  const project = props.get();
  if (!file || !project) return;
  const read = await file.text();
  const fresh = names.value.includes(file.name) ? file.name : freeName(file.name.match(/\.s?v$/) ? file.name : `${file.name}.v`);
  try {
    project.set_testbench(fresh, read);
  } catch (error) {
    note.value = error instanceof Error ? error.message : String(error);
    return;
  }
  name.value = fresh;
  emit("changed");
  reload();
}

function save() {
  if (name.value) download(name.value, text.value, "text/plain");
}

function format() {
  try {
    text.value = Projects.format_verilog(name.value, text.value);
    note.value = "";
    edited();
  } catch (error) {
    note.value = error instanceof Error ? error.message : String(error);
  }
}

function remove() {
  const project = props.get();
  if (!project || !name.value || !window.confirm(`Take ${name.value} out of the project?`)) return;
  project.remove_testbench(name.value);
  emit("changed");
  name.value = "";
  reload();
}

function run() {
  check();
  if (name.value && problems.value.length === 0) emit("run", name.value, text.value);
}

/// A line of the file shown and selected.
async function mark(line: number) {
  marked.value = line;
  const element = editor.value;
  if (!element || line <= 0) return;
  const all = text.value.split("\n");
  const start = all.slice(0, line - 1).reduce((sum, each) => sum + each.length + 1, 0);
  element.focus();
  element.setSelectionRange(start, start + (all[line - 1]?.length ?? 0));
  const lineHeight = parseFloat(getComputedStyle(element).lineHeight) || 16;
  element.scrollTop = Math.max(0, (line - 4) * lineHeight);
  await nextTick();
  scrolled();
}

/// Something of the run picked: the waveform at its time, its line here.
function pick(time: number, line: number) {
  emit("goto", time);
  if (line > 0) void mark(line);
}

function scrolled() {
  if (gutter.value && editor.value) gutter.value.scrollTop = editor.value.scrollTop;
}

watch(() => props.version, reload);
onMounted(reload);
</script>

<template>
  <section v-if="folded" id="bench" ref="panel" class="folded" :data-state="state" :data-name="name" :data-problems="problems.length" data-folded="yes">
    <button id="bench-unfold" type="button" title="Open the testbench panel again" @click="fold(false)">‹</button>
    <button id="bench-run" type="button" class="go" :disabled="!name || busy || problems.length > 0" :title="`Run ${name}: play it from time zero`" @click="run">▶</button>
    <span id="bench-brief" :class="state === 'passed' ? 'good' : state === 'idle' || state === 'running' ? 'dim' : 'bad'" :title="state">{{ brief }}</span>
    <span class="name" :title="name">{{ name }}</span>
  </section>
  <section v-else id="bench" ref="panel" :style="style" :data-state="state" :data-name="name" :data-problems="problems.length" :data-marked="marked ?? ''" data-folded="no">
    <div id="bench-edge" title="Drag to make the testbench wider or narrower; double-click for its usual width" @pointerdown="dragStart" @pointermove="dragMove" @pointerup="dragEnd" @pointercancel="dragEnd" @dblclick="unsize" />
    <div class="row">
      <h2>Testbench</h2>
      <select v-if="names.length > 0" id="bench-name" :value="name" title="The project's testbenches" @change="choose(($event.target as HTMLSelectElement).value)">
        <option v-for="each in names" :key="each">{{ each }}</option>
      </select>
      <span class="spacer" />
      <button id="bench-fold" type="button" title="Fold the panel to a strip, Run kept on it: the waveform gets the width" @click="fold(true)">›</button>
      <button type="button" class="close" title="Close the testbench (Escape)" @click="emit('close')">Close</button>
    </div>
    <div class="row">
      <button id="bench-new" type="button" title="A testbench for the top module as it is drawn: its inputs driven, its clock, the waveform saved" @click="make">New</button>
      <button id="bench-open" type="button" title="Open a testbench from a Verilog file" @click="opener?.click()">Open</button>
      <input ref="opener" id="bench-file" type="file" accept=".v,.sv" hidden @change="open" />
      <button id="bench-save" type="button" :disabled="!name" title="Save this testbench to a file" @click="save">Save</button>
      <button id="bench-format" type="button" :disabled="!name" title="Lay it out the one way, comments kept" @click="format">Format</button>
      <button id="bench-remove" type="button" :disabled="!name" title="Take this testbench out of the project" @click="remove">Remove</button>
      <span class="spacer" />
      <label id="bench-waves-label" title="Show the run in the waveform pane; unticked, the pane is hidden while the testbench is open, and the run is kept to show when ticked"><input id="bench-waves" type="checkbox" :checked="waves" @change="emit('waves', ($event.target as HTMLInputElement).checked)" /> waveforms</label>
      <button id="bench-run" type="button" class="go" :disabled="!name || busy || problems.length > 0" title="Play it from time zero: the waveform and the sheet then show its run" @click="run">Run</button>
    </div>
    <p v-if="note" id="bench-note" class="bad">{{ note }}</p>
    <p v-if="!name" class="note">No testbench yet. <strong>New</strong> starts one for the top module; <strong>Open</strong> takes one from a file.</p>
    <div v-else class="editor">
      <div ref="gutter" class="gutter" aria-hidden="true">
        <div v-for="number in lines" :key="number" :class="{ bad: badLines.has(number), failed: failedLines.has(number), marked: marked === number }" :data-line="number" :title="badLines.get(number) ?? ''">{{ number }}</div>
      </div>
      <textarea id="bench-text" ref="editor" v-model="text" spellcheck="false" wrap="off" @input="edited" @scroll="scrolled" />
    </div>
    <ul v-if="problems.length > 0" id="bench-problems">
      <li v-for="(problem, at) in problems" :key="at" :data-line="problem.line" @click="mark(problem.line)">
        <span class="where">{{ problem.line > 0 ? `${problem.line}:${problem.column}` : "" }}</span> {{ problem.message }}
      </li>
    </ul>
    <template v-if="result">
      <p v-if="'error' in result" id="bench-error" class="bad">{{ result.error }}</p>
      <template v-else>
        <p id="bench-verdict" :class="state === 'passed' ? 'good' : 'bad'">
          <template v-if="state === 'passed'">Passed, to <code>$finish</code> at time {{ result.run.time }}.</template>
          <template v-else-if="result.run.failures.length > 0">{{ result.run.failures.length }} failed, the run to time {{ result.run.time }}.</template>
          <template v-else>Ended at time {{ result.run.time }} with nothing more to do, before <code>$finish</code>.</template>
        </p>
        <ul v-if="result.run.failures.length > 0" id="bench-failures">
          <li v-for="(failure, at) in result.run.failures" :key="at" :data-time="failure.time" :data-line="failure.line" title="Show this time in the waveform" @click="pick(failure.time, failure.line)">
            <span class="where">{{ failure.time }}</span> <span v-if="failure.line > 0" class="dim">line {{ failure.line }}</span> {{ failure.message }}
          </li>
        </ul>
        <ol v-if="result.run.entries.length > 0" id="bench-log">
          <li v-for="(entry, at) in result.run.entries" :key="at" :class="{ bad: entry.failed }" :data-time="entry.time" title="Show this time in the waveform" @click="pick(entry.time, entry.line)">
            <span class="where">{{ entry.time }}</span> {{ entry.text }}
          </li>
        </ol>
      </template>
    </template>
  </section>
</template>

<style scoped>
#bench {
  position: relative;
  flex: none;
  width: 38%;
  min-width: 22rem;
  max-width: 48rem;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
  padding: 0.5rem 0.6rem;
  border-left: 1px solid #26303a;
  background: #101418;
  min-height: 0;
  overflow: hidden;
  font-size: 0.85rem;
}
#bench-edge {
  position: absolute;
  top: 0;
  bottom: 0;
  left: -3px;
  width: 6px;
  cursor: ew-resize;
  touch-action: none;
  z-index: 2;
}
#bench-edge:hover {
  background: #1f6feb55;
}
#bench.folded {
  width: 2.6rem;
  min-width: 0;
  align-items: center;
  padding: 0.5rem 0.2rem;
}
#bench.folded button {
  width: 2rem;
  padding: 0.2rem 0;
}
#bench-brief {
  font-weight: 600;
  white-space: nowrap;
}
#bench.folded .name {
  writing-mode: vertical-rl;
  color: #8b949e;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
  max-height: 50%;
}
.row {
  display: flex;
  align-items: center;
  gap: 0.35rem;
  flex-wrap: wrap;
}
h2 {
  margin: 0;
  font-size: 0.95rem;
}
.spacer {
  flex: 1;
}
.note,
.dim {
  color: #8b949e;
}
.bad {
  color: #f85149;
}
.good {
  color: #3fb950;
}
p {
  margin: 0;
}
#bench-waves-label {
  display: flex;
  align-items: center;
  gap: 0.25rem;
  white-space: nowrap;
}
.go {
  font-weight: 600;
}
.editor {
  flex: 1;
  min-height: 8rem;
  display: flex;
  border: 1px solid #26303a;
  border-radius: 4px;
  overflow: hidden;
  font-family: ui-monospace, monospace;
  font-size: 0.8rem;
  line-height: 1.35;
}
.gutter {
  flex: none;
  padding: 0.3rem 0.4rem;
  overflow: hidden;
  text-align: right;
  color: #6e7681;
  background: #0d1117;
  user-select: none;
  min-width: 2.2rem;
}
.gutter .bad {
  color: #fff;
  background: #a1262c;
}
.gutter .failed {
  color: #fff;
  background: #9a6700;
}
.gutter .marked {
  outline: 1px solid #58a6ff;
}
textarea {
  flex: 1;
  margin: 0;
  padding: 0.3rem 0.5rem;
  border: none;
  outline: none;
  resize: none;
  background: #0d1117;
  color: #e6edf3;
  font: inherit;
  line-height: inherit;
  tab-size: 2;
  white-space: pre;
}
ul,
ol {
  margin: 0;
  padding: 0;
  list-style: none;
  max-height: 10rem;
  overflow-y: auto;
}
li {
  padding: 0.1rem 0.2rem;
  cursor: pointer;
  font-family: ui-monospace, monospace;
  font-size: 0.8rem;
  white-space: pre-wrap;
}
li:hover {
  background: #161b22;
}
.where {
  color: #8b949e;
  display: inline-block;
  min-width: 3.5rem;
}
#bench-problems li {
  color: #f85149;
}
</style>
