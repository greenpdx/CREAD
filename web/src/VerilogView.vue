<script setup lang="ts">
// The design as Verilog, in a window over the sheet: the top and every
// module it uses, as `creda verilog` writes them, each line numbered. It
// follows the drawing while open. Save keeps it as a file by the top's
// name; what keeps the drawing from being written is said instead. The
// module on screen can be saved alone, as a file by its name.
import { computed, onMounted, ref, watch } from "vue";
import type { Project } from "../pkg/creda_web.js";
import { download } from "./storage";

const props = defineProps<{
  /// The project on screen.
  get: () => Project | null;
  /// Changes when the project does: the Verilog is written again.
  version: number;
}>();
const emit = defineEmits<{ close: []; saved: [name: string] }>();

const text = ref("");
const problem = ref("");
const top = ref("");
const root = ref<HTMLElement | null>(null);

function write() {
  const project = props.get();
  if (!project) {
    return;
  }
  top.value = project.top();
  try {
    text.value = project.verilog();
    problem.value = "";
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
}

onMounted(() => {
  write();
  root.value?.focus();
});
watch(() => props.version, write);

const lines = computed(() => text.value.replace(/\n$/, "").split("\n"));
const name = computed(() => `${top.value}.v`);

function save() {
  if (!problem.value) {
    download(name.value, text.value, "text/plain");
    emit("saved", name.value);
  }
}

// The module on screen, as a file of its own: it and the library's blocks
// it places; the project's modules it places are only named.
const shown = ref("");
const shownProblem = ref("");
function saveModule() {
  const project = props.get();
  if (!project) {
    return;
  }
  const file = `${project.module_name()}.v`;
  try {
    download(file, project.module_verilog(), "text/plain");
    shownProblem.value = "";
    emit("saved", file);
  } catch (error) {
    shownProblem.value = error instanceof Error ? error.message : String(error);
  }
}
function follow() {
  shown.value = props.get()?.module_name() ?? "";
}
onMounted(follow);
watch(() => props.version, follow);
</script>

<template>
  <section id="verilog-view" ref="root" tabindex="-1" :data-lines="problem ? 0 : lines.length" @keydown.escape.stop.prevent="emit('close')">
    <header>
      <h2>Verilog <code>{{ name }}</code></h2>
      <button id="verilog-save" type="button" :disabled="!!problem" title="Save it as a file, by the top's name" @click="save">Save</button>
      <button id="verilog-save-module" type="button" :title="`Save only the module ${shown}, and the library's blocks it places, as ${shown}.v`" @click="saveModule">Save {{ shown }}.v alone</button>
      <span class="spacer" />
      <button id="verilog-close" type="button" title="Back to the sheet (Escape)" @click="emit('close')">Close</button>
    </header>
    <p class="dim">The top and every module it uses, as <code>creda verilog</code> writes them. It follows the drawing while this is open.</p>
    <p v-if="shownProblem" id="verilog-module-problem" class="bad">{{ shown }}.v not written: {{ shownProblem }}</p>
    <p v-if="problem" id="verilog-problem" class="bad">Not written: {{ problem }}</p>
    <pre v-else id="verilog-text"><code><span v-for="(line, at) in lines" :key="at" class="line"><span class="number">{{ at + 1 }}</span>{{ line }}
</span></code></pre>
  </section>
</template>

<style scoped>
#verilog-view {
  position: fixed;
  z-index: 30;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  width: min(900px, calc(100vw - 32px));
  height: calc(100vh - 96px);
  padding: 12px 16px 16px;
  background: #161b22;
  border: 1px solid #30363d;
  border-radius: 8px;
  box-shadow: 0 8px 24px rgb(0 0 0 / 40%);
  color: #c9d1d9;
  outline: none;
}
header {
  display: flex;
  gap: 8px;
  align-items: center;
}
h2 {
  margin: 0 8px 0 0;
  font-size: 15px;
}
.spacer {
  flex: 1;
}
.dim {
  margin: 8px 0;
  color: #8b949e;
  font-size: 13px;
}
.bad {
  color: #f85149;
  font-size: 13px;
}
pre {
  flex: 1;
  margin: 0;
  overflow: auto;
  padding: 8px 0;
  background: #0d1117;
  border: 1px solid #30363d;
  border-radius: 6px;
  font: 13px/1.45 ui-monospace, monospace;
  tab-size: 2;
}
.line {
  display: block;
  padding-right: 12px;
  white-space: pre;
}
.number {
  display: inline-block;
  width: 4ch;
  margin-right: 12px;
  color: #6e7681;
  text-align: right;
  user-select: none;
}
</style>
