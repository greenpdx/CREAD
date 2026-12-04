<script setup lang="ts">
// A built run on the FPGA, drawn: the part's tiles, the sites the design
// uses, and its nets' routes, as the agent reads them from the run's
// interchange files. Columns across and rows down, as Vivado's device view
// shows them; dragged to move, the wheel to zoom, as the GDS view. The
// layout is asked for once; the tiles, a block at a time, as the view
// moves and only once zoomed in enough to tell them apart.
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import type { AwsAgent, FpgaLayout, FpgaTile } from "./aws";
import Said from "./Said.vue";

const props = defineProps<{ agent: AwsAgent; run: string }>();

/// Tiles are asked for in blocks of this many rows and columns.
const BLOCK = 64;
/// Pixels a tile wants before tiles are asked for and drawn.
const TILES_FROM = 6;

const layout = shallowRef<FpgaLayout | null>(null);
const state = ref<"loading" | "shown" | "none">("loading");
const problem = ref("");
const canvas = ref<HTMLCanvasElement | null>(null);
const box = ref<HTMLDivElement | null>(null);

// Screen = (column - left) * scale, (row - top) * scale: in CSS pixels.
const camera = shallowRef({ left: 0, top: 0, scale: 1 });

// ---- the tiles, a block at a time ----

const blocks = new Map<string, FpgaTile[] | "asked">();
const tilesLoaded = ref(0);
const asking: string[] = [];
let fetching = false;
/// Closed: nothing more asked for.
let gone = false;
const blockKey = (row: number, column: number) => `${row},${column}`;

async function fetchBlocks() {
  if (fetching) return;
  fetching = true;
  try {
    while (asking.length && !gone) {
      const key = asking.shift()!;
      const [row, column] = key.split(",").map(Number);
      const grid = layout.value?.grid;
      if (!grid) break;
      try {
        const tiles = await props.agent.tiles(props.run, [row, Math.min(row + BLOCK - 1, grid.rows - 1)], [column, Math.min(column + BLOCK - 1, grid.columns - 1)]);
        blocks.set(key, tiles);
        tilesLoaded.value += tiles.length;
        paint();
      } catch (error) {
        blocks.delete(key);
        problem.value = error instanceof Error ? error.message : String(error);
        asking.length = 0;
      }
    }
  } finally {
    fetching = false;
  }
}

/// The view's rows and columns, both ends in, inside the part.
function inView(): [number, number, number, number] | null {
  const grid = layout.value?.grid;
  const element = canvas.value;
  if (!grid || !element) return null;
  const { left, top, scale } = camera.value;
  const first = (at: number) => Math.max(0, Math.floor(at));
  return [first(top), first(left), Math.min(grid.rows - 1, Math.floor(top + element.clientHeight / scale)), Math.min(grid.columns - 1, Math.floor(left + element.clientWidth / scale))];
}

function wantBlocks() {
  if (camera.value.scale < TILES_FROM) return;
  const view = inView();
  if (!view) return;
  const [r0, c0, r1, c1] = view;
  for (let row = Math.floor(r0 / BLOCK) * BLOCK; row <= r1; row += BLOCK) {
    for (let column = Math.floor(c0 / BLOCK) * BLOCK; column <= c1; column += BLOCK) {
      const key = blockKey(row, column);
      if (!blocks.has(key)) {
        blocks.set(key, "asked");
        asking.push(key);
      }
    }
  }
  void fetchBlocks();
}

// ---- what is drawn ----

/// A tile's colour, by its type: logic, interconnect, memory, DSP,
/// clocking and I/O, the dies' crossings, the rest.
function tileColour(kind: string): string {
  if (kind.startsWith("CLEM")) return "#1f4a35";
  if (kind.startsWith("CLEL")) return "#1d3b2a";
  if (kind === "INT") return "#262b33";
  if (kind.startsWith("INT_")) return "#2c313b";
  if (kind.startsWith("BRAM")) return "#3b2d5c";
  if (kind.startsWith("DSP")) return "#5c3b2d";
  if (kind.startsWith("LAG")) return "#4a4a2d";
  if (/^(CMT|CLK|RCLK|HDIO|HPIO|XIPHY|GT|PCIE|HBM|CFG|AMS|ILKN|CMAC|URAM)/.test(kind)) return "#2d4a5c";
  return "#1c2026";
}
/// A used site's colour, by its type.
function siteColour(kind: string): string {
  if (kind === "SLICEM") return "#56d364";
  if (kind === "SLICEL") return "#3fb950";
  if (kind.startsWith("BUFG")) return "#58a6ff";
  if (kind === "LAGUNA") return "#d29922";
  return "#a371f7";
}

