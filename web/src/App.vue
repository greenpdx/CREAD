<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

import { Sheet, version } from "../pkg/creda_web.js";

const canvas = ref<HTMLCanvasElement | null>(null);
const drawn = ref(false);
const zoom = ref(0);
const origin = ref<[number, number]>([0, 0]);
const items = ref(0);

// The sheet is Rust's. The page tells it what the pointer did and asks
// it to draw, at most once a frame.
let sheet: Sheet | null = null;
let frame = 0;
let observer: ResizeObserver | null = null;
let dragging: { x: number; y: number } | null = null;

function paint() {
  frame = 0;
  const context = canvas.value?.getContext("2d");
  if (!sheet || !context) {
    return;
  }
  items.value = sheet.draw(context, window.devicePixelRatio);
  zoom.value = sheet.zoom();
  origin.value = [sheet.origin_x(), sheet.origin_y()];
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
    sheet = Sheet.sample(width, height);
  }
  repaint();
}

function wheel(event: WheelEvent) {
  // A notch of a wheel is about 100; a trackpad sends many small ones.
  sheet?.zoom_at(event.offsetX, event.offsetY, Math.exp(-event.deltaY * 0.002));
  repaint();
}

function down(event: PointerEvent) {
  dragging = { x: event.clientX, y: event.clientY };
  (event.target as Element).setPointerCapture(event.pointerId);
}

function move(event: PointerEvent) {
  if (!dragging) {
    return;
  }
  sheet?.pan(event.clientX - dragging.x, event.clientY - dragging.y);
  dragging = { x: event.clientX, y: event.clientY };
  repaint();
}

function up() {
  dragging = null;
}

function fit() {
  sheet?.fit();
  repaint();
}

function key(event: KeyboardEvent) {
  if (event.key === "f" && !event.ctrlKey && !event.metaKey && !event.altKey) {
    fit();
  }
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
    <span class="spacer" />
    <span id="status">{{ Math.round((zoom / 16) * 100) }}% · {{ items }} items</span>
    <button id="fit" type="button" title="Show everything (F)" @click="fit">Fit</button>
  </header>
  <main>
    <canvas
      id="schematic"
      ref="canvas"
      :class="{ dragging: dragging !== null }"
      :data-drawn="drawn"
      :data-zoom="zoom"
      :data-origin-x="origin[0]"
      :data-origin-y="origin[1]"
      :data-items="items"
      @wheel.prevent="wheel"
      @pointerdown="down"
      @pointermove="move"
      @pointerup="up"
      @pointercancel="up"
    />
  </main>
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
  cursor: grab;
  touch-action: none;
}
canvas.dragging {
  cursor: grabbing;
}
</style>
