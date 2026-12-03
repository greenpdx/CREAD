<script setup lang="ts">
// A run's layout in 2D: its GDS read in Rust in a worker (layout.worker),
// each cell kept once; each view asks it for what the view shows, its
// cells too small to see as boxes, so however big the chip, the page never
// waits on it. Drawn layer by layer as KLayout colours the run's process
// (sky130's built in; another's from its files, the page's own in
// public/tech or ones given); the layers listed by name, each shown or
// hidden; what the DEF names under
// the mouse (the DEF read when first asked); and the run's own picture
// beside it. Or in 3D, the layers shown raised into their stack, as much
// as the 2D view shows (Layout3d).
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import type { FlowServer, Outputs, RunFile } from "./flow";
import Layout3d from "./Layout3d.vue";
import type { LayoutAnswer, LayoutRequest } from "./layout.worker";

const props = defineProps<{ server: FlowServer; id: string; outputs: Outputs; files: RunFile[]; pdk?: string }>();

interface Layer {
  spec: string;
  name: string;
  fill: string;
  frame: string;
  pattern: string[];
  polygons: number;
  texts: number;
  // In microns in the stack; null for a layer with no height.
  z: number | null;
  thickness: number | null;
}
interface Named {
  name: string;
  what: string;
  kind: string;
  area: [number, number, number, number];
}
type Rect = [number, number, number, number];

const state = ref<"loading" | "ready" | "none" | "broken">("loading");
const problem = ref("");
const layers = ref<Layer[]>([]);
const shown = ref<boolean[]>([]);
const defSaid = ref<{ components: number; pins: number; missing: string[] } | null>(null);
const here = ref<Named[]>([]);
const pointer = ref<[number, number] | null>(null);
// Of the polygons shown, how many the view has, and how many cells it
// shows as boxes.
const inView = ref({ polygons: 0, boxes: 0 });
const canvas = ref<HTMLCanvasElement | null>(null);
const box = ref<HTMLElement | null>(null);
const showPicture = ref(true);
const picture = ref("");
const picturePath = ref("");
const mode = ref<"2d" | "3d">("2d");
const opened = ref(false);
// What the 3D view raises: the 2D view's area, and its pixel's size.
const area3d = ref<number[]>([0, 0, 1, 1]);
let perPixel3d = 1;

// What is known of the run's process: whether its layers are named, and
// whether it has a stack to raise them into for 3D; where that came from;
// and what was wrong with files given for it.
interface Tech {
  pdk: string;
  named: boolean;
  stacked: boolean;
}
const tech = ref<Tech>({ pdk: "", named: false, stacked: false });
const techFrom = ref("");
const techProblem = ref("");
// Counted up as the process changes, for the 3D view to raise it again.
const techCount = ref(0);
const techSaid = computed(() => {
  const { named, stacked } = tech.value;
  const from = techFrom.value ? ` (${techFrom.value})` : "";
  if (named && stacked) return `layers named and stacked${from}`;
  if (named) return `layers named${from}; no stack, so not in 3D`;
  if (stacked) return `stacked${from}; layers not named`;
  return "no layer table: colours made up, and no 3D";
});

// ---- the worker ----

let worker: Worker | null = null;
let asked = 0;
const waiting = new Map<number, (answer: LayoutAnswer) => void>();
type Question = LayoutRequest extends infer R ? (R extends { id: number } ? Omit<R, "id"> : never) : never;
function ask(question: Question, transfer: Transferable[] = []): Promise<LayoutAnswer> {
  if (!worker) {
    worker = new Worker(new URL("./layout.worker.ts", import.meta.url), { type: "module" });
    worker.onmessage = (event: MessageEvent<LayoutAnswer>) => {
      const done = waiting.get(event.data.id);
      waiting.delete(event.data.id);
      done?.(event.data);
    };
  }
  asked += 1;
  const id = asked;
  return new Promise((done, failed) => {
    waiting.set(id, (answer) => (answer.error ? failed(new Error(answer.error)) : done(answer)));
    worker!.postMessage({ ...question, id }, transfer);
  });
}

// Each layer's fill: its colour in its pattern's pixels, as KLayout
// dithers it; none where the pattern is blank.
let fills: (CanvasPattern | null)[] = [];
// Fitted to the window until moved or zoomed by hand: fitted again as it
// changes size.
let fitted = true;
let perMicron = 1000;
let bounds: Rect = [0, 0, 1, 1];
// Which run is read: an answer for one before it is dropped.
let reading = 0;
// Screen = (x - left) * scale, (top - y) * scale: in CSS pixels.
const camera = shallowRef({ left: 0, top: 1, scale: 1 });

