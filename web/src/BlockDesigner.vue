<script setup lang="ts">
// The block designer: a Verilog block as the sheet draws it, its inputs
// down the left and its outputs down the right, each with its width. A
// pin picked is moved up or down its side, or to the other side, by the
// buttons or the arrow keys; each move is a step of the project, undone
// as any other. The Verilog is not changed: where the pins go is kept in
// the block's netlist file. Place puts the block on the sheet.
import { computed, onMounted, ref, watch } from "vue";
import type { Project } from "../pkg/creda_web.js";

interface Pin {
  name: string;
  dir: "in" | "out" | "inout";
  width: string;
  side: "left" | "right";
}

interface Block {
  name: string;
  note: string;
  stale: boolean;
  pins: Pin[];
}

const props = defineProps<{
  /// The project on screen.
  get: () => Project | null;
  /// The block's name.
  name: string;
  /// Changes when the project does: the block is read again.
  version: number | undefined;
}>();
const emit = defineEmits<{
  changed: [];
  place: [name: string];
  close: [];
  problem: [text: string];
}>();

const block = ref<Block | null>(null);
const picked = ref<string | null>(null);
const root = ref<HTMLElement | null>(null);

function read() {
  const project = props.get();
  try {
    block.value = project ? (JSON.parse(project.block(props.name)) as Block) : null;
  } catch {
    // Gone, as by an undo of its import: nothing left to design.
    block.value = null;
    emit("close");
    return;
  }
  if (picked.value && !block.value?.pins.some((pin) => pin.name === picked.value)) {
    picked.value = null;
  }
}

onMounted(() => {
  read();
  root.value?.focus();
});
watch(() => [props.version, props.name], read);

const left = computed(() => block.value?.pins.filter((pin) => pin.side === "left") ?? []);
const right = computed(() => block.value?.pins.filter((pin) => pin.side === "right") ?? []);

// The drawing: a box as tall as its busier side, a pin a row apart, and
// as wide as its longest name on the left and on the right need, side
// by side, with room between; never narrower than its title.
const ROW = 28;
const LEAD = 36;
/// The width of a character of the drawing's monospace type, at 13px.
const CHAR = 8;
/// Room outside the pins' leads, for the side words of an inout.
const OUTSIDE = 64;
const shown = (pin: Pin) => (pin.width === "1" ? pin.name : `${pin.name}[${pin.width}]`);
const longest = (pins: Pin[]) => Math.max(0, ...pins.map((pin) => shown(pin).length));
const rows = computed(() => Math.max(left.value.length, right.value.length, 1) + 1);
const height = computed(() => rows.value * ROW);
const pinY = (index: number) => 40 + (index + 1) * ROW;
const BOX = computed(() => Math.max(160, (longest(left.value) + longest(right.value)) * CHAR + 48, (block.value?.name.length ?? 0) * 9 + 32));
/// Where the box starts and the drawing's whole width.
const boxX = OUTSIDE + LEAD;
const across = computed(() => BOX.value + 2 * (OUTSIDE + LEAD));

/// The pins in their new order and sides, sent; refused, said.
function arrange(pins: Pin[]) {
  const project = props.get();
  if (!project || !block.value) {
    return;
  }
  try {
    const left = project.arrange_block(props.name, JSON.stringify(pins.map((pin) => ({ name: pin.name, side: pin.side }))));
    if (left) {
      emit("problem", left);
    }
  } catch (error) {
    emit("problem", error instanceof Error ? error.message : String(error));
  }
  emit("changed");
  read();
}

/// The picked pin up (-1) or down (1) its side: past the next pin on it.
function move(by: -1 | 1) {
  const pins = block.value?.pins.slice();
  const at = pins?.findIndex((pin) => pin.name === picked.value) ?? -1;
  if (!pins || at < 0) {
    return;
  }
  const side = pins[at].side;
  let other = at + by;
  while (other >= 0 && other < pins.length && pins[other].side !== side) {
    other += by;
  }
  if (other < 0 || other >= pins.length) {
    return;
  }
  [pins[at], pins[other]] = [pins[other], pins[at]];
  arrange(pins);
}

/// The picked pin to a side: last on it.
function toSide(side: "left" | "right") {
  const pins = block.value?.pins.slice();
  const at = pins?.findIndex((pin) => pin.name === picked.value) ?? -1;
  if (!pins || at < 0 || pins[at].side === side) {
    return;
  }
  const [pin] = pins.splice(at, 1);
  pins.push({ ...pin, side });
  arrange(pins);
}

function key(event: KeyboardEvent) {
  const act: Record<string, () => void> = {
    ArrowUp: () => move(-1),
    ArrowDown: () => move(1),
    ArrowLeft: () => toSide("left"),
    ArrowRight: () => toSide("right"),
    Escape: () => emit("close"),
  };
  if (act[event.key]) {
    event.preventDefault();
    event.stopPropagation();
    act[event.key]();
  }
}

