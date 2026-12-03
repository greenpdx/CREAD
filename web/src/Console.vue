<script setup lang="ts">
// A serial console on the simulation, in a window over the sheet: what
// the design sends on a one bit output, read as a UART's bytes (8 data
// bits, no parity, one stop bit), and lines typed here sent to a one bit
// input the same way. A bit is so many cycles of the fastest clock. The
// lines and the bit are remembered for the project in this browser.
import { computed, nextTick, onMounted, ref, watch } from "vue";
import type { SimState } from "./sim";

export interface ConsoleSetting {
  tx: string;
  rx: string;
  cycles: number;
}

const props = defineProps<{
  sim: SimState;
  /// What the worker has of the console now: none if it has none.
  attached: { tx: string | null; rx: string | null; cycles: number; length: number; queued: number; broken: number } | null;
  /// Everything read so far.
  text: string;
  /// The project's name, to remember its setting by.
  project: string;
}>();
const emit = defineEmits<{
  close: [];
  attach: [setting: ConsoleSetting];
  detach: [];
  send: [text: string];
  clear: [];
}>();

const KEY = (project: string) => `creda-console:${project}`;
function remembered(): ConsoleSetting | null {
  try {
    const text = localStorage.getItem(KEY(props.project));
    return text ? (JSON.parse(text) as ConsoleSetting) : null;
  } catch {
    return null;
  }
}

// The one bit outputs and inputs of the top module; a clock is no line.
const outs = computed(() => props.sim.outputs.filter((port) => port.width === 1).map((port) => port.name));
const ins = computed(() => props.sim.inputs.filter((port) => port.width === 1 && port.clock === null).map((port) => port.name));

/// A line's name guessed from what it is called: TX out, RX in.
const guess = (names: string[], like: RegExp) => names.find((name) => like.test(name)) ?? "";
const saved = remembered();
const tx = ref(saved?.tx ?? guess(outs.value, /tx/i));
const rx = ref(saved?.rx ?? guess(ins.value, /rx/i));
const cycles = ref(saved?.cycles ?? 0);
/// What Enter adds to a line.
const ENDINGS = [
  { name: "LF", text: "\n" },
  { name: "CR", text: "\r" },
  { name: "CR LF", text: "\r\n" },
];
const ending = ref("\n");
const typed = ref("");
const screen = ref<HTMLElement | null>(null);
const field = ref<HTMLInputElement | null>(null);

const ready = computed(() => (tx.value !== "" || rx.value !== "") && cycles.value >= 1);

function attach() {
  if (!ready.value) {
    return;
  }
  const setting = { tx: tx.value, rx: rx.value, cycles: Math.floor(cycles.value) };
  try {
    localStorage.setItem(KEY(props.project), JSON.stringify(setting));
  } catch {
    // Not remembered; it holds for now.
  }
  emit("attach", setting);
  void nextTick(() => field.value?.focus());
}

function send() {
  if (!props.attached?.rx) {
    return;
  }
  emit("send", typed.value + ending.value);
  typed.value = "";
}

// The newest of it in view as it comes.
watch(
  () => props.text.length,
  async () => {
    const element = screen.value;
    if (!element) {
      return;
    }
    const atEnd = element.scrollHeight - element.scrollTop - element.clientHeight < 24;
    await nextTick();
    if (atEnd) {
      element.scrollTop = element.scrollHeight;
    }
  },
);

onMounted(() => {
  // Attached again as it was, if it was set for this project.
  if (!props.attached && saved && ready.value) {
    attach();
  }
});
</script>

