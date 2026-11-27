<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

import { Sheet, blocks, version } from "../pkg/creda_web.js";

interface Status {
  tool: string;
  selection: string[];
  hover: string | null;
  message: string | null;
  wiring: boolean;
  canUndo: boolean;
  canRedo: boolean;
  instances: number;
  wires: number;
  nets: number;
}

const palette = blocks().split(",");
const canvas = ref<HTMLCanvasElement | null>(null);
const drawn = ref(false);
const zoom = ref(0);
const origin = ref<[number, number]>([0, 0]);
const items = ref(0);
const status = ref<Status | null>(null);
const hint = computed(() => {
  const now = status.value;
  if (!now) {
    return "";
  }
  if (now.message) {
    return now.message;
  }
  if (now.wiring) {
    return now.hover ? `connect to ${now.hover}` : "press for a corner, on a pin to connect, Enter to end here";
  }
  if (now.tool === "wire") {
    return now.hover ? `start at ${now.hover}` : "press on a pin or a wire to start";
  }
  if (now.tool !== "select") {
    return `press to place ${now.tool}; R turns it`;
  }
  if (now.selection.length === 1 && now.selection[0].startsWith("w_")) {
    return "drag a segment to move it; B at the pointer adds a point, or on a bend removes it; Delete removes the wire";
  }
  return now.selection.length > 0 ? `${now.selection.length} selected: drag to move, R turns, Delete removes` : "";
});

// The sheet is Rust's. The page tells it what the pointer and keys did
// and asks it to draw, at most once a frame.
let sheet: Sheet | null = null;
let frame = 0;
let observer: ResizeObserver | null = null;

function paint() {
  frame = 0;
  const context = canvas.value?.getContext("2d");
  if (!sheet || !context) {
    return;
  }
  items.value = sheet.draw(context, window.devicePixelRatio);
  zoom.value = sheet.zoom();
  origin.value = [sheet.origin_x(), sheet.origin_y()];
  status.value = JSON.parse(sheet.status()) as Status;
  drawn.value = true;
}

function repaint() {
  if (frame === 0) {
    frame = requestAnimationFrame(paint);
  }
}

function resize() {
  const element = canvas.value;
  if (!element) {
    return;
  }
  const { clientWidth: width, clientHeight: height } = element;
  if (width === 0 || height === 0) {
    return;
  }
  element.width = Math.round(width * window.devicePixelRatio);
  element.height = Math.round(height * window.devicePixelRatio);
  if (sheet) {
    sheet.resize(width, height);
  } else {
    sheet = Sheet.sample(width, height, Date.now());
  }
  repaint();
}

function wheel(event: WheelEvent) {
  // A notch of a wheel is about 100; a trackpad sends many small ones.
  sheet?.wheel(event.offsetX, event.offsetY, Math.exp(-event.deltaY * 0.002));
  repaint();
}

function down(event: PointerEvent) {
  (event.target as Element).setPointerCapture(event.pointerId);
  sheet?.pointer_down(event.offsetX, event.offsetY, event.button, event.shiftKey);
  repaint();
}

function move(event: PointerEvent) {
  sheet?.pointer_move(event.offsetX, event.offsetY);
  repaint();
}

function up(event: PointerEvent) {
  sheet?.pointer_up(event.offsetX, event.offsetY);
  repaint();
}

function key(event: KeyboardEvent) {
  if (event.target instanceof HTMLInputElement || event.altKey) {
    return;
  }
  if (sheet?.key(event.key, event.ctrlKey || event.metaKey, event.shiftKey)) {
    event.preventDefault();
    repaint();
  }
}

function tool(name: string) {
  sheet?.set_tool(name);
  repaint();
}

function act(what: "undo" | "redo" | "fit") {
  sheet?.[what]();
  repaint();
}

onMounted(() => {
  observer = new ResizeObserver(resize);
  if (canvas.value) {
    observer.observe(canvas.value);
  }
  window.addEventListener("keydown", key);
  resize();
});