const pickedPin = computed(() => block.value?.pins.find((pin) => pin.name === picked.value) ?? null);
</script>

<template>
  <section v-if="block" id="block-designer" ref="root" tabindex="-1" :data-block="block.name" :data-picked="picked ?? ''" @keydown="key">
    <header>
      <h2>Block <code>{{ block.name }}</code></h2>
      <span class="spacer" />
      <button id="block-place" type="button" title="Put the block on the sheet: the next click places it" @click="emit('place', block.name)">Place on the sheet</button>
      <button id="block-close" type="button" title="Back to the sheet; the block stays in the palette" @click="emit('close')">Done</button>
    </header>
    <p class="dim">{{ block.note }}. Pick a pin, then move it with the buttons or the arrow keys: up and down its side, or to the other side. The Verilog is not changed.</p>
    <p v-if="block.stale" class="bad">Its Verilog was changed after it was imported: import it again.</p>
    <svg :viewBox="`0 0 ${across} ${height + 60}`" :style="{ maxWidth: `${across}px`, maxHeight: `${height + 60}px` }" role="img" :aria-label="`The block ${block.name}`">
      <rect class="body" :x="boxX" y="40" :width="BOX" :height="height" rx="4" />
      <text class="title" :x="boxX + BOX / 2" y="30" text-anchor="middle">{{ block.name }}</text>
      <g v-for="(pin, index) in left" :key="pin.name" class="pin" data-side="left" :data-pin="pin.name" :class="{ picked: pin.name === picked }" @click="picked = pin.name">
        <line :x1="OUTSIDE" :y1="pinY(index)" :x2="boxX" :y2="pinY(index)" />
        <rect class="hit" x="0" :y="pinY(index) - ROW / 2" :width="boxX + BOX / 2" :height="ROW" />
        <text :x="OUTSIDE - 6" :y="pinY(index) + 4" text-anchor="end">{{ pin.dir === "in" ? "" : pin.dir }}</text>
        <text :x="boxX + 6" :y="pinY(index) + 4">{{ shown(pin) }}</text>
      </g>
      <g v-for="(pin, index) in right" :key="pin.name" class="pin" data-side="right" :data-pin="pin.name" :class="{ picked: pin.name === picked }" @click="picked = pin.name">
        <line :x1="boxX + BOX" :y1="pinY(index)" :x2="boxX + BOX + LEAD" :y2="pinY(index)" />
        <rect class="hit" :x="boxX + BOX / 2" :y="pinY(index) - ROW / 2" :width="BOX / 2 + LEAD + OUTSIDE" :height="ROW" />
        <text :x="boxX + BOX - 6" :y="pinY(index) + 4" text-anchor="end">{{ shown(pin) }}</text>
        <text :x="boxX + BOX + LEAD + 6" :y="pinY(index) + 4">{{ pin.dir === "out" ? "" : pin.dir }}</text>
      </g>
    </svg>
    <div class="moves">
      <span v-if="pickedPin" id="block-picked">{{ shown(pickedPin) }}, an {{ pickedPin.dir === "in" ? "input" : pickedPin.dir === "out" ? "output" : "inout" }}:</span>
      <span v-else class="dim">No pin picked.</span>
      <button id="block-up" type="button" :disabled="!pickedPin" title="Up its side (↑)" @click="move(-1)">Up</button>
      <button id="block-down" type="button" :disabled="!pickedPin" title="Down its side (↓)" @click="move(1)">Down</button>
      <button id="block-left" type="button" :disabled="!pickedPin || pickedPin.side === 'left'" title="To the left side (←)" @click="toSide('left')">To the left</button>
      <button id="block-right" type="button" :disabled="!pickedPin || pickedPin.side === 'right'" title="To the right side (→)" @click="toSide('right')">To the right</button>
    </div>
  </section>
</template>

<style scoped>
#block-designer {
  position: fixed;
  z-index: 30;
  top: 64px;
  left: 50%;
  transform: translateX(-50%);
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
header {
  display: flex;
  gap: 8px;
  align-items: center;
}
h2 {
  margin: 0;
  font-size: 15px;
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
svg {
  display: block;
  width: 100%;
  margin: 8px auto;
  font: 13px ui-monospace, monospace;
}
.body {
  fill: #0d1117;
  stroke: #8b949e;
  stroke-width: 1.5;
}
.title {
  fill: #c9d1d9;
  font-weight: 600;
}
.pin line {
  stroke: #8b949e;
  stroke-width: 2;
}
.pin text {
  fill: #c9d1d9;
}
.pin .hit {
  fill: transparent;
  cursor: pointer;
}
.pin.picked line {
  stroke: #58a6ff;
  stroke-width: 3;
}
.pin.picked text {
  fill: #58a6ff;
  font-weight: 600;
}
.moves {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  font-size: 13px;
}
</style>
