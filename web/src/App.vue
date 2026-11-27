<script setup lang="ts">
import { onMounted, ref } from "vue";

import { draw_test_pattern, version } from "../pkg/creda_web.js";

const canvas = ref<HTMLCanvasElement | null>(null);
const drawn = ref(false);

onMounted(() => {
  const element = canvas.value;
  const context = element?.getContext("2d");
  if (!element || !context) {
    return;
  }
  draw_test_pattern(context, element.width, element.height);
  drawn.value = true;
});
</script>

<template>
  <header>
    <h1>CReda</h1>
    <span id="version">{{ version() }}</span>
  </header>
  <main>
    <canvas ref="canvas" id="schematic" width="640" height="400" :data-drawn="drawn" />
  </main>
</template>

<style>
body {
  margin: 0;
  background: #0b0e11;
  color: #e6edf3;
  font-family: system-ui, sans-serif;
}
header {
  display: flex;
  align-items: baseline;
  gap: 0.75rem;
  padding: 0.5rem 1rem;
}
h1 {
  margin: 0;
  font-size: 1.1rem;
}
#version {
  color: #8b949e;
  font-size: 0.85rem;
}
main {
  padding: 0 1rem 1rem;
}
canvas {
  display: block;
  border: 1px solid #26303a;
}
</style>
