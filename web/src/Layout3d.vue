<script setup lang="ts">
// A run's layout in 3D: each layer with a height in the stack raised into
// solids in Rust (in the layout's worker, as much of it as the 2D view
// showed) and drawn with WebGL2 in its colour, lit by each face's slope;
// the camera turned, moved and zoomed by the mouse. The layers shown are
// the 2D view's.
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

export interface Layer3 {
  spec: string;
  fill: string;
  polygons: number;
  z: number | null;
  thickness: number | null;
}

/// `bounds`: the area raised, in GDS units; `solidOf` a layer's solids in it.
const props = defineProps<{ solidOf: (index: number) => Promise<Float32Array>; layers: Layer3[]; shown: boolean[]; bounds: number[]; perMicron: number }>();

const FOV = (40 * Math.PI) / 180;
const state = ref<"loading" | "ready" | "no-webgl" | "broken">("loading");
// Why it is broken; and, while loading, how many layers are raised of how many.
const problem = ref("");
const raising = ref({ done: 0, of: 0 });
const canvas = ref<HTMLCanvasElement | null>(null);
const box = ref<HTMLElement | null>(null);
const stretch = ref(4);
const ortho = ref(false);
const drawn = ref({ layers: 0, triangles: 0 });
// Angles in radians: yaw about the vertical, pitch above the die's plane;
// the target in microns from the die's middle, heights stretched.
const camera = ref({ yaw: 0, pitch: 0, distance: 100, target: [0, 0, 0] as [number, number, number] });

let gl: WebGL2RenderingContext | null = null;
let program: WebGLProgram | null = null;
let uniforms: Record<string, WebGLUniformLocation | null> = {};
let solids: ({ vao: WebGLVertexArrayObject; buffer: WebGLBuffer; count: number } | null)[] = [];

const centre = computed(() => [(props.bounds[0] + props.bounds[2]) / 2, (props.bounds[1] + props.bounds[3]) / 2]);
const size = computed(() => [(props.bounds[2] - props.bounds[0]) / props.perMicron, (props.bounds[3] - props.bounds[1]) / props.perMicron]);
// The top of the stack drawn, unstretched.
const top = computed(() => Math.max(1, ...props.layers.filter((layer) => layer.z !== null && layer.polygons > 0).map((layer) => layer.z! + layer.thickness!)));
const radius = computed(() => Math.hypot(size.value[0] / 2, size.value[1] / 2, (top.value * stretch.value) / 2));

const VERTEX = `#version 300 es
in vec3 point;
uniform vec2 centre;
uniform float perMicron, bottom, thickness, stretch;
uniform mat4 matrix;
out vec3 at;
void main() {
  at = vec3((point.xy - centre) / perMicron, (bottom + point.z * thickness) * stretch);
  gl_Position = matrix * vec4(at, 1.0);
}`;
const FRAGMENT = `#version 300 es
precision highp float;
in vec3 at;
uniform vec3 colour, light;
out vec4 result;
void main() {
  vec3 facing = normalize(cross(dFdx(at), dFdy(at)));
  result = vec4(colour * (0.35 + 0.65 * abs(dot(facing, light))), 1.0);
}`;

function compile(kind: number, source: string): WebGLShader {
  const shader = gl!.createShader(kind)!;
  gl!.shaderSource(shader, source);
  gl!.compileShader(shader);
  if (!gl!.getShaderParameter(shader, gl!.COMPILE_STATUS)) throw new Error(gl!.getShaderInfoLog(shader) ?? "shader");
  return shader;
}

