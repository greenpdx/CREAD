<script setup lang="ts">
// The Verilog blocks: those of the project, and the library of them kept
// apart from any project. A project's block has its pins arranged, its
// Verilog edited (imported again under its name, its pins where they
// were, what is wired to it kept), is put in the library, or deleted. A
// library's block is placed in the project, edited, or deleted; Verilog
// files are added to it, and the whole of it carried to another machine
// as a file.
import { onMounted, ref, watch } from "vue";
import type { Project } from "../pkg/creda_web.js";
import { Project as Projects } from "../pkg/creda_web.js";
import { type LibraryBlock, type LibraryPin, browserLibrary, exportLibrary, moduleName, parseLibrary } from "./library";
import { download } from "./storage";

interface Pin {
  name: string;
  dir: string;
  width: string;
  side: "left" | "right";
}

interface Block {
  name: string;
  note: string;
  stale: boolean;
  pins: Pin[];
}

/// The Verilog being edited, and where it is to go.
interface Editing {
  where: "project" | "library";
  name: string;
  text: string;
  problem: string;
}

const props = defineProps<{
  get: () => Project | null;
  /// Changes when the project does: its blocks are read again.
  version: number;
}>();
const emit = defineEmits<{
  close: [];
  changed: [];
  /// The pin designer, on a block of the project.
  pins: [name: string];
  /// A block of the project, in hand to place with the next click.
  place: [name: string];
  /// A Verilog file to import, by the page's own way of picking one.
  import: [];
  said: [text: string, bad: boolean];
}>();

const store = browserLibrary();
const blocks = ref<Block[]>([]);
const library = ref<LibraryBlock[]>([]);
const editing = ref<Editing | null>(null);
const addInput = ref<HTMLInputElement | null>(null);
const importInput = ref<HTMLInputElement | null>(null);

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

function readProject() {
  const project = props.get();
  if (!project) {
    blocks.value = [];
    return;
  }
  const modules = JSON.parse(project.modules()) as { name: string; verilog: boolean }[];
  blocks.value = modules.filter((each) => each.verilog).map((each) => JSON.parse(project.block(each.name)) as Block);
}

async function readLibrary() {
  try {
    library.value = await store.list();
  } catch (error) {
    emit("said", `the library could not be read: ${message(error)}`, true);
  }
}

onMounted(() => {
  readProject();
  void readLibrary();
});
watch(() => props.version, readProject);

const pinsOf = (block: Block): LibraryPin[] => block.pins.map((pin) => ({ name: pin.name, side: pin.side }));
const ports = (count: number) => (count === 1 ? "1 port" : `${count} ports`);

// ---- the project's ----

function edit(name: string) {
  const project = props.get();
  if (project) {
    editing.value = { where: "project", name, text: project.block_source(name), problem: "" };
  }
}

async function toLibrary(block: Block) {
  const project = props.get();
  if (!project) {
    return;
  }
  const kept = library.value.find((each) => each.name === block.name);
  if (kept && !window.confirm(`The library has a block \`${block.name}\` already. Replace it with this one?`)) {
    return;
  }
  try {
    await store.put({ name: block.name, source: project.block_source(block.name), pins: pinsOf(block), saved: Date.now() });
    emit("said", `\`${block.name}\` is in the library`, false);
  } catch (error) {
    emit("said", `not put in the library: ${message(error)}`, true);
  }
  await readLibrary();
}

function remove(name: string) {
  try {
    props.get()?.remove_module(name);
    emit("said", `\`${name}\` deleted from the project`, false);
  } catch (error) {
    emit("said", message(error), true);
  }
  emit("changed");
  readProject();
}

// ---- the library's ----

function editKept(block: LibraryBlock) {
  editing.value = { where: "library", name: block.name, text: block.source, problem: "" };
}

