<script setup lang="ts">
// A divider between two panes (WAI-ARIA's window splitter): dragged to
// size the pane it belongs to; from the keyboard, the arrows move it
// 16 pixels, Home and End to its least and most; Enter or a double
// click folds the pane away and brings it back.
import { computed } from "vue";

const props = defineProps<{
  /// The size of the pane, in CSS pixels.
  size: number;
  least: number;
  most: number;
  /// "x" sizes a width, "y" a height.
  axis: "x" | "y";
  /// Which way of the pointer makes the pane bigger: 1 right or down,
  /// -1 left or up.
  grow: 1 | -1;
  /// What the pane is, for screen readers and the tooltip.
  label: string;
  /// Whether the pane is folded away.
  folded?: boolean;
}>();
const emit = defineEmits<{ size: [size: number]; fold: [folded: boolean]; done: [] }>();

const STEP = 16;
const clamp = (size: number) => Math.round(Math.min(props.most, Math.max(props.least, size)));
const orientation = computed(() => (props.axis === "x" ? "vertical" : "horizontal"));

let from: { at: number; size: number } | null = null;
function down(event: PointerEvent) {
  if (event.button !== 0) return;
  (event.target as Element).setPointerCapture(event.pointerId);
  from = { at: props.axis === "x" ? event.clientX : event.clientY, size: props.size };
}
function move(event: PointerEvent) {
  if (!from || props.folded) return;
  const now = props.axis === "x" ? event.clientX : event.clientY;
  emit("size", clamp(from.size + (now - from.at) * props.grow));
}
function up() {
  if (!from) return;
  from = null;
  emit("done");
}
function key(event: KeyboardEvent) {
  const bigger = props.axis === "x" ? (props.grow === 1 ? "ArrowRight" : "ArrowLeft") : props.grow === 1 ? "ArrowDown" : "ArrowUp";
  const smaller = props.axis === "x" ? (props.grow === 1 ? "ArrowLeft" : "ArrowRight") : props.grow === 1 ? "ArrowUp" : "ArrowDown";
  let next: number | null = null;
  if (event.key === bigger) next = props.size + STEP;
  else if (event.key === smaller) next = props.size - STEP;
  else if (event.key === "Home") next = props.least;
  else if (event.key === "End") next = props.most;
  else if (event.key === "Enter") {
    event.preventDefault();
    emit("fold", !props.folded);
    return;
  } else return;
  event.preventDefault();
  if (props.folded) emit("fold", false);
  emit("size", clamp(next));
  emit("done");
}
</script>

<template>
  <div
    class="splitter"
    :class="[axis, { folded }]"
    role="separator"
    tabindex="0"
    :aria-orientation="orientation"
    :aria-valuenow="folded ? least : size"
    :aria-valuemin="least"
    :aria-valuemax="most"
    :aria-label="label"
    :title="`Drag to size the ${label}, or the arrow keys; a double click or Enter ${folded ? 'brings it back' : 'folds it away'}`"
    :data-size="size"
    :data-folded="folded ? 'yes' : 'no'"
    @pointerdown="down"
    @pointermove="move"
    @pointerup="up"
    @pointercancel="up"
    @dblclick="emit('fold', !folded)"
    @keydown="key"
  />
</template>

<style scoped>
.splitter {
  position: relative;
  z-index: 3;
  flex: none;
  touch-action: none;
}
.splitter.x {
  width: 6px;
  margin: 0 -3px;
  cursor: ew-resize;
}
.splitter.y {
  height: 6px;
  margin: -3px 0;
  cursor: ns-resize;
}
.splitter:hover,
.splitter:focus-visible {
  background: #1f6feb55;
}
/* Folded: a strip that is seen, to bring the pane back. */
.splitter.x.folded {
  width: 8px;
  margin: 0;
  background: #161b22;
  border-left: 1px solid #26303a;
  border-right: 1px solid #26303a;
  cursor: pointer;
}
</style>