async function setUp() {
  const element = canvas.value!;
  gl = element.getContext("webgl2", { antialias: true, preserveDrawingBuffer: true });
  if (!gl) {
    state.value = "no-webgl";
    return;
  }
  program = gl.createProgram()!;
  gl.attachShader(program, compile(gl.VERTEX_SHADER, VERTEX));
  gl.attachShader(program, compile(gl.FRAGMENT_SHADER, FRAGMENT));
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program) ?? "program");
  for (const name of ["centre", "perMicron", "bottom", "thickness", "stretch", "matrix", "colour", "light"]) uniforms[name] = gl.getUniformLocation(program, name);
  const point = gl.getAttribLocation(program, "point");
  const wanted = props.layers.map((layer) => layer.z !== null && layer.polygons > 0);
  raising.value = { done: 0, of: wanted.filter(Boolean).length };
  const raised = await Promise.all(
    props.layers.map(async (_, index) => {
      if (!wanted[index]) return new Float32Array();
      const data = await props.solidOf(index);
      raising.value = { ...raising.value, done: raising.value.done + 1 };
      return data;
    }),
  );
  if (!gl || state.value !== "loading") return;
  solids = raised.map((data) => {
    if (!data.length) return null;
    const vao = gl!.createVertexArray()!;
    gl!.bindVertexArray(vao);
    const buffer = gl!.createBuffer()!;
    gl!.bindBuffer(gl!.ARRAY_BUFFER, buffer);
    gl!.bufferData(gl!.ARRAY_BUFFER, data, gl!.STATIC_DRAW);
    gl!.enableVertexAttribArray(point);
    gl!.vertexAttribPointer(point, 3, gl!.FLOAT, false, 0, 0);
    return { vao, buffer, count: data.length / 3 };
  });
  gl.bindVertexArray(null);
  state.value = "ready";
  preset("three-quarter");
}

// ---- the camera ----

type Vec3 = [number, number, number];
const cross = (a: Vec3, b: Vec3): Vec3 => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

// The camera's right, up and back (toward it from the target).
function axes(): [Vec3, Vec3, Vec3] {
  const { yaw, pitch } = camera.value;
  const back: Vec3 = [Math.cos(pitch) * Math.sin(yaw), -Math.cos(pitch) * Math.cos(yaw), Math.sin(pitch)];
  const right: Vec3 = [Math.cos(yaw), Math.sin(yaw), 0];
  const up = cross(right, [-back[0], -back[1], -back[2]]);
  return [right, up, back];
}

// CSS pixels to a micron at the target's distance.
function pixelsPerMicron(): number {
  const height = box.value?.clientHeight || 1;
  return height / 2 / (camera.value.distance * Math.tan(FOV / 2));
}

function matrix(aspect: number): Float32Array {
  const { distance, target } = camera.value;
  const [right, up, back] = axes();
  const eye: Vec3 = [target[0] + back[0] * distance, target[1] + back[1] * distance, target[2] + back[2] * distance];
  // The view, column by column.
  const view = [right[0], up[0], back[0], 0, right[1], up[1], back[1], 0, right[2], up[2], back[2], 0, -dot(right, eye), -dot(up, eye), -dot(back, eye), 1];
  const r = radius.value;
  let projection: number[];
  if (ortho.value) {
    const h = distance * Math.tan(FOV / 2);
    const w = h * aspect;
    const near = distance - 4 * r;
    const far = distance + 4 * r;
    projection = [1 / w, 0, 0, 0, 0, 1 / h, 0, 0, 0, 0, -2 / (far - near), 0, 0, 0, -(far + near) / (far - near), 1];
  } else {
    const near = Math.max(distance - 2 * r, distance * 0.01);
    const far = distance + 2 * r;
    const f = 1 / Math.tan(FOV / 2);
    projection = [f / aspect, 0, 0, 0, 0, f, 0, 0, 0, 0, (far + near) / (near - far), -1, 0, 0, (2 * far * near) / (near - far), 0];
  }
  const out = new Float32Array(16);
  for (let column = 0; column < 4; column += 1) {
    for (let row = 0; row < 4; row += 1) {
      let sum = 0;
      for (let k = 0; k < 4; k += 1) sum += projection[k * 4 + row] * view[column * 4 + k];
      out[column * 4 + row] = sum;
    }
  }
  return out;
}

// The camera looking at the whole die: from above, from the front, or
// turned; as near as it can be with all of it in view.
type Preset = "top" | "side" | "three-quarter";
// The preset last asked for, kept to as the view changes size until the
// camera is moved by hand.
let fitted: Preset | null = "three-quarter";
function preset(kind: Preset) {
  fitted = kind;
  const angles = { top: [0, Math.PI / 2], side: [0, 0], "three-quarter": [-Math.PI / 6, Math.PI / 5] }[kind];
  const aspect = (box.value?.clientWidth || 1) / (box.value?.clientHeight || 1);
  const [x, y] = size.value;
  const z = top.value * stretch.value;
  // Half the height of the view at the target, to hold what is seen.
  const half = { top: Math.max(y / 2, x / 2 / aspect), side: Math.max(z / 2, x / 2 / aspect), "three-quarter": radius.value * 0.95 / Math.min(1, aspect) }[kind];
  camera.value = { yaw: angles[0], pitch: angles[1], distance: (half * 1.05) / Math.tan(FOV / 2), target: [0, 0, z / 2] };
}