/// Placed in the project: brought in if it is not there, its pins as the
/// library has them; then in hand.
function place(block: LibraryBlock) {
  const project = props.get();
  if (!project) {
    return;
  }
  const there = blocks.value.find((each) => each.name === block.name);
  if (there) {
    if (project.block_source(block.name) !== block.source) {
      emit("said", `the project has a block \`${block.name}\` already, with other Verilog: edit or delete one of them first`, true);
      return;
    }
  } else if (JSON.parse(project.modules()).some((each: { name: string }) => each.name === block.name)) {
    emit("said", `the project has a module \`${block.name}\` drawn: rename it to place this block`, true);
    return;
  } else {
    try {
      const made = JSON.parse(project.import_block(`${block.name}.v`, block.source, block.name, JSON.stringify(block.pins))) as { said: string };
      emit("said", made.said, false);
    } catch (error) {
      emit("said", message(error), true);
      return;
    }
    emit("changed");
    readProject();
  }
  emit("place", block.name);
}

async function removeKept(name: string) {
  if (!window.confirm(`Delete \`${name}\` from the library? Projects that have it keep their own.`)) {
    return;
  }
  await store.remove(name);
  emit("said", `\`${name}\` deleted from the library`, false);
  await readLibrary();
}

/// Verilog that reads, and the name of its module; what is wrong, thrown.
function checked(text: string): string {
  const name = moduleName(text);
  if (!name) {
    throw new Error("there is no module in it");
  }
  Projects.format_verilog(`${name}.v`, text);
  return name;
}

async function add(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) {
    return;
  }
  const text = await file.text();
  let name: string;
  try {
    name = checked(text);
  } catch (error) {
    emit("said", `${file.name}: ${message(error)}`, true);
    return;
  }
  if (library.value.some((each) => each.name === name) && !window.confirm(`The library has a block \`${name}\` already. Replace it?`)) {
    return;
  }
  await store.put({ name, source: text, pins: [], saved: Date.now() });
  emit("said", `\`${name}\` added to the library`, false);
  await readLibrary();
}

function exported() {
  download("creda-library.json", exportLibrary(library.value), "application/json");
  emit("said", `the library saved: ${library.value.length} blocks`, false);
}

async function imported(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (!file) {
    return;
  }
  try {
    const kept = parseLibrary(await file.text());
    for (const block of kept) {
      await store.put(block);
    }
    emit("said", `${kept.length} blocks put in the library from ${file.name}`, false);
  } catch (error) {
    emit("said", `${file.name}: ${message(error)}`, true);
  }
  await readLibrary();
}

// ---- editing ----

async function save() {
  const now = editing.value;
  const project = props.get();
  if (!now) {
    return;
  }
  try {
    if (now.where === "project") {
      if (!project) {
        return;
      }
      emit("said", project.edit_block(now.name, now.text), false);
      emit("changed");
      readProject();
    } else {
      checked(now.text);
      const kept = library.value.find((each) => each.name === now.name);
      await store.put({ name: now.name, source: now.text, pins: kept?.pins ?? [], saved: Date.now() });
      emit("said", `\`${now.name}\` saved in the library`, false);
      await readLibrary();
    }
    editing.value = null;
  } catch (error) {
    now.problem = message(error);
  }
}
</script>