const sitesAt = computed(() => {
  const at = new Map<string, FpgaLayout["sites"]>();
  for (const site of layout.value?.sites ?? []) {
    const key = blockKey(site.row, site.column);
    at.set(key, [...(at.get(key) ?? []), site]);
  }
  return at;
});
const nets = computed(() => [...(layout.value?.nets ?? [])].sort((a, b) => b.pips - a.pips));
const filter = ref("");
const shownNets = computed(() => {
  const wanted = filter.value.trim().toLowerCase();
  return (wanted ? nets.value.filter((net) => net.net.toLowerCase().includes(wanted)) : nets.value).slice(0, 300);
});
const selected = ref("");
const hovered = ref("");
const pointer = ref<{ x: number; y: number; row: number; column: number } | null>(null);

/// What is under the pointer: the sites used in its tile, the tile, a net.
const under = computed(() => {
  const at = pointer.value;
  // The blocks are not watched: what has come of them is.
  if (!at || tilesLoaded.value < 0) return null;
  const sites = sitesAt.value.get(blockKey(at.row, at.column)) ?? [];
  const block = blocks.get(blockKey(Math.floor(at.row / BLOCK) * BLOCK, Math.floor(at.column / BLOCK) * BLOCK));
  const tile = Array.isArray(block) ? block.find((each) => each[2] === at.row && each[3] === at.column) : undefined;
  return { sites, tile, net: hovered.value };
});

let frame = 0;
function paint() {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    draw();
  });
}

function draw() {
  const element = canvas.value;
  const now = layout.value;
  if (!element || !now) return;
  const ratio = window.devicePixelRatio || 1;
  const width = element.clientWidth;
  const height = element.clientHeight;
  if (element.width !== Math.round(width * ratio) || element.height !== Math.round(height * ratio)) {
    element.width = Math.round(width * ratio);
    element.height = Math.round(height * ratio);
  }
  const context = element.getContext("2d")!;
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.fillStyle = "#0b0e11";
  context.fillRect(0, 0, element.width, element.height);
  const { left, top, scale } = camera.value;
  // Rows and columns into the canvas's pixels.
  context.setTransform(ratio * scale, 0, 0, ratio * scale, -ratio * scale * left, -ratio * scale * top);
  const region = now.region;
  const inRegion = (row: number, column: number) => !!region && row >= region[0] && row <= region[2] && column >= region[1] && column <= region[3];
  // The part's outline.
  context.lineWidth = 1 / scale;
  context.strokeStyle = "#30363d";
  context.strokeRect(0, 0, now.grid.columns, now.grid.rows);
  // The tiles, zoomed in enough.
  if (scale >= TILES_FROM) {
    const gap = Math.min(0.08, 1 / scale);
    for (const block of blocks.values()) {
      if (!Array.isArray(block)) continue;
      for (const [, kind, row, column] of block) {
        context.globalAlpha = inRegion(row, column) ? 1 : 0.45;
        context.fillStyle = tileColour(kind);
        context.fillRect(column + gap, row + gap, 1 - 2 * gap, 1 - 2 * gap);
      }
    }
    context.globalAlpha = 1;
  }
  // The design's region.
  if (region) {
    context.strokeStyle = "#8b949e";
    context.lineWidth = 1.5 / scale;
    context.setLineDash([4 / scale, 4 / scale]);
    context.strokeRect(region[1], region[0], region[3] - region[1] + 1, region[2] - region[0] + 1);
    context.setLineDash([]);
  }
  // The sites used, filled; at least a pixel or two, however far out.
  const least = Math.max(1, 2 / scale);
  for (const site of now.sites) {
    const size = Math.max(least, 0.84);
    context.fillStyle = siteColour(site.type);
    context.fillRect(site.column + 0.5 - size / 2, site.row + 0.5 - size / 2, size, size);
  }
  // The nets, through the centres of their tiles.
  const line = (path: [number, number][]) => {
    context.beginPath();
    path.forEach(([row, column], at) => (at === 0 ? context.moveTo(column + 0.5, row + 0.5) : context.lineTo(column + 0.5, row + 0.5)));
    context.stroke();
  };
  const lit = selected.value || hovered.value;
  context.lineJoin = "round";
  context.strokeStyle = lit ? "rgba(88,166,255,0.12)" : "rgba(88,166,255,0.45)";
  context.lineWidth = 1 / scale;
  for (const net of now.nets) {
    if (net.net === selected.value || net.net === hovered.value) continue;
    for (const path of net.paths) line(path);
  }
  for (const [name, colour] of [
    [hovered.value, "#f0f6fc"],
    [selected.value, "#ffa657"],
  ]) {
    const net = name ? now.nets.find((each) => each.net === name) : undefined;
    if (!net) continue;
    context.strokeStyle = colour;
    context.lineWidth = 2.5 / scale;
    for (const path of net.paths) line(path);
  }
}