// What the worker last said a view shows: each layer's polygons, the
// cells drawn as boxes, the labels; and the camera it was asked for.
interface Scene {
  camera: { left: number; top: number; scale: number };
  paths: (Path2D | null)[];
  counts: number[];
  boxes: Path2D | null;
  boxCount: number;
  labels: [number, string, number, number][];
}
let scene: Scene | null = null;
// It painted, at its camera, to be shifted and scaled until the next.
const snapshot = document.createElement("canvas");
let snapshotCamera: Scene["camera"] | null = null;

// The run's own picture: an SVG of the layout where the flow made one,
// else LibreLane's render.
function pictureOf(): string {
  for (const path of ["results/top.svg", "top.svg"]) {
    if (props.files.some((file) => file.path === path)) return path;
  }
  return props.outputs.render ?? "";
}

async function load() {
  reading += 1;
  const mine = reading;
  state.value = "loading";
  scene = null;
  snapshotCamera = null;
  defSaid.value = null;
  defAsked = null;
  here.value = [];
  opened.value = false;
  const gds = props.outputs.gds;
  if (!gds) {
    state.value = "none";
    return;
  }
  try {
    const bytes = await props.server.file(props.id, gds);
    if (mine !== reading) return;
    const read = await ask({ kind: "open", gds: bytes, pdk: props.pdk ?? "" }, [bytes.buffer]);
    if (mine !== reading) return;
    tech.value = JSON.parse(read.tech!) as Tech;
    techFrom.value = tech.value.named ? "built in" : "";
    techProblem.value = "";
    perMicron = read.perMicron!;
    const found = read.bounds!;
    bounds = found.length === 4 ? (found as Rect) : [0, 0, perMicron, perMicron];
    layers.value = JSON.parse(read.layers!) as Layer[];
    shown.value = layers.value.map(() => true);
    fills = layers.value.map((layer) => fillOf(layer));
    opened.value = true;
    state.value = "ready";
    await nextTick();
    fit();
    if (!tech.value.named && !tech.value.stacked) await bundled(mine);
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
    state.value = "broken";
  }
  picturePath.value = pictureOf();
  if (picturePath.value) {
    try {
      const bytes = await props.server.file(props.id, picturePath.value);
      const type = picturePath.value.endsWith(".svg") ? "image/svg+xml" : "image/png";
      picture.value = URL.createObjectURL(new Blob([bytes as BlobPart], { type }));
    } catch {
      picturePath.value = "";
    }
  }
}

// A process the page has files for, in public/tech: `index.json` names
// each PDK's `.lyp` and stack.
async function bundled(mine: number) {
  const pdk = tech.value.pdk;
  if (!pdk) return;
  const base = `${import.meta.env.BASE_URL}tech/`;
  try {
    const index = (await (await fetch(`${base}index.json`)).json()) as Record<string, { lyp?: string; stack?: string }>;
    const files = index[pdk];
    if (!files) return;
    const text = async (name?: string) => (name ? await (await fetch(`${base}${name}`)).text() : "");
    const [lyp, stack] = await Promise.all([text(files.lyp), text(files.stack)]);
    if (mine !== reading) return;
    await useTech(lyp, stack, [files.lyp, files.stack].filter(Boolean).join(", "));
  } catch {
    // None to be had: drawn as it is.
  }
}

// The process read from its files; the layers drawn again as it has them.
async function useTech(lyp: string, stack: string, from: string) {
  const answer = await ask({ kind: "tech", lyp, stack });
  layers.value = JSON.parse(answer.layers!) as Layer[];
  fills = layers.value.map((layer) => fillOf(layer));
  tech.value = JSON.parse(answer.tech!) as Tech;
  techFrom.value = from;
  techProblem.value = "";
  techCount.value += 1;
  paintSnapshot();
  redraw();
}