<template>
  <section id="blocks" tabindex="-1" :data-project="blocks.length" :data-library="library.length" @keydown.escape.stop.prevent="editing ? (editing = null) : emit('close')">
    <header>
      <h2>Verilog blocks</h2>
      <span class="spacer" />
      <button id="blocks-close" type="button" title="Back to the sheet (Escape)" @click="emit('close')">Close</button>
    </header>

    <div v-if="editing" id="block-editor" :data-where="editing.where" :data-block="editing.name">
      <h3>{{ editing.where === "project" ? "The project's" : "The library's" }} <code>{{ editing.name }}</code></h3>
      <textarea id="block-editor-text" v-model="editing.text" spellcheck="false" @input="editing.problem = ''" />
      <p v-if="editing.problem" id="block-editor-problem" class="bad">{{ editing.problem }}</p>
      <p class="dim">{{ editing.where === "project" ? "Saved, it is imported again under its name: its pins stay where they were, and what is wired to it stays wired, port by port." : "Saved in the library; a project that has it keeps its own until it is placed again." }}</p>
      <div class="row">
        <button id="block-editor-save" type="button" @click="save">Save</button>
        <button id="block-editor-cancel" type="button" @click="editing = null">Cancel</button>
      </div>
    </div>

    <template v-else>
      <h3>In this project</h3>
      <ul id="blocks-project">
        <li v-for="block in blocks" :key="block.name" :data-block="block.name">
          <span class="name"><code>{{ block.name }}</code> <span class="dim">{{ ports(block.pins.length) }}</span><span v-if="block.stale" class="bad"> · its Verilog changed: import it again</span></span>
          <button type="button" data-act="pins" title="Arrange its pins" @click="emit('pins', block.name)">Pins</button>
          <button type="button" data-act="edit" title="Edit its Verilog" @click="edit(block.name)">Edit</button>
          <button type="button" data-act="library" title="Keep it in the library, for other projects" @click="toLibrary(block)">To library</button>
          <button type="button" data-act="delete" title="Delete it from the project: not while it is placed" @click="remove(block.name)">Delete</button>
        </li>
        <li v-if="!blocks.length" class="dim none">None yet.</li>
      </ul>
      <div class="row">
        <button id="blocks-import" type="button" title="A Verilog file, made into a block of the project" @click="emit('import')">Import Verilog</button>
      </div>

      <h3>My library <span class="dim">· kept in {{ store.where }}</span></h3>
      <ul id="blocks-library">
        <li v-for="block in library" :key="block.name" :data-block="block.name">
          <span class="name"><code>{{ block.name }}</code></span>
          <button type="button" data-act="place" title="Into this project, and in hand to place" @click="place(block)">Place</button>
          <button type="button" data-act="edit" title="Edit its Verilog" @click="editKept(block)">Edit</button>
          <button type="button" data-act="delete" title="Delete it from the library" @click="removeKept(block.name)">Delete</button>
        </li>
        <li v-if="!library.length" class="dim none">Empty: put a project's block in it, or add a Verilog file.</li>
      </ul>
      <div class="row">
        <button id="library-add" type="button" title="A Verilog file, kept in the library" @click="addInput?.click()">Add Verilog</button>
        <button id="library-export" type="button" :disabled="!library.length" title="The whole library as a file, to take to another machine" @click="exported">Export</button>
        <button id="library-import" type="button" title="Blocks from a library file, added to this one" @click="importInput?.click()">Import</button>
        <input id="library-file" ref="addInput" type="file" accept=".v,.sv" hidden @change="add" />
        <input id="library-import-file" ref="importInput" type="file" accept=".json,application/json" hidden @change="imported" />
      </div>
    </template>
  </section>
</template>

<style scoped>
#blocks {
  position: fixed;
  z-index: 30;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
  display: flex;
  flex-direction: column;
  width: min(760px, calc(100vw - 32px));
  max-height: calc(100vh - 96px);
  overflow: auto;
  padding: 12px 16px 16px;
  background: #161b22;
  border: 1px solid #30363d;
  border-radius: 8px;
  box-shadow: 0 8px 24px rgb(0 0 0 / 40%);
  color: #c9d1d9;
  outline: none;
}
header,
.row {
  display: flex;
  gap: 8px;
  align-items: center;
}
h2 {
  margin: 0;
  font-size: 15px;
}
h3 {
  margin: 16px 0 6px;
  font-size: 13px;
}
.spacer {
  flex: 1;
}
.dim {
  color: #8b949e;
  font-size: 13px;
}
.bad {
  color: #f85149;
  font-size: 13px;
}
ul {
  margin: 0 0 8px;
  padding: 0;
  list-style: none;
}
li {
  display: flex;
  gap: 6px;
  align-items: center;
  padding: 4px 0;
  border-bottom: 1px solid #21262d;
}
li .name {
  flex: 1;
}
li.none {
  border: none;
}
#block-editor {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
#block-editor-text {
  min-height: 320px;
  padding: 8px;
  background: #0d1117;
  color: #c9d1d9;
  border: 1px solid #30363d;
  border-radius: 6px;
  font: 13px/1.45 ui-monospace, monospace;
  resize: vertical;
  tab-size: 2;
}
</style>