<template>
  <section id="console" :data-attached="attached ? 'yes' : 'no'" :data-length="attached?.length ?? 0" :data-queued="attached?.queued ?? 0" @keydown.escape.stop.prevent="emit('close')">
    <header>
      <h2>Console</h2>
      <label title="The design's line out: a one bit output, read as a UART's bytes">
        TX
        <select id="console-tx" v-model="tx" :disabled="attached !== null">
          <option value="">none</option>
          <option v-for="name in outs" :key="name" :value="name">{{ name }}</option>
        </select>
      </label>
      <label title="The design's line in: a one bit input, given what is typed here, idle high">
        RX
        <select id="console-rx" v-model="rx" :disabled="attached !== null">
          <option value="">none</option>
          <option v-for="name in ins" :key="name" :value="name">{{ name }}</option>
        </select>
      </label>
      <label title="How many cycles of the fastest clock a bit is: the clock's frequency over the baud rate">
        cycles a bit
        <input id="console-cycles" v-model.number="cycles" type="number" min="1" :disabled="attached !== null" />
      </label>
      <button v-if="!attached" id="console-attach" type="button" :disabled="!ready || sim.cycle === null" :title="sim.cycle === null ? 'Make an input a clock first' : 'Read the line out and drive the line in from now'" @click="attach">Attach</button>
      <button v-else id="console-detach" type="button" title="Stop reading and driving the lines" @click="emit('detach')">Detach</button>
      <span class="spacer" />
      <button id="console-clear" type="button" title="Clear what is shown" @click="emit('clear')">Clear</button>
      <button id="console-close" type="button" title="Close the console; it stays attached (Escape)" @click="emit('close')">Close</button>
    </header>
    <p class="dim">
      8 data bits, no parity, one stop bit. Run the simulation to see what comes.
      <template v-if="attached && attached.broken > 0"> <span class="bad">{{ attached.broken }} bytes with no stop bit: is the bit right?</span></template>
    </p>
    <pre id="console-text" ref="screen">{{ text }}</pre>
    <form id="console-line" @submit.prevent="send">
      <input id="console-input" ref="field" v-model="typed" :disabled="!attached?.rx" spellcheck="false" autocomplete="off" :placeholder="attached?.rx ? `typed here goes to ${attached.rx}, Enter sends` : 'attach an RX line to type'" />
      <select id="console-ending" v-model="ending" title="What Enter adds">
        <option v-for="each in ENDINGS" :key="each.name" :value="each.text">{{ each.name }}</option>
      </select>
      <button id="console-send" type="submit" :disabled="!attached?.rx">Send</button>
      <span v-if="attached && attached.queued > 0" class="dim">{{ attached.queued }} to send</span>
    </form>
  </section>
</template>

<style scoped>
#console {
  position: fixed;
  z-index: 30;
  right: 16px;
  bottom: 16px;
  display: flex;
  flex-direction: column;
  width: min(640px, calc(100vw - 32px));
  height: min(420px, calc(100vh - 96px));
  padding: 10px 12px 12px;
  background: #161b22;
  border: 1px solid #30363d;
  border-radius: 8px;
  box-shadow: 0 8px 24px rgb(0 0 0 / 40%);
  color: #c9d1d9;
}
header,
form {
  /* Their own height, wrapped or not, whatever the page's top bar sets
     for a header: the window's text takes the rest. */
  flex: none;
  height: auto;
  padding: 0;
  border: none;
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}
h2 {
  margin: 0 6px 0 0;
  font-size: 15px;
}
label {
  display: flex;
  gap: 4px;
  align-items: center;
  font-size: 13px;
}
#console-cycles {
  width: 6em;
}
.spacer {
  flex: 1;
}
.dim {
  flex: none;
  margin: 6px 0;
  color: #8b949e;
  font-size: 13px;
}
.bad {
  color: #f85149;
}
pre {
  flex: 1;
  margin: 0 0 8px;
  padding: 8px;
  overflow: auto;
  background: #0d1117;
  border: 1px solid #30363d;
  border-radius: 6px;
  font: 13px/1.4 ui-monospace, monospace;
  white-space: pre-wrap;
  word-break: break-all;
}
#console-input {
  flex: 1;
  min-width: 10em;
  font: 13px ui-monospace, monospace;
}
</style>