// Files given for the process: a `.lyp`, a stack, or both.
async function giveTech(event: Event) {
  const input = event.target as HTMLInputElement;
  const given = Array.from(input.files ?? []);
  input.value = "";
  if (!given.length) return;
  const lyp = given.find((file) => file.name.toLowerCase().endsWith(".lyp"));
  const stack = given.find((file) => file !== lyp);
  try {
    await useTech((await lyp?.text()) ?? "", (await stack?.text()) ?? "", given.map((file) => file.name).join(", "));
  } catch (error) {
    techProblem.value = error instanceof Error ? error.message : String(error);
  }
}

// The DEF, read the first time something is pointed at, not before: a
// big chip's is as big as its GDS.
let defAsked: Promise<void> | null = null;
function readDef(): Promise<void> {
  if (defAsked) return defAsked;
  const path = props.outputs.def;
  const mine = reading;
  defAsked = (async () => {
    if (!path) return;
    try {
      const text = new TextDecoder().decode(await props.server.file(props.id, path));
      if (mine !== reading) return;
      const said = await ask({ kind: "def", text });
      if (mine === reading) defSaid.value = JSON.parse(said.def!) as { components: number; pins: number; missing: string[] };
    } catch {
      // Nothing named, the layout still shown.
    }
  })();
  return defAsked;
}

function fillOf(layer: Layer): CanvasPattern | null {
  const rows = layer.pattern;
  if (!rows.some((row) => row.includes("*"))) return null;
  const width = Math.max(...rows.map((row) => row.length));
  const tile = document.createElement("canvas");
  tile.width = width;
  tile.height = rows.length;
  const context = tile.getContext("2d")!;
  context.fillStyle = layer.fill;
  rows.forEach((row, y) => {
    for (let x = 0; x < row.length; x += 1) if (row[x] === "*") context.fillRect(x, y, 1, 1);
  });
  return context.createPattern(tile, "repeat");
}

function fit() {
  fitted = true;
  const element = box.value;
  if (!element || !element.clientWidth || !element.clientHeight) return;
  const [x0, y0, x1, y1] = bounds;
  const scale = Math.min(element.clientWidth / (x1 - x0), element.clientHeight / (y1 - y0)) * 0.95;
  const left = (x0 + x1) / 2 - element.clientWidth / 2 / scale;
  const top = (y0 + y1) / 2 + element.clientHeight / 2 / scale;
  camera.value = { left, top, scale };
}

// The view's rectangle, in GDS units.
function viewRect(): Rect {
  const holder = box.value;
  const { left, top, scale } = camera.value;
  const width = holder?.clientWidth ?? 1;
  const height = holder?.clientHeight ?? 1;
  return [left, top - height / scale, left + width / scale, top];
}

// Labels once a micron is wide enough to read them by.
const labelled = () => camera.value.scale * perMicron > 6;

// ---- asking for the view: one question at a time, the latest view ----

let inFlight = false;
let again = false;
async function fetchView() {
  if (!opened.value) return;
  if (inFlight) {
    again = true;
    return;
  }
  inFlight = true;
  const mine = reading;
  const at = { ...camera.value };
  const ratio = window.devicePixelRatio || 1;
  try {
    const answer = await ask({ kind: "draw", view: viewRect(), perPixel: 1 / (at.scale * ratio), labels: labelled() });
    if (mine === reading) {
      scene = unpack(answer, at);
      paintSnapshot();
      redraw();
    }
  } catch (error) {
    problem.value = error instanceof Error ? error.message : String(error);
    state.value = "broken";
  } finally {
    inFlight = false;
    if (again) {
      again = false;
      void fetchView();
    }
  }
}

function unpack(answer: LayoutAnswer, at: Scene["camera"]): Scene {
  const packed = answer.packed!;
  const count = packed[1];
  const paths: (Path2D | null)[] = [];
  const counts: number[] = [];
  let at0 = 2;
  for (let index = 0; index < count; index += 1) {
    const length = packed[at0];
    const end = at0 + 1 + length;
    let i = at0 + 1;
    let polygons = 0;
    const path = length ? new Path2D() : null;
    while (i < end) {
      const points = packed[i];
      path!.moveTo(packed[i + 1], packed[i + 2]);
      for (let point = 1; point < points; point += 1) path!.lineTo(packed[i + 1 + 2 * point], packed[i + 2 + 2 * point]);
      // Closed by a line back to its first point, not closePath(): in
      // Chromium that takes as long as the path is, each time, and a
      // hundred thousand polygons took half a minute.
      path!.lineTo(packed[i + 1], packed[i + 2]);
      i += 1 + 2 * points;
      polygons += 1;
    }
    paths.push(path);
    counts.push(polygons);
    at0 = end;
  }
  const boxLength = packed[at0];
  let boxes: Path2D | null = null;
  if (boxLength) {
    boxes = new Path2D();
    for (let i = at0 + 1; i < at0 + 1 + boxLength; i += 4) boxes.rect(packed[i], packed[i + 1], packed[i + 2] - packed[i], packed[i + 3] - packed[i + 1]);
  }
  return { camera: at, paths, counts, boxes, boxCount: boxLength / 4, labels: JSON.parse(answer.labels ?? "[]") };
}