onBeforeUnmount(() => {
  observer?.disconnect();
  window.removeEventListener("keydown", key);
  cancelAnimationFrame(frame);
  sheet?.free();
  sheet = null;
});
</script>

<template>
  <header>
    <h1>CReda</h1>
    <span id="version">{{ version() }}</span>
    <nav id="tools">
      <button type="button" data-tool="select" :class="{ on: status?.tool === 'select' }" title="Select and move (S)" @click="tool('select')">Select</button>
      <button type="button" data-tool="wire" :class="{ on: status?.tool === 'wire' }" title="Draw a wire (W)" @click="tool('wire')">Wire</button>
      <span class="gap" />
      <button v-for="block in palette" :key="block" type="button" :data-tool="block" :class="{ on: status?.tool === block }" :title="`Place ${block}`" @click="tool(block)">
        {{ block }}
      </button>
    </nav>
    <span class="spacer" />
    <button id="undo" type="button" title="Undo (Ctrl+Z)" :disabled="!status?.canUndo" @click="act('undo')">Undo</button>
    <button id="redo" type="button" title="Redo (Ctrl+Shift+Z)" :disabled="!status?.canRedo" @click="act('redo')">Redo</button>
    <button id="fit" type="button" title="Show everything (F)" @click="act('fit')">Fit</button>
  </header>
  <main>
    <canvas
      id="schematic"
      ref="canvas"
      :class="status?.tool === 'select' ? 'select' : 'draw'"
      :data-drawn="drawn"
      :data-zoom="zoom"
      :data-origin-x="origin[0]"
      :data-origin-y="origin[1]"
      :data-items="items"
      :data-status="JSON.stringify(status)"
      @wheel.prevent="wheel"
      @pointerdown="down"
      @pointermove="move"
      @pointerup="up"
      @pointercancel="up"
      @contextmenu.prevent
    />
  </main>
  <footer>
    <span id="hint" :class="{ refused: status?.message }">{{ hint }}</span>
    <span class="spacer" />
    <span id="status">{{ status?.instances }} instances · {{ status?.wires }} wires · {{ Math.round((zoom / 16) * 100) }}% · {{ items }} items</span>
  </footer>
</template>

<style>
html,
body,
#app {
  height: 100%;
}
body {
  margin: 0;
  background: #0b0e11;
  color: #e6edf3;
  font-family: system-ui, sans-serif;
  overflow: hidden;
}
#app {
  display: flex;
  flex-direction: column;
}
/* A whole number of pixels tall, so that the canvas below is too, and
   the browser does not stretch what is drawn on it. */
header {
  display: flex;
  align-items: center;
  gap: 0.75rem;
  box-sizing: border-box;
  height: 40px;
  padding: 0 1rem;
  border-bottom: 1px solid #26303a;
}
h1 {
  margin: 0;
  font-size: 1.1rem;
}
#version,
#status {
  color: #8b949e;
  font-size: 0.85rem;
}
#status {
  font-variant-numeric: tabular-nums;
}
.spacer {
  flex: 1;
}
button {
  background: #18212b;
  color: inherit;
  border: 1px solid #26303a;
  border-radius: 4px;
  padding: 0.15rem 0.6rem;
  font: inherit;
  font-size: 0.85rem;
  cursor: pointer;
}
button:hover {
  border-color: #6e7f91;
}
main {
  flex: 1;
  min-height: 0;
}
canvas {
  display: block;
  width: 100%;
  height: 100%;
  touch-action: none;
}
canvas.draw {
  cursor: crosshair;
}
#tools {
  display: flex;
  gap: 0.25rem;
  margin-left: 1rem;
  overflow: hidden;
}
#tools .gap {
  width: 0.5rem;
}
button.on {
  border-color: #f0b72f;
  color: #f0b72f;
}
button:disabled {
  opacity: 0.4;
  cursor: default;
}
footer {
  display: flex;
  align-items: center;
  box-sizing: border-box;
  height: 28px;
  padding: 0 1rem;
  border-top: 1px solid #26303a;
  font-size: 0.85rem;
  color: #8b949e;
}
#hint.refused {
  color: #f85149;
}
</style>