// ---- the camera ----

function fit(area: [number, number, number, number] | null) {
  const element = canvas.value;
  const grid = layout.value?.grid;
  if (!element || !grid) return;
  const [r0, c0, r1, c1] = area ?? [0, 0, grid.rows - 1, grid.columns - 1];
  const width = element.clientWidth || 1;
  const height = element.clientHeight || 1;
  const scale = Math.min(width / (c1 - c0 + 1), height / (r1 - r0 + 1)) * 0.95;
  camera.value = { scale, left: (c0 + c1 + 1) / 2 - width / 2 / scale, top: (r0 + r1 + 1) / 2 - height / 2 / scale };
}

const atPointer = (event: MouseEvent): [number, number] => {
  const rect = canvas.value!.getBoundingClientRect();
  const { left, top, scale } = camera.value;
  return [left + (event.clientX - rect.left) / scale, top + (event.clientY - rect.top) / scale];
};

let dragging: { x: number; y: number; left: number; top: number; moved: boolean } | null = null;
function down(event: MouseEvent) {
  dragging = { x: event.clientX, y: event.clientY, left: camera.value.left, top: camera.value.top, moved: false };
}
function move(event: MouseEvent) {
  const [x, y] = atPointer(event);
  if (dragging) {
    const { scale } = camera.value;
    if (Math.abs(event.clientX - dragging.x) + Math.abs(event.clientY - dragging.y) > 3) dragging.moved = true;
    camera.value = { scale, left: dragging.left - (event.clientX - dragging.x) / scale, top: dragging.top - (event.clientY - dragging.y) / scale };
    return;
  }
  pointer.value = { x: event.offsetX, y: event.offsetY, row: Math.floor(y), column: Math.floor(x) };
  hovered.value = netNear(x, y, 5 / camera.value.scale);
}
function up() {
  if (dragging && !dragging.moved) selected.value = hovered.value;
  dragging = null;
}
function leave() {
  dragging = null;
  pointer.value = null;
  hovered.value = "";
}
function wheel(event: WheelEvent) {
  const [x, y] = atPointer(event);
  const { left, top, scale } = camera.value;
  const next = Math.min(Math.max(scale * Math.exp(-event.deltaY * 0.0015), 0.2), 80);
  camera.value = { scale: next, left: x - (x - left) * (scale / next), top: y - (y - top) * (scale / next) };
}

/// The net whose route passes nearest a point, within `reach` tiles.
function netNear(x: number, y: number, reach: number): string {
  let best = "";
  let nearest = reach * reach;
  for (const net of layout.value?.nets ?? []) {
    for (const path of net.paths) {
      for (let at = 1; at < path.length; at++) {
        const [ar, ac] = path[at - 1];
        const [br, bc] = path[at];
        const [x0, y0, x1, y1] = [ac + 0.5, ar + 0.5, bc + 0.5, br + 0.5];
        if (Math.min(x0, x1) - reach > x || Math.max(x0, x1) + reach < x || Math.min(y0, y1) - reach > y || Math.max(y0, y1) + reach < y) continue;
        const dx = x1 - x0;
        const dy = y1 - y0;
        const t = dx || dy ? Math.max(0, Math.min(1, ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy))) : 0;
        const ex = x0 + t * dx - x;
        const ey = y0 + t * dy - y;
        if (ex * ex + ey * ey < nearest) {
          nearest = ex * ex + ey * ey;
          best = net.net;
        }
      }
    }
  }
  return best;
}