// What the worker said, painted into the snapshot at its own camera: done
// when it says, or when the layers shown change, never as the view moves.
function paintSnapshot() {
  const holder = box.value;
  if (!holder) return;
  const ratio = window.devicePixelRatio || 1;
  const width = holder.clientWidth;
  const height = holder.clientHeight;
  snapshot.width = Math.max(1, Math.round(width * ratio));
  snapshot.height = Math.max(1, Math.round(height * ratio));
  const context = snapshot.getContext("2d")!;
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.fillStyle = "#000000";
  context.fillRect(0, 0, snapshot.width, snapshot.height);
  const count = { polygons: 0, boxes: 0 };
  if (!scene) {
    snapshotCamera = null;
    inView.value = count;
    return;
  }
  const { left, top, scale } = scene.camera;
  const into = () => context.setTransform(ratio * scale, 0, 0, -ratio * scale, -ratio * scale * left, ratio * scale * top);
  const anyShown = shown.value.some(Boolean);
  // Cells too small to go into: their boxes, under the layers.
  if (scene.boxes && anyShown) {
    into();
    context.fillStyle = "#1c2430";
    context.fill(scene.boxes);
    context.strokeStyle = "#3d4757";
    context.lineWidth = 1 / (ratio * scale);
    context.stroke(scene.boxes);
    count.boxes = scene.boxCount;
  }
  layers.value.forEach((layer, index) => {
    if (!shown.value[index] || layer.polygons === 0) return;
    count.polygons += scene!.counts[index] ?? 0;
    const path = scene!.paths[index];
    if (!path) return;
    into();
    const fill = fills[index];
    if (fill) {
      // The pattern held to the screen's pixels, whatever the zoom.
      fill.setTransform(context.getTransform().inverse());
      context.fillStyle = fill;
      context.fill(path);
    }
    context.strokeStyle = layer.frame;
    context.lineWidth = 1 / (ratio * scale);
    context.stroke(path);
  });
  context.setTransform(ratio, 0, 0, ratio, 0, 0);
  if (scene.labels.length) {
    context.font = "11px ui-monospace, monospace";
    context.textBaseline = "middle";
    for (const [index, text, x, y] of scene.labels) {
      if (!shown.value[index]) continue;
      context.fillStyle = layers.value[index].frame;
      context.fillText(text, (x - left) * scale + 2, (top - y) * scale);
    }
  }
  snapshotCamera = scene.camera;
  inView.value = count;
}

let frame = 0;
const redraw = () => {
  if (!frame) frame = requestAnimationFrame(draw);
};

// Each frame: the snapshot, moved and scaled to the camera, and what is
// under the mouse outlined. Nothing as big as the chip.
function draw() {
  frame = 0;
  const element = canvas.value;
  const holder = box.value;
  if (!element || !holder) return;
  const ratio = window.devicePixelRatio || 1;
  const width = holder.clientWidth;
  const height = holder.clientHeight;
  if (element.width !== Math.round(width * ratio) || element.height !== Math.round(height * ratio)) {
    element.width = Math.round(width * ratio);
    element.height = Math.round(height * ratio);
    element.style.width = `${width}px`;
    element.style.height = `${height}px`;
  }
  const context = element.getContext("2d")!;
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.fillStyle = "#000000";
  context.fillRect(0, 0, element.width, element.height);
  const { left, top, scale } = camera.value;
  if (snapshotCamera) {
    // A point at (x, y) was at (x - l0) s0 in the snapshot; it is now at
    // (x - l) s.
    const was = snapshotCamera;
    const k = scale / was.scale;
    context.setTransform(k, 0, 0, k, ratio * (was.left - left) * scale, ratio * (top - was.top) * scale);
    context.imageSmoothingEnabled = k < 1;
    context.drawImage(snapshot, 0, 0);
    context.setTransform(1, 0, 0, 1, 0, 0);
  }
  const first = here.value[0];
  if (first) {
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    const [x0, y0, x1, y1] = first.area;
    context.strokeStyle = "#ffffff";
    context.lineWidth = 1.5;
    context.strokeRect((x0 - left) * scale, (top - y1) * scale, (x1 - x0) * scale, (y1 - y0) * scale);
  }
}