let frame = 0;
const redraw = () => {
  if (!frame) frame = requestAnimationFrame(draw);
};

function draw() {
  frame = 0;
  const element = canvas.value;
  const holder = box.value;
  if (!gl || !element || !holder || state.value !== "ready") return;
  const ratio = window.devicePixelRatio || 1;
  const width = holder.clientWidth;
  const height = holder.clientHeight;
  if (element.width !== Math.round(width * ratio) || element.height !== Math.round(height * ratio)) {
    element.width = Math.round(width * ratio);
    element.height = Math.round(height * ratio);
    element.style.width = `${width}px`;
    element.style.height = `${height}px`;
  }
  gl.viewport(0, 0, element.width, element.height);
  gl.clearColor(0, 0, 0, 1);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  gl.enable(gl.DEPTH_TEST);
  gl.useProgram(program);
  gl.uniform2f(uniforms.centre, centre.value[0], centre.value[1]);
  gl.uniform1f(uniforms.perMicron, props.perMicron);
  gl.uniform1f(uniforms.stretch, stretch.value);
  gl.uniformMatrix4fv(uniforms.matrix, false, matrix(width / Math.max(height, 1)));
  const light: Vec3 = [0.3, -0.5, 0.8];
  const length = Math.hypot(...light);
  gl.uniform3f(uniforms.light, light[0] / length, light[1] / length, light[2] / length);
  let count = { layers: 0, triangles: 0 };
  props.layers.forEach((layer, index) => {
    const solid = solids[index];
    if (!solid || !props.shown[index]) return;
    const colour = parseInt(layer.fill.slice(1), 16);
    gl!.uniform3f(uniforms.colour, ((colour >> 16) & 255) / 255, ((colour >> 8) & 255) / 255, (colour & 255) / 255);
    gl!.uniform1f(uniforms.bottom, layer.z!);
    gl!.uniform1f(uniforms.thickness, layer.thickness!);
    // A pin's sheet drawn over the top it lies on.
    if (layer.thickness === 0) {
      gl!.enable(gl!.POLYGON_OFFSET_FILL);
      gl!.polygonOffset(-1, -2);
    } else gl!.disable(gl!.POLYGON_OFFSET_FILL);
    gl!.bindVertexArray(solid.vao);
    gl!.drawArrays(gl!.TRIANGLES, 0, solid.count);
    count = { layers: count.layers + 1, triangles: count.triangles + solid.count / 3 };
  });
  gl.bindVertexArray(null);
  drawn.value = count;
}

watch([() => props.shown, camera, stretch, ortho], redraw, { deep: true });
watch(stretch, (next, before) => {
  // The target kept at the same place in the stack.
  const [x, y, z] = camera.value.target;
  camera.value = { ...camera.value, target: [x, y, (z / before) * next] };
});

// ---- the mouse: dragged to turn, right- or shift-dragged to move, the wheel to zoom ----

let dragging: { x: number; y: number; move: boolean } | null = null;
function down(event: MouseEvent) {
  dragging = { x: event.clientX, y: event.clientY, move: event.button === 2 || event.shiftKey };
}
function move(event: MouseEvent) {
  if (!dragging) return;
  const dx = event.clientX - dragging.x;
  const dy = event.clientY - dragging.y;
  dragging = { ...dragging, x: event.clientX, y: event.clientY };
  if (dx || dy) fitted = null;
  if (dragging.move) {
    const [right, up] = axes();
    const step = 1 / pixelsPerMicron();
    const [x, y, z] = camera.value.target;
    camera.value = {
      ...camera.value,
      target: [x - (right[0] * dx - up[0] * dy) * step, y - (right[1] * dx - up[1] * dy) * step, z - (right[2] * dx - up[2] * dy) * step],
    };
  } else {
    const pitch = Math.min(Math.max(camera.value.pitch + dy * 0.01, -Math.PI / 2), Math.PI / 2);
    camera.value = { ...camera.value, yaw: camera.value.yaw - dx * 0.01, pitch };
  }
}
function up() {
  dragging = null;
}
// Zoomed about the mouse: the point under it, in the target's plane,
// kept under it.
function wheel(event: WheelEvent) {
  const before = camera.value.distance;
  const distance = Math.min(Math.max(before * Math.exp(event.deltaY * 0.0015), radius.value * 0.001), radius.value * 100);
  const rect = canvas.value!.getBoundingClientRect();
  const ppm = pixelsPerMicron();
  const across = (event.clientX - rect.left - rect.width / 2) / ppm;
  const down = (event.clientY - rect.top - rect.height / 2) / ppm;
  const [right, up] = axes();
  const keep = 1 - distance / before;
  const target = camera.value.target.map((value, at) => value + (right[at] * across - up[at] * down) * keep) as Vec3;
  fitted = null;
  camera.value = { ...camera.value, distance, target };
}