function pick(name: string) {
  selected.value = selected.value === name ? "" : name;
  const net = layout.value?.nets.find((each) => each.net === name);
  if (!net || !selected.value) return;
  const points = net.paths.flat();
  if (points.length === 0) return;
  const rows = points.map(([row]) => row);
  const columns = points.map(([, column]) => column);
  fit([Math.min(...rows) - 2, Math.min(...columns) - 2, Math.max(...rows) + 2, Math.max(...columns) + 2]);
}

/// The utilization report's LUTs and flip-flops, the design's whole: its
/// table by hierarchy, the first row under the header.
const utilization = computed(() => {
  const lines = (layout.value?.utilization ?? "").split("\n");
  const cells = (line: string) => line.split("|").slice(1, -1).map((cell) => cell.trim());
  const header = lines.findIndex((line) => line.includes("Total LUTs") && line.includes("FFs"));
  const row = lines.slice(header + 1).find((line) => line.startsWith("|"));
  if (header < 0 || !row) return { luts: "", registers: "" };
  const names = cells(lines[header]);
  const values = cells(row);
  return { luts: values[names.indexOf("Total LUTs")] ?? "", registers: values[names.indexOf("FFs")] ?? "" };
});
const listed = (counts: Record<string, number> | undefined) =>
  Object.entries(counts ?? {})
    .map(([kind, count]) => `${kind} ${count}`)
    .join(", ");

watch(camera, () => {
  paint();
  wantBlocks();
});
watch([selected, hovered], paint);

let observer: ResizeObserver | null = null;
onMounted(async () => {
  observer = new ResizeObserver(() => paint());
  if (box.value) observer.observe(box.value);
  try {
    layout.value = await props.agent.layout(props.run);
    state.value = "shown";
    requestAnimationFrame(() => fit(layout.value?.region ?? null));
  } catch (error) {
    state.value = "none";
    problem.value = error instanceof Error ? error.message : String(error);
  }
});
onBeforeUnmount(() => {
  gone = true;
  observer?.disconnect();
  if (frame) cancelAnimationFrame(frame);
});

/// For the page's test: where a row and column are on the screen.
const at = computed(() => `${camera.value.left} ${camera.value.top} ${camera.value.scale}`);
</script>

