<script setup lang="ts">
// Breakpoints: conditions on a signal that stop a run, at any speed,
// on the cycle they come true. Kept here, on the page, and given to the
// simulator again whenever it starts afresh (`generation`).

import { ref, watch } from "vue";
import type { BreakHit, Breakpoint, Simulator } from "./sim";

const props = defineProps<{
  simulator: Simulator | null;
  /// Counts the simulator's starts: the breakpoints are given to each.
  generation: number;
  /// The breakpoint that last stopped a run.
  hit: BreakHit | null;
}>();

/// What the page keeps of each: enough to give it again, and to put
/// back when the page is opened again.
const kept = defineModel<{ signal: string; condition: string; enabled: boolean }[]>("kept", { default: () => [] });
const shown = ref<Breakpoint[]>([]);
const names = ref<[string, number][]>([]);
const signal = ref("");
const condition = ref("");
const problem = ref("");

const CONDITIONS = ["== 0x", "!= 0", "> ", "< ", "changes", "rises", "falls", "unknown"];

async function refresh() {
  if (!props.simulator) return;
  shown.value = await props.simulator.breaks();
}

/// The simulator started afresh: its signals, and every breakpoint kept,
/// given to it again.
watch(
  () => props.generation,
  async () => {
    const simulator = props.simulator;
    if (!simulator) return;
    names.value = await simulator.signalNames();
    const there = await simulator.breaks();
    for (const one of kept.value) {
      // Given already, as when this panel comes back to a simulator
      // that has them.
      if (there.some((each) => each.signal === one.signal && each.condition === one.condition)) continue;
      try {
        const list = await simulator.breakAdd(one.signal, one.condition);
        const added = list.at(-1);
        if (added && !one.enabled) await simulator.breakEnable(added.id, false);
      } catch {
        // A signal the circuit no longer has: kept, shown as gone.
      }
    }
    await refresh();
  },
  { immediate: true },
);
watch(() => props.hit, refresh);

async function add() {
  const simulator = props.simulator;
  if (!simulator) return;
  problem.value = "";
  try {
    shown.value = await simulator.breakAdd(signal.value.trim(), condition.value.trim());
    kept.value = [...kept.value, { signal: signal.value.trim(), condition: condition.value.trim(), enabled: true }];
    condition.value = "";
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
  }
}

async function remove(one: Breakpoint) {
  if (!props.simulator) return;
  shown.value = await props.simulator.breakRemove(one.id);
  kept.value = kept.value.filter((each) => each.signal !== one.signal || each.condition !== one.condition);
}

async function enable(one: Breakpoint, on: boolean) {
  if (!props.simulator) return;
  shown.value = await props.simulator.breakEnable(one.id, on);
  kept.value = kept.value.map((each) => (each.signal === one.signal && each.condition === one.condition ? { ...each, enabled: on } : each));
}

const hex = (time: number) => Math.round(time).toString(16).toUpperCase();
</script>

<template>
  <div id="sim-breaks" :data-count="shown.length">
    <p v-if="hit" id="sim-break-hit" :data-id="hit.id">
      Stopped at time {{ hex(hit.time) }}: <b>{{ hit.signal }} {{ hit.condition }}</b>, {{ hit.signal }} = {{ hit.value }}
    </p>
    <ul id="sim-break-list">
      <li v-for="one in shown" :key="one.id" :data-id="one.id" :class="{ off: !one.enabled, last: hit?.id === one.id }">
        <input type="checkbox" :checked="one.enabled" title="On: a run stops when it comes true" @change="enable(one, ($event.target as HTMLInputElement).checked)" />
        <code>{{ one.signal }} {{ one.condition }}</code>
        <span class="hits" title="How often it has stopped a run">{{ one.hits }}×</span>
        <button type="button" class="link" title="Take this breakpoint away" @click="remove(one)">remove</button>
      </li>
      <li v-if="shown.length === 0" class="none">No breakpoints: a run goes on until paused.</li>
    </ul>
    <form id="sim-break-add" @submit.prevent="add">
      <input id="sim-break-signal" v-model="signal" list="sim-break-names" placeholder="signal, as cpu.pc" spellcheck="false" autocomplete="off" />
      <datalist id="sim-break-names">
        <option v-for="[name, width] in names" :key="name" :value="name">{{ width }} bits</option>
      </datalist>
      <input id="sim-break-condition" v-model="condition" list="sim-break-conditions" placeholder="== 0x100, != 0, > 9, changes, rises" spellcheck="false" autocomplete="off" />
      <datalist id="sim-break-conditions">
        <option v-for="each in CONDITIONS" :key="each" :value="each" />
      </datalist>
      <button id="sim-break-new" type="submit" :disabled="!signal.trim() || !condition.trim()">Add</button>
      <span v-if="problem" id="sim-break-problem" class="bad">{{ problem }}</span>
    </form>
  </div>
</template>

<style scoped>
#sim-breaks {
  flex: none;
  padding: 0.35rem 0.75rem;
  border-top: 1px solid #26303a;
  background: #0f1318;
  font-size: 0.85rem;
}
#sim-break-hit {
  margin: 0 0 0.3rem;
  color: #d29922;
}
#sim-break-list {
  list-style: none;
  margin: 0 0 0.3rem;
  padding: 0;
  max-height: 8rem;
  overflow: auto;
}
#sim-break-list li {
  display: flex;
  align-items: center;
  gap: 0.5rem;
}
#sim-break-list li.off code {
  opacity: 0.5;
}
#sim-break-list li.last code {
  color: #d29922;
}
#sim-break-list .hits,
#sim-break-list .none {
  color: #8b949e;
}
#sim-break-add {
  display: flex;
  gap: 0.4rem;
  align-items: center;
  flex-wrap: wrap;
}
#sim-break-signal {
  width: 16rem;
}
#sim-break-condition {
  width: 13rem;
}
.bad {
  color: #f85149;
}
.link {
  background: none;
  border: none;
  color: #58a6ff;
  cursor: pointer;
  padding: 0;
}
</style>