watch(camera, () => {
  redraw();
  void fetchView();
  // The 3D view raises what the 2D one shows.
  const [x0, y0, x1, y1] = viewRect();
  area3d.value = [Math.max(x0, bounds[0]), Math.max(y0, bounds[1]), Math.min(x1, bounds[2]), Math.min(y1, bounds[3])];
  perPixel3d = 1 / (camera.value.scale * (window.devicePixelRatio || 1));
});
watch(
  shown,
  () => {
    paintSnapshot();
    redraw();
  },
  { deep: true },
);
watch(here, redraw);

// ---- the mouse: dragged to move, the wheel to zoom about it ----

let dragging: { x: number; y: number; left: number; top: number } | null = null;
const at = (event: MouseEvent): [number, number] => {
  const rect = canvas.value!.getBoundingClientRect();
  const { left, top, scale } = camera.value;
  return [left + (event.clientX - rect.left) / scale, top - (event.clientY - rect.top) / scale];
};
function down(event: MouseEvent) {
  dragging = { x: event.clientX, y: event.clientY, ...camera.value };
}
// What is under the pointer, asked one at a time, the latest point.
let pointing: [number, number] | null = null;
let looking = false;
async function look() {
  if (looking) return;
  looking = true;
  try {
    await readDef();
    while (pointing) {
      const [x, y] = pointing;
      pointing = null;
      const answer = await ask({ kind: "at", x, y });
      if (!pointer.value) continue;
      const found = JSON.parse(answer.here ?? "[]") as Named[];
      if (found[0]?.name !== here.value[0]?.name || found.length !== here.value.length) here.value = found;
    }
  } finally {
    looking = false;
  }
}
function move(event: MouseEvent) {
  if (dragging) {
    const { scale } = camera.value;
    if (event.clientX !== dragging.x || event.clientY !== dragging.y) fitted = false;
    camera.value = { scale, left: dragging.left - (event.clientX - dragging.x) / scale, top: dragging.top + (event.clientY - dragging.y) / scale };
    return;
  }
  if (!opened.value) return;
  const [x, y] = at(event);
  pointer.value = [x / perMicron, y / perMicron];
  pointing = [x, y];
  void look();
}
function up() {
  dragging = null;
}
function leave() {
  dragging = null;
  pointer.value = null;
  pointing = null;
  if (here.value.length) here.value = [];
}
function wheel(event: WheelEvent) {
  const [x, y] = at(event);
  const factor = Math.exp(-event.deltaY * 0.0015);
  const { left, top, scale } = camera.value;
  const next = Math.min(Math.max(scale * factor, 1e-5), 50);
  fitted = false;
  camera.value = { scale: next, left: x - (x - left) * (scale / next), top: y + (top - y) * (scale / next) };
}

// A layer raised into solids, as much of it as the 2D view shows.
const solidOf = async (index: number) => (await ask({ kind: "solid", index, view: [...area3d.value] as Rect, perPixel: perPixel3d })).solid!;

// The layers shown with polygons on them, and the whole chip's polygons
// on them, as KLayout counts them.
const drawn = computed(() => {
  let count = { layers: 0, polygons: 0, inView: inView.value.polygons, boxes: inView.value.boxes };
  layers.value.forEach((layer, index) => {
    if (shown.value[index] && layer.polygons > 0) count = { ...count, layers: count.layers + 1, polygons: count.polygons + layer.polygons };
  });
  return count;
});
const allShown = computed(() => shown.value.every(Boolean));
const someShown = computed(() => shown.value.some(Boolean));
// The heading's box: ticked, every layer shown; unticked, none; between,
// some, and a click shows them all.
const toggleAll = () => (shown.value = shown.value.map(() => !allShown.value));
const only = (index: number) => (shown.value = shown.value.map((_, at) => at === index));
const micron = (value: number) => (value / perMicron).toFixed(3);
const stacked = (layer: Layer) => (layer.z === null ? "no height: not drawn in 3D" : layer.thickness ? `${layer.z} to ${+(layer.z + layer.thickness!).toFixed(4)} µm` : `a sheet at ${layer.z} µm`);
watch(mode, async (next) => {
  if (next !== "2d") return;
  await nextTick();
  if (fitted) fit();
  paintSnapshot();
  redraw();
});