const said = computed(() => {
  const { yaw, pitch, distance, target } = camera.value;
  return JSON.stringify({ yaw, pitch, distance, target, ortho: ortho.value, stretch: stretch.value, pixelsPerMicron: box.value ? pixelsPerMicron() : 0 });
});

let resize: ResizeObserver | null = null;
onMounted(() => {
  const broken = (error: unknown) => {
    console.error(error);
    problem.value = error instanceof Error ? error.message : String(error);
    state.value = "broken";
  };
  setUp().catch(broken);
  // The GPU may give up on a big chip: said, not left blank.
  canvas.value?.addEventListener("webglcontextlost", (event) => {
    event.preventDefault();
    broken(new Error("the GPU dropped the 3D view: too much for it? Zoom the 2D view in, or hide layers, and open 3D again"));
  });
  resize = new ResizeObserver(() => (fitted ? preset(fitted) : redraw()));
  if (box.value) resize.observe(box.value);
  redraw();
});
onBeforeUnmount(() => {
  resize?.disconnect();
  cancelAnimationFrame(frame);
  for (const solid of solids) {
    if (!solid || !gl) continue;
    gl.deleteBuffer(solid.buffer);
    gl.deleteVertexArray(solid.vao);
  }
  solids = [];
});
</script>

<template>
  <div id="flow-3d" class="three" :data-state="state" :data-camera="said" :data-drawn-layers="drawn.layers" :data-drawn-triangles="drawn.triangles">
    <div class="row bar">
      <button id="flow-3d-top" type="button" @click="preset('top')">Top</button>
      <button id="flow-3d-side" type="button" @click="preset('side')">Side</button>
      <button id="flow-3d-turned" type="button" title="Or double-click the view" @click="preset('three-quarter')">¾</button>
      <label title="The heights stretched, as the stack is a few microns on a die of many">heights × <input id="flow-3d-stretch" v-model.number="stretch" type="range" min="1" max="20" step="1" /> {{ stretch }}</label>
      <label><input id="flow-3d-ortho" v-model="ortho" type="checkbox" /> orthographic</label>
      <span class="spacer" />
      <span v-if="state === 'no-webgl'" class="bad">This browser has no WebGL2 to draw in 3D.</span>
      <span v-else-if="state === 'broken'" id="flow-3d-problem" class="bad">3D failed: {{ problem }}</span>
      <span v-else-if="state === 'loading'" id="flow-3d-loading" class="dim">Raising layers into solids: {{ raising.done }} of {{ raising.of }}…</span>
      <span v-else class="dim">{{ drawn.triangles }} triangles on {{ drawn.layers }} layers · drag to turn, right- or shift-drag to move, the wheel to zoom</span>
    </div>
    <div ref="box" class="canvas">
      <canvas ref="canvas" @mousedown="down" @mousemove="move" @mouseup="up" @mouseleave="up" @wheel.prevent="wheel" @dblclick="preset('three-quarter')" @contextmenu.prevent />
    </div>
  </div>
</template>

<style scoped>
.three {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  min-height: 0;
}
.row {
  display: flex;
  align-items: center;
  gap: 0.5rem;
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
.canvas {
  flex: 1;
  min-height: 0;
  position: relative;
  overflow: hidden;
  border: 1px solid #30363d;
}
canvas {
  position: absolute;
  inset: 0;
  cursor: grab;
}
input[type="range"] {
  width: 6rem;
  vertical-align: middle;
}
</style>