<template>
  <div id="aws-layout" :data-state="state" :data-nets="layout?.nets.length ?? 0" :data-sites="layout?.sites.length ?? 0" :data-tiles="tilesLoaded" :data-selected="selected" :data-camera="at" :data-pointer="pointer ? `${pointer.row} ${pointer.column}` : ''">
    <p v-if="problem" id="aws-layout-problem" :class="state === 'none' ? 'dim' : 'bad'"><Said :text="problem" /></p>
    <template v-if="layout">
      <div id="aws-layout-bar" class="row dim">
        <span>{{ layout.part }}</span>
        <span v-if="layout.region">rows {{ layout.region[0] }}–{{ layout.region[2] }}, columns {{ layout.region[1] }}–{{ layout.region[3] }}</span>
        <span id="aws-layout-sites">{{ layout.sites.length }} sites: {{ listed(layout.counts.sites) }}</span>
        <span id="aws-layout-nets">{{ layout.counts.routed }} nets routed, {{ layout.counts.pips }} PIPs</span>
        <span v-if="utilization.luts" id="aws-layout-use">{{ utilization.luts }} LUTs, {{ utilization.registers }} flip-flops</span>
        <span class="spacer" />
        <button id="aws-layout-fit" type="button" title="The design's sites in view" @click="fit(layout.region)">Fit</button>
        <button id="aws-layout-all" type="button" title="All its routes in view: they reach AWS's shell" @click="fit(layout.reach)">Routes</button>
        <button id="aws-layout-part" type="button" title="The whole part" @click="fit(null)">Part</button>
      </div>
      <div class="layout-body">
        <div ref="box" class="layout-canvas">
          <canvas ref="canvas" @mousedown="down" @mousemove="move" @mouseup="up" @mouseleave="leave" @wheel.prevent="wheel" />
          <p v-if="camera.scale < TILES_FROM" class="hint dim">zoom in to see the tiles</p>
          <div v-if="pointer && under && (under.sites.length || under.tile || under.net)" id="aws-layout-tip" :style="{ left: `${pointer.x + 14}px`, top: `${pointer.y + 14}px` }">
            <div v-for="site in under.sites" :key="site.site" class="tip-site" :data-site="site.site">
              <strong>{{ site.site }}</strong> {{ site.type }}
              <div v-for="cell in site.cells" :key="cell.cell" class="dim">{{ cell.bel }}: {{ cell.type }} {{ cell.cell }}</div>
            </div>
            <div v-if="under.tile" class="dim">{{ under.tile[0] }} ({{ under.tile[1] }})</div>
            <div v-if="under.net" class="tip-net">{{ under.net }}</div>
          </div>
        </div>
        <aside class="layout-nets">
          <input id="aws-layout-filter" v-model="filter" placeholder="find a net" spellcheck="false" />
          <ul id="aws-layout-list">
            <li v-for="net in shownNets" :key="net.net" :data-net="net.net" :class="{ on: net.net === selected }" :title="`${net.pips} PIPs, ${net.paths.length} paths`" @click="pick(net.net)" @mouseenter="hovered = net.net" @mouseleave="hovered = ''">
              <span class="pips">{{ net.pips }}</span> {{ net.net }}
            </li>
          </ul>
          <p class="dim">{{ layout.counts.constants }} ties to 0 or 1, not drawn: their routes are the whole chip's.</p>
          <details>
            <summary>Utilization</summary>
            <pre id="aws-layout-utilization">{{ layout.utilization }}</pre>
          </details>
        </aside>
      </div>
    </template>
  </div>
</template>

<style scoped>
#aws-layout {
  flex: 1;
  min-height: 24rem;
  display: flex;
  flex-direction: column;
  gap: 0.4rem;
}
.row {
  display: flex;
  align-items: center;
  gap: 0.6rem;
  flex-wrap: wrap;
}
.spacer {
  flex: 1;
}
.dim {
  color: #8b949e;
}
.bad {
  color: #f85149;
}
.layout-body {
  flex: 1;
  min-height: 0;
  display: flex;
  gap: 0.4rem;
}
.layout-canvas {
  position: relative;
  flex: 1;
  min-width: 0;
  border: 1px solid #30363d;
  border-radius: 4px;
  overflow: hidden;
}
canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  cursor: crosshair;
}
.hint {
  position: absolute;
  right: 0.5rem;
  bottom: 0.2rem;
  margin: 0;
  pointer-events: none;
}
#aws-layout-tip {
  position: absolute;
  max-width: 28rem;
  padding: 0.3rem 0.5rem;
  background: #161b22ee;
  border: 1px solid #30363d;
  border-radius: 4px;
  pointer-events: none;
  font-size: 0.8rem;
  white-space: nowrap;
  overflow: hidden;
}
.tip-net {
  color: #f0f6fc;
}
.layout-nets {
  width: 22rem;
  flex: none;
  display: flex;
  flex-direction: column;
  gap: 0.3rem;
  min-height: 0;
}
#aws-layout-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  list-style: none;
  margin: 0;
  padding: 0;
  font-size: 0.8rem;
}
#aws-layout-list li {
  padding: 0.1rem 0.3rem;
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
#aws-layout-list li:hover {
  background: #161b22;
}
#aws-layout-list li.on {
  background: #3d2a12;
  color: #ffa657;
}
.pips {
  display: inline-block;
  width: 2.5rem;
  text-align: right;
  color: #8b949e;
}
#aws-layout-utilization {
  max-height: 16rem;
  overflow: auto;
  font-size: 0.7rem;
}
</style>