let resize: ResizeObserver | null = null;
onMounted(() => {
  void load();
  resize = new ResizeObserver(() => {
    if (fitted) fit();
    else {
      redraw();
      void fetchView();
    }
  });
  if (box.value) resize.observe(box.value);
});
watch(
  () => [props.id, props.outputs.gds],
  () => void load(),
);
onBeforeUnmount(() => {
  resize?.disconnect();
  cancelAnimationFrame(frame);
  reading += 1;
  worker?.terminate();
  worker = null;
  if (picture.value) URL.revokeObjectURL(picture.value);
});
</script>

<template>
  <div id="flow-layout" class="layout" :data-state="state" :data-layers="layers.length" :data-drawn-layers="drawn.layers" :data-drawn-polygons="drawn.polygons" :data-in-view="drawn.inView" :data-boxes="drawn.boxes" :data-here="here[0]?.name ?? ''">
    <aside class="layers">
      <div class="row">
        <strong>Layers</strong>
        <input id="flow-layers-all" type="checkbox" title="Show or hide every layer" :checked="allShown" :indeterminate="someShown && !allShown" @change="toggleAll" />
      </div>
      <p id="flow-tech" class="dim tech" :data-pdk="tech.pdk" :data-named="tech.named ? 'yes' : 'no'" :data-stacked="tech.stacked ? 'yes' : 'no'">
        <strong>{{ tech.pdk || "process not named" }}</strong>: {{ techSaid }}
        <label class="button" title="The process's KLayout layer properties (.lyp) and its stack: a line a layer, its name or layer/datatype, then its bottom and thickness in µm">Process files… <input id="flow-tech-files" type="file" accept=".lyp,.stack,.txt" multiple @change="giveTech" /></label>
      </p>
      <p v-if="techProblem" id="flow-tech-problem" class="bad tech">{{ techProblem }}</p>
      <ul id="flow-layers">
        <li
          v-for="(layer, index) in layers"
          :key="layer.spec"
          :class="{ flat: mode === '3d' && layer.z === null }"
          :data-spec="layer.spec"
          :data-name="layer.name"
          :data-pattern="layer.pattern.join('/')"
          :data-polygons="layer.polygons"
          :data-z="layer.z ?? ''"
          :data-thickness="layer.thickness ?? ''"
          :title="`${layer.polygons} polygons, ${layer.texts} texts; ${stacked(layer)}; double-click to show only this`"
          @dblclick="only(index)"
        >
          <input v-model="shown[index]" type="checkbox" />
          <span class="swatch" :style="{ background: layer.fill, borderColor: layer.frame }" />
          <span class="name">{{ layer.name || layer.spec }}</span>
          <span class="spacer" />
          <span class="dim">{{ layer.spec }}</span>
          <span class="dim count">{{ layer.polygons || (layer.texts ? `${layer.texts} T` : "") }}</span>
        </li>
      </ul>
    </aside>
    <div class="middle">
      <div class="row bar">
        <span class="modes">
          <button id="flow-layout-2d" type="button" :class="{ on: mode === '2d' }" @click="mode = '2d'">2D</button>
          <button id="flow-layout-3d" type="button" :class="{ on: mode === '3d' }" :disabled="state !== 'ready' || !tech.stacked" :title="tech.stacked ? 'The layers raised into their stack' : 'No stack known for this process: give its stack with Process files…'" @click="mode = '3d'">3D</button>
        </span>
        <button v-show="mode === '2d'" type="button" title="The whole layout (or double-click it)" @click="fit">Fit</button>
        <label v-if="picturePath"><input v-model="showPicture" type="checkbox" /> picture</label>
        <span v-if="state === 'loading'" class="dim">reading the GDS…</span>
        <span v-else-if="state === 'none'" class="dim">This run has no GDS.</span>
        <span v-else-if="state === 'broken'" id="flow-layout-problem" class="bad">{{ problem }}</span>
        <span v-else class="dim" :title="`of them, ${drawn.inView} in the view; ${drawn.boxes} cells too small to see drawn as their boxes`">{{ drawn.polygons }} polygons on {{ drawn.layers }} layers<template v-if="drawn.boxes"> · {{ drawn.boxes }} cells as boxes</template></span>
        <span v-if="defSaid" class="dim">· DEF: {{ defSaid.components }} components, {{ defSaid.pins }} pins<template v-if="defSaid.missing.length">, <span class="bad">{{ defSaid.missing.length }} not in the GDS</span></template></span>
        <span class="spacer" />
        <span id="flow-here">
          <template v-if="here[0]">
            <strong>{{ here[0].name }}</strong> <span class="dim">{{ here[0].what }} · {{ here[0].kind }}</span>
          </template>
        </span>
        <span v-if="pointer" class="dim">{{ pointer[0].toFixed(3) }}, {{ pointer[1].toFixed(3) }} µm</span>
      </div>
      <div class="views">
        <Layout3d v-if="mode === '3d' && opened" :key="techCount" :solid-of="solidOf" :layers="layers" :shown="shown" :bounds="area3d" :per-micron="perMicron" />
        <div v-show="mode === '2d'" ref="box" class="canvas">
          <canvas ref="canvas" @mousedown="down" @mousemove="move" @mouseup="up" @mouseleave="leave" @wheel.prevent="wheel" @dblclick="fit" />
        </div>
        <figure v-if="picturePath && showPicture" id="flow-layout-picture">
          <img v-if="picture" :src="picture" :alt="picturePath" />
          <figcaption class="dim">{{ picturePath }}</figcaption>
        </figure>
      </div>
      <p v-if="here.length > 1" class="dim under">also here: {{ here.slice(1).map((each) => `${each.name} (${each.what})`).join(", ") }}</p>
      <p v-if="here[0]" id="flow-here-area" class="dim under">{{ micron(here[0].area[0]) }}, {{ micron(here[0].area[1]) }} to {{ micron(here[0].area[2]) }}, {{ micron(here[0].area[3]) }} µm</p>
    </div>
  </div>
</template>

<style scoped>
.layout {
  display: flex;
  gap: 0.6rem;
  flex: 1;
  min-height: 0;
}
.row {
  display: flex;
  align-items: center;
  gap: 0.5rem;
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
.tech {
  margin: 0.2rem 0 0.4rem;
  line-height: 1.5;
}
label.button {
  display: inline-block;
  margin-left: 0.3rem;
  padding: 0 0.5rem;
  border: 1px solid #30363d;
  border-radius: 4px;
  cursor: pointer;
  background: #21262d;
  color: #c9d1d9;
}
label.button:focus-within {
  outline: 2px solid #58a6ff;
}
label.button input {
  display: none;
}
.layers {
  width: 17rem;
  flex: none;
  display: flex;
  flex-direction: column;
  min-height: 0;
}
#flow-layers {
  list-style: none;
  margin: 0.3rem 0 0;
  padding: 0;
  overflow-y: auto;
  flex: 1;
}
#flow-layers li input,
#flow-layers li .dim {
  flex: none;
}
#flow-layers li .name {
  overflow: hidden;
  text-overflow: ellipsis;
  min-width: 0;
}
#flow-layers li {
  display: flex;
  align-items: center;
  gap: 0.35rem;
  white-space: nowrap;
  cursor: default;
}
.swatch {
  width: 0.9rem;
  height: 0.7rem;
  border: 1px solid;
  opacity: 0.8;
  flex: none;
}
.count {
  min-width: 3rem;
  text-align: right;
  font-variant-numeric: tabular-nums;
}
.middle {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.bar {
  flex-wrap: wrap;
}
.views {
  flex: 1;
  min-height: 0;
  display: flex;
  gap: 0.6rem;
  margin-top: 0.3rem;
}
.canvas {
  flex: 1;
  min-width: 0;
  position: relative;
  overflow: hidden;
  border: 1px solid #30363d;
}
canvas {
  position: absolute;
  inset: 0;
  cursor: crosshair;
}
figure {
  margin: 0;
  width: 30%;
  display: flex;
  flex-direction: column;
}
figure img {
  max-width: 100%;
  background: #fff;
}
.under {
  margin: 0.2rem 0 0;
}
#flow-layers li.flat .name {
  color: #6e7681;
  font-style: italic;
}
.modes button.on {
  background: #1f6feb;
  color: #fff;
}
</style>
