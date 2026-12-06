<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, toRaw, watch } from "vue";

import { Project, Wave, version } from "../pkg/creda_web.js";
import AwsFpga from "./AwsFpga.vue";
import Flow from "./Flow.vue";
import { type BenchRun, type BreakHit, type SimInput, type SimState, Simulator } from "./sim";
import Breakpoints from "./Breakpoints.vue";
import { type Folder, allowed, download, hasFolders, pickFolder, readFolder, recall, remember, writeFolder } from "./storage";
import { type Snapshot, clearSnapshot, loadSnapshot, saveSnapshot } from "./session";
import Testbench from "./Testbench.vue";
import Console, { type ConsoleSetting } from "./Console.vue";
import BlockDesigner from "./BlockDesigner.vue";
import VerilogView from "./VerilogView.vue";
import BlocksPanel from "./BlocksPanel.vue";
import Splitter from "./Splitter.vue";

interface Status {
  module: string;
  tool: string;
  selection: string[];
  hover: string | null;
  message: string | null;
  wiring: boolean;
  machine: boolean;
  canUndo: boolean;
  canRedo: boolean;
  instances: number;
  wires: number;
  nets: number;
  revision: number;
  /// The instance the module is looked at as: the IDs of the instances
  /// from the top, or null for none.
  path: string[] | null;
  /// The names on the way there, the top's first.
  trail: { name: string; of: string }[];
  /// The ways in, where it is looked at as none.
  ways: { path: string[]; label: string }[];
}
interface TreeNode {
  name: string;
  of: string;
  path: string[];
  current: boolean;
  children: TreeNode[];
}
interface ModuleEntry {
  name: string;
  top: boolean;
  current: boolean;
  /// Imported from Verilog: a block to place, with no drawing.
  verilog: boolean;
}
interface PaletteEntry {
  tool: string;
  label: string;
  summary: string;
  group: string;
  /// A block with its parameters set, such as `nand3`: shown when it is
  /// looked for.
  preset: boolean;
}
interface Field {
  key: string;
  label: string;
  value: string;
  hint: string;
  choices: string[];
  fixed: boolean;
}
/// A pin a port or net is on, and which way its value goes through it.
interface Link {
  role: "drives" | "both" | "takes";
  text: string;
  id: string;
}
interface Properties {
  title: string;
  id: string;
  fields: Field[];
  /// Of a port or net: what it is connected to, what drives it first.
  links: Link[];
  /// Of a port or net: how many wires it is drawn as.
  wires: number;
}

/// How each way through a pin is said, in the list of connections.
const ROLE_WORDS: Record<Link["role"], string> = { drives: "driven by", both: "both ways", takes: "feeds" };
interface Problem {
  text: string;
  at: [number, number] | null;
}

const SHORTCUTS: [string, string][] = [
  ["?", "show or hide this list"],
  ["S", "select and move"],
  ["W", "draw a wire"],
  ["R", "turn what is selected, or what is being placed"],
  ["B, or a double click", "add a point to a wire, or remove a bend"],
  ["Enter, or a double click", "go into the selected instance of a module"],
  ["U", "go up, out of the instance"],
  ["Delete", "remove what is selected"],
  ["Enter", "end a wire in the open"],
  ["Escape, or the right button", "give up the wire, then the tool; with neither, close the panel on top"],
  ["drag from the palette", "put a block or a port on the sheet; R turns it on the way, Escape gives it up"],
  ["a state, from the palette", "into a module with nothing in it, makes it a state machine; W then draws a transition from state to state"],
  ["Shift with a press", "add to the selection, or take out"],
  ["Ctrl with a press", "take one out of the selection, or put it in"],
  ["drag on nothing", "a box: left to right selects what is wholly in it, right to left what it touches; Shift adds, Ctrl toggles"],
  ["Ctrl+A", "select everything in the module"],
  ["arrow keys", "move what is selected a grid step; with Shift, ten"],
  ["click in the palette", "pick a block up; press on the sheet to put it down, with Shift to keep it for another"],
  ["F", "show everything"],
  ["Ctrl+X, Ctrl+C, Ctrl+V", "cut or copy what is selected; paste it where the pointer is, in any module"],
  ["Ctrl+D", "duplicate what is selected, beside it"],
  ["the right button", "a menu for what is under it"],
  ["Ctrl+Z, Ctrl+Shift+Z", "undo, redo"],
  ["Ctrl+S", "save"],
  ["Ctrl+O", "open a folder"],
  ["wheel, or pinch", "zoom about the pointer"],
  ["two fingers on a trackpad", "move the sheet"],
  ["middle or right button drag, or Space with a drag", "move the sheet"],
];

const canvas = ref<HTMLCanvasElement | null>(null);
const zipInput = ref<HTMLInputElement | null>(null);
const verilogInput = ref<HTMLInputElement | null>(null);
// The Flow view, over the sheet: the LibreLane server's runs. `?flow=URL`
// opens it on that server.
const flowServer = new URLSearchParams(location.search).get("flow") ?? "";
const flowOpen = ref(flowServer !== "");
// Which of the Transform view's two: LibreLane's or the FPGA's, the
// one last open. `?aws=URL` opens the FPGA view on that agent.
const awsAgent = new URLSearchParams(location.search).get("aws") ?? "";
// `?awspoll=MS`: how often the AWS view looks again, if not every 15 s.
const awsPoll = Number(new URLSearchParams(location.search).get("awspoll")) || undefined;
const transformKind = ref<"librelane" | "aws">(awsAgent !== "" ? "aws" : (() => {
  try {
    return localStorage.getItem("creda.transform") === "aws" ? "aws" : "librelane";
  } catch {
    return "librelane";
  }
})());
if (awsAgent !== "") flowOpen.value = true;
function transformTo(kind: "librelane" | "aws") {
  transformKind.value = kind;
  try {
    localStorage.setItem("creda.transform", kind);
  } catch {
    // Not kept: LibreLane's next time.
  }
}
// The project's Verilog, sent from the Flow view as a run's files: the
// Verilog blocks of its `verilog/` folder, named as their files are.
// The simulation's run so far, for the AWS view to replay on an F2: its
// VCD and the top it simulates; nothing if the page is not simulating.
const simulationRun = async (): Promise<{ top: string; vcd: string } | null> => {
  if (!project || !simulator || !simulating.value) return null;
  return { top: project.top(), vcd: await simulator.vcd() };
};
const projectVerilog = (): Record<string, string> => {
  const found: Record<string, string> = {};
  for (const path of project?.all_files() ?? []) {
    if (/^verilog\/.*\.(v|sv|vh|svh)$/.test(path)) found[path.split("/").pop()!] = project?.file(path) ?? "";
  }
  return found;
};
/// The whole design as Verilog, as creda verilog writes it, its top, and
/// the top's inputs shown as clocks; or why it cannot be written.
const projectDesign = (): { top: string; verilog: string; clocks: string[] } | { error: string } | null => {
  if (!project) return null;
  try {
    return { top: project.top(), verilog: project.verilog(), clocks: JSON.parse(project.shown_clocks()) as string[] };
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) };
  }
};
const drawn = ref(false);
const zoom = ref(0);
const origin = ref<[number, number]>([0, 0]);
const items = ref(0);
// How long the last frame took to work out and paint, in milliseconds.
const paintTime = ref(0);
const status = ref<Status | null>(null);

// What is around the canvas. Rust is asked for it again only when the
// project or the selection has changed.
const projectName = ref("");
const dirty = ref(false);
const modules = ref<ModuleEntry[]>([]);
const tree = ref<TreeNode[]>([]);
// The tree of instances as rows, each with how deep it is.
const treeRows = computed(() => {
  const rows: { node: TreeNode; depth: number }[] = [];
  const walk = (nodes: TreeNode[], depth: number) => {
    for (const node of nodes) {
      rows.push({ node, depth });
      walk(node.children, depth + 1);
    }
  };
  walk(tree.value, 0);
  return rows;
});
const palette = ref<PaletteEntry[]>([]);
const properties = ref<Properties | null>(null);
const problems = ref<Problem[]>([]);
const newModule = ref("");
// Something the page itself has to say: a file that would not open, a
// save that worked.
const notice = ref<{ text: string; bad: boolean } | null>(null);
// Where the project is kept, if it is in a folder, and the folder used
// last time, which can be opened again.
const folder = ref<Folder | null>(null);
const lastFolder = ref<Folder | null>(null);

// ---- the page as it was left ----
// Kept in this browser a moment after each change, and put back when the
// page is opened again: the project with what was not saved, where the
// sheet was, the panels, and the run to the time it had reached.

const pageAsked = new URLSearchParams(location.search);
/// `?fresh`: what was kept is forgotten and the page starts as new; the
/// word is then taken out of the address, so that the next reload keeps
/// what is done from here.
const startFresh = pageAsked.has("fresh");
/// A page opened on a design of its own (`?project=`, `?grid=` and the
/// rest) neither puts back nor keeps: it is not one's own work.
const ownStart = ["project", "grid", "registers", "nested"].some((name) => pageAsked.has(name));
if (startFresh) {
  pageAsked.delete("fresh");
  const rest = pageAsked.toString();
  history.replaceState(null, "", `${location.pathname}${rest ? `?${rest}` : ""}${location.hash}`);
}
const keptPage: Promise<Snapshot | null> = startFresh ? clearSnapshot().then(() => null) : ownStart ? Promise.resolve(null) : loadSnapshot();
/// What is being put back, until it has been. Nothing is kept meanwhile.
let restoring: Snapshot | null = null;
/// Whether the page keeps itself: not when opened on a design of its
/// own, nor once it is starting afresh.
let keepAllowed = !ownStart;
/// Starting afresh, which has asked already whether to discard.
let forgetting = false;
/// The testbench last played, to play again when the run is put back.
let lastTestbench: { name: string; text: string } | null = null;
const folders = hasFolders();

// What is typed to find a block: any part of its name, or of what is
// said of it.
const paletteSearch = ref("");
// The palette in its groups, in the order Rust lists them. With nothing
// looked for, every block that is not a preset; with something, whatever
// has it in its name or in what is said of it, presets among them.
const groups = computed(() => {
  const wanted = paletteSearch.value.trim().toLowerCase();
  const shown = palette.value.filter((entry) => (wanted === "" ? !entry.preset : entry.label.toLowerCase().includes(wanted) || entry.summary.toLowerCase().includes(wanted)));
  const names = [...new Set(palette.value.map((entry) => entry.group))];
  return names.map((name) => ({ name, entries: shown.filter((entry) => entry.group === name) })).filter((group) => group.entries.length > 0);
});
const hint = computed(() => {
  const now = status.value;
  if (!now) {
    return "";
  }
  if (now.message) {
    return now.message;
  }
  if (notice.value) {
    return notice.value.text;
  }
  if (now.wiring) {
    return now.hover ? `connect to ${now.hover}` : "press for a corner, on a pin to connect, Enter to end here";
  }
  if (now.tool === "wire") {
    return now.hover ? `start at ${now.hover}` : "press on a pin or a wire to start";
  }
  if (now.tool !== "select") {
    const what = now.tool.replace("port:", "a port ");
    return draggingNow.value
      ? `let go on the sheet to put ${what} down; R turns it; Escape gives it up`
      : `press on the sheet to put ${what} down, with Shift to keep it for another; R turns it; Escape gives it up`;
  }
  if (now.selection.length === 1 && now.selection[0].startsWith("w_")) {
    return "drag a segment to move it; a double click adds a point, or on a bend removes it; Delete removes the wire";
  }
  return now.selection.length > 0
    ? `${now.selection.length} selected: drag or the arrow keys to move, R turns, Delete removes`
    : "drag on the sheet to select an area, Ctrl+A for everything; drag from the palette, or click it, to add a block";
});

// The project is Rust's. The page tells it what the pointer and keys
// did and asks it to draw, at most once a frame.
let project: Project | null = null;
let frame = 0;
let observer: ResizeObserver | null = null;
let seen = "";

/// What the run of the state machine on screen has been through, as it
/// was last given to the project.
let visitedShown = "null";

/// Counts paints while the block designer or the Verilog is open: each
/// reads the project again at each, so a change anywhere shows in it.
const paints = ref(0);

function paint() {
  frame = 0;
  if (designing.value || verilogOpen.value || blocksOpen.value) {
    paints.value += 1;
  }
  const context = canvas.value?.getContext("2d");
  if (!project || !context) {
    return;
  }
  const start = performance.now();
  items.value = project.draw(context, window.devicePixelRatio);
  paintTime.value = performance.now() - start;
  // What the wire under the pointer carries, as it is now.
  hoverSheet();
  if (asked > 0) {
    simLag.value = performance.now() - asked;
    asked = 0;
  }
  zoom.value = project.zoom();
  origin.value = [project.origin_x(), project.origin_y()];
  const now = JSON.parse(project.status()) as Status;
  status.value = now;
  const where = now.path === null ? "-" : now.path.join("/");
  // What a run of a state machine has been through shows in its
  // properties, and changes as the run goes on.
  const key = `${now.revision} ${now.module} ${where} ${now.selection.join(" ")} ${visitedShown}`;
  if (key !== seen) {
    seen = key;
    tree.value = JSON.parse(project.tree()) as TreeNode[];
    projectName.value = project.name;
    dirty.value = project.dirty();
    modules.value = JSON.parse(project.modules()) as ModuleEntry[];
    palette.value = JSON.parse(project.palette()) as PaletteEntry[];
    properties.value = JSON.parse(project.properties()) as Properties;
    // Open, the tables follow the machine as it is changed; on another
    // module, they close.
    if (tablesOpen.value) {
      tables.value = now.machine ? (JSON.parse(project.machine_tables()) as MachineTables | null) : null;
      tablesOpen.value = now.machine;
    }
    problems.value = JSON.parse(project.problems()) as Problem[];
    // The rows of the waveform are the probes of the top module.
    if (wave) {
      wave.set_probes(waveRows());
      // What is selected on the sheet is selected in the waveform, if
      // it has a row there.
      wave.select(project.selected_probe());
      void refreshWave();
    }
    // The circuit changed under a simulation: it starts again.
    if (simulating.value && project.circuit() !== simCircuit) {
      void openSim();
    } else if (simulating.value && where !== looking) {
      // Another level is on the sheet: its values are asked for.
      void look();
    }
  }
  drawn.value = true;
}

// ---- placing from the palette, by dragging ----

/// What is being dragged from the palette, until the button is let go.
let dragging: string | null = null;
/// Whether the drag has been over the sheet: let go without, back on
/// its entry, it was a click, and the block stays as the tool.
let reachedSheet = false;
const draggingNow = ref(false);

/// Where an event is on the sheet, if it is on it.
function onSheet(event: PointerEvent): [number, number] | null {
  const box = canvas.value?.getBoundingClientRect();
  if (!box) {
    return null;
  }
  const [x, y] = [event.clientX - box.left, event.clientY - box.top];
  return x >= 0 && y >= 0 && x < box.width && y < box.height ? [x, y] : null;
}

/// Pressed on an entry of the palette: it follows the pointer while it
/// is over the sheet, and is put down where it is let go. A click alone
/// puts nothing down.
function grab(name: string, event: PointerEvent) {
  if (event.button !== 0 || !project) {
    return;
  }
  event.preventDefault();
  (event.target as Element).releasePointerCapture?.(event.pointerId);
  closeMenu();
  dragging = name;
  draggingNow.value = true;
  reachedSheet = false;
  project.set_tool(name);
  project.pointer_away();
  window.addEventListener("pointermove", dragMove);
  window.addEventListener("pointerup", drop);
  window.addEventListener("pointercancel", drop);
  repaint();
}

function dragMove(event: PointerEvent) {
  // The right button pressed on the way gives it up. With the left held,
  // the browser tells of it as a move.
  if (event.buttons & 2 && dragging !== null) {
    project?.set_tool("select");
  }
  const at = onSheet(event);
  if (at) {
    reachedSheet = true;
    project?.pointer_move(...at);
  } else {
    project?.pointer_away();
  }
  repaint();
}

function drop(event: PointerEvent) {
  window.removeEventListener("pointermove", dragMove);
  window.removeEventListener("pointerup", drop);
  window.removeEventListener("pointercancel", drop);
  const name = dragging;
  dragging = null;
  draggingNow.value = false;
  if (!project || name === null) {
    return;
  }
  const at = event.type === "pointerup" ? onSheet(event) : null;
  // Escape, or the right button, may have given it up on the way.
  const still = (JSON.parse(project.status()) as { tool: string }).tool === name;
  // Let go on its own entry, never over the sheet: a click, and the
  // block stays as the tool, to be put down by a press on the sheet.
  const entry = (event.target as Element | null)?.closest?.("[data-tool]") as HTMLElement | null;
  const clicked = event.type === "pointerup" && !reachedSheet && entry?.dataset.tool === name;
  if (at && still) {
    project.pointer_move(...at);
    project.pointer_down(at[0], at[1], 0, false, false);
    project.pointer_up(at[0], at[1]);
  } else if (!(clicked && still)) {
    project.set_tool("select");
  }
  repaint();
}

function repaint() {
  if (frame === 0) {
    frame = requestAnimationFrame(paint);
  }
}

function size(): [number, number] {
  return [canvas.value?.clientWidth ?? 0, canvas.value?.clientHeight ?? 0];
}

function resize() {
  const element = canvas.value;
  const [width, height] = size();
  if (!element || width === 0 || height === 0) {
    return;
  }
  element.width = Math.round(width * window.devicePixelRatio);
  element.height = Math.round(height * window.devicePixelRatio);
  if (project) {
    project.resize(width, height);
  } else {
    // `?grid=50x40` opens a schematic of that many gates made by rule,
    // to see how a large one does.
    // `?registers=50x40` is the same with registers among them, every
    // net changing every cycle, to see how a large one simulates.
    const made = (name: string) => /^(\d+)x(\d+)$/.exec(new URLSearchParams(location.search).get(name) ?? "");
    // `?nested=4x5` is 2,000 blocks in three levels: that many groups
    // of that many leaves of a hundred.
    const [grid, registers, nested] = [made("grid"), made("registers"), made("nested")];
    // `?project=levels` opens a project kept with the application: a
    // design of three levels; `?project=counter`, the counter the page
    // once opened with. With none, it opens with the ALU demo.
    const kept = new URLSearchParams(location.search).get("project");
    project = grid
      ? Project.grid(Number(grid[1]), Number(grid[2]), width, height, Date.now())
      : registers
        ? Project.registers(Number(registers[1]), Number(registers[2]), width, height, Date.now())
        : nested
          ? Project.nested(Number(nested[1]), Number(nested[2]), width, height, Date.now())
          : kept
            ? Project.kept(kept, width, height, Date.now())
          : Project.demo(width, height, Date.now());
    const from = restoring ? projectFrom(restoring, width, height) : null;
    if (from) {
      project.free();
      project = from;
    }
  }
  repaint();
}

function say(text: string, bad = false) {
  notice.value = { text, bad };
}

/// Does something that Rust or the browser may refuse, and says why if
/// it does.
async function attempt(what: () => void | Promise<void>) {
  try {
    await what();
  } catch (error) {
    // Leaving a file dialog without choosing is not a failure.
    if (!(error instanceof DOMException && error.name === "AbortError")) {
      say(error instanceof Error ? error.message : String(error), true);
    }
  }
  repaint();
}

// ---- the canvas ----

/// A scroll with two fingers on a trackpad, not the notch of a mouse's
/// wheel: sideways, or in small steps of pixels. A notch is about 100.
function fromTrackpad(event: WheelEvent): boolean {
  return !event.ctrlKey && event.deltaMode === 0 && (event.deltaX !== 0 || Math.abs(event.deltaY) < 40);
}

/// How much a wheel event zooms: a pinch on a trackpad comes as small
/// steps with Ctrl, and is made as quick as a wheel's notch.
function zoomOf(event: WheelEvent): number {
  const rate = event.ctrlKey && Math.abs(event.deltaY) < 40 ? 0.01 : 0.002;
  return Math.exp(-event.deltaY * rate);
}

function wheel(event: WheelEvent) {
  if (fromTrackpad(event)) {
    project?.pan(-event.deltaX, -event.deltaY);
  } else {
    project?.wheel(event.offsetX, event.offsetY, zoomOf(event));
  }
  repaint();
}

/// Space held: a drag with the left button moves the sheet, for a
/// trackpad or a mouse with one button.
const spaceHeld = ref(false);

function down(event: PointerEvent) {
  waveFocus = false;
  (document.activeElement as HTMLElement | null)?.blur?.();
  (event.target as Element).setPointerCapture(event.pointerId);
  notice.value = null;
  const button = spaceHeld.value && event.button === 0 ? 1 : event.button;
  project?.pointer_down(event.offsetX, event.offsetY, button, event.shiftKey, event.ctrlKey || event.metaKey);
  // A button of what is being simulated is 1 while it is held down.
  const held = project?.held_input();
  if (held && sim.value?.inputs.some((each) => each.name === held)) {
    // With Alt, a button is typed on the sheet like any input.
    if (event.altKey) {
      typed = held;
    } else {
      holding = held;
      void attempt(() => setInput(held, "1"));
    }
  }
  repaint();
}

/// The input shown as a button that is held down, if one is.
let holding: string | null = null;
/// The input shown as a button pressed with Alt, to be typed.
let typed: string | null = null;

function move(event: PointerEvent) {
  project?.pointer_move(event.offsetX, event.offsetY);
  sheetPointer = event.buttons === 0 ? [event.offsetX, event.offsetY] : null;
  repaint();
}

/// What the top's ports have to say while simulating: each one's note,
/// and the names of its values, from the set its probe is written with.
const portHelp = computed(() => {
  void status.value;
  return JSON.parse(project?.port_help() ?? "{}") as Record<string, { note: string; names: [number, string][] }>;
});
/// Bits as a number, as text; empty where any is not known.
function valueOf(bits: string | null | undefined): string {
  return bits && /^[01]+$/.test(bits) && bits.length <= 52 ? String(parseInt(bits, 2)) : "";
}
/// The name of a port's value, if its set of names has one.
function nameOf(port: string, bits: string | null | undefined): string {
  const value = valueOf(bits);
  return portHelp.value[port]?.names.find(([each]) => String(each) === value)?.[1] ?? "";
}

/// Where the pointer rests on the sheet, no button down; null off it.
let sheetPointer: [number, number] | null = null;
/// While simulating, what the wire under the pointer carries, beside it:
/// a bus its range and its value in hex, in groups of two bytes
/// (`[31:0] ABCD 1234`); a bit its value.
const sheetHover = ref<{ x: number; y: number; left: boolean; name: string; width: number; value: string; text: string } | null>(null);
function hoverSheet() {
  const element = canvas.value;
  const found = simulating.value && sheetPointer && element && project ? (JSON.parse(project.carried_at(...sheetPointer)) as { name: string; width: number; bits: string; value: string; text: string } | null) : null;
  if (!found || !element || !sheetPointer) {
    if (sheetHover.value) sheetHover.value = null;
    return;
  }
  const [x, y] = sheetPointer;
  const next = { x: element.offsetLeft + x, y: element.offsetTop + y, left: x > element.clientWidth - 260, name: found.name, width: found.width, value: found.value, text: found.text };
  if (JSON.stringify(next) !== JSON.stringify(sheetHover.value)) sheetHover.value = next;
}
function leaveSheet() {
  sheetPointer = null;
  hoverSheet();
}

function up(event: PointerEvent) {
  project?.pointer_up(event.offsetX, event.offsetY);
  // A right click with the select tool asks for the menu.
  const asked = project?.context_menu();
  if (asked && asked !== "null") {
    openMenu(JSON.parse(asked) as Menu, event);
  }
  if (holding !== null) {
    const let_go = holding;
    holding = null;
    void attempt(() => setInput(let_go, "0"));
  }
  // A press on an input of what is being simulated changes it: one
  // bit turns over; a wider one, a clock, or one pressed with Alt, is
  // typed on the sheet.
  const pressed = project?.pressed_input() ?? typed;
  typed = null;
  const input = sim.value?.inputs.find((each) => each.name === pressed);
  if (input) {
    if (input.width === 1 && input.clock === null && !event.altKey) {
      pressInput(input);
    } else {
      openField(input, event);
    }
  }
  repaint();
}

// ---- the menu of a right click ----

/// An item does what its key does; null is a line between items.
type MenuItem = { label: string; key: string; ctrl: boolean; shift: boolean; shown: string; on: boolean } | null;
type Menu = { x: number; y: number; items: MenuItem[] };
const menu = ref<Menu | null>(null);

// ---- a state machine set out in tables ----

interface MachineTables {
  every_way: boolean;
  width: number;
  variables: string[];
  ways: string[];
  outputs: [string, number][];
  rows: { name: string; code: number; cells: { next: string; code: number; shows: number[] }[] }[];
  maps: { name: string; ones: number[]; dont_care: number[]; equation: string; least: boolean }[];
  unused: [number, string][];
  more_unused: number;
  encodings: [string, number, [number, number] | null][];
}
/// Whether the tables are open, and what they are now.
const tablesOpen = ref(false);
const tables = ref<MachineTables | null>(null);
/// The most ways of the inputs set out in the state table.
const MOST_WAYS = 32;

function toggleTables() {
  tablesOpen.value = !tablesOpen.value;
  tables.value = tablesOpen.value && project ? (JSON.parse(project.machine_tables()) as MachineTables | null) : null;
}

/// A code in binary, as wide as the state is.
function binary(code: number, width: number): string {
  return code.toString(2).padStart(width, "0");
}

/// What a row of the state table shows in a cell: the outputs, by name.
function shows(values: number[]): string {
  return (tables.value?.outputs ?? []).map(([name], place) => `${name}=${values[place]}`).join(" ");
}

/// The Gray code sequence of so many bits: 0, 1, 3, 2, ...
function grayOrder(bits: number): number[] {
  return Array.from({ length: 1 << bits }, (_, number) => number ^ (number >> 1));
}

/// A map set out: the variables down its side and across its top, each
/// in Gray order, and each cell 1, 0, or x for "don't care".
function kmap(map: MachineTables["maps"][number]) {
  const count = tables.value?.variables.length ?? 0;
  const across = Math.ceil(count / 2);
  const down = count - across;
  const ones = new Set(map.ones);
  const dontCare = new Set(map.dont_care);
  const value = (minterm: number) => (ones.has(minterm) ? "1" : dontCare.has(minterm) ? "x" : "0");
  return {
    side: (tables.value?.variables ?? []).slice(0, down).join(" "),
    top: (tables.value?.variables ?? []).slice(down).join(" "),
    columns: grayOrder(across).map((column) => binary(column, across)),
    rows: grayOrder(down).map((row) => ({
      label: down > 0 ? binary(row, down) : "",
      cells: grayOrder(across).map((column) => value((row << across) | column)),
    })),
  };
}
const menuBox = ref<HTMLElement | null>(null);

function openMenu(asked: Menu, event: PointerEvent) {
  menu.value = asked;
  // Kept on the sheet: moved left or up if it would go past an edge.
  void nextTick(() => {
    const box = menuBox.value;
    const sheet = (event.target as HTMLElement).getBoundingClientRect();
    if (box && menu.value) {
      const x = Math.max(0, Math.min(asked.x, sheet.width - box.offsetWidth - 4));
      const y = Math.max(0, Math.min(asked.y, sheet.height - box.offsetHeight - 4));
      menu.value = { ...asked, x, y };
      box.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    }
  });
}

function closeMenu() {
  menu.value = null;
}

function choose(item: NonNullable<MenuItem>) {
  closeMenu();
  if (project?.key(item.key, item.ctrl, item.shift)) {
    repaint();
  }
}

/// A press anywhere but on the menu puts it away.
function outsideMenu(event: PointerEvent) {
  if (menu.value && !menuBox.value?.contains(event.target as Node)) {
    closeMenu();
  }
}

/// Goes to the module at the end of a path of instances from the top.
function go(path: string[]) {
  void attempt(() => project?.go(path));
}

/// A double click on an instance of a module goes into it.
/// A double click on a wire does what B does: a point, or a bend gone.
function twice(event: MouseEvent) {
  if (status.value?.tool === "select" && project) {
    if (!project.double_click(event.offsetX, event.offsetY)) {
      project.pointer_move(event.offsetX, event.offsetY);
      project.key("b", false, false);
    }
    repaint();
  }
}

function keyUp(event: KeyboardEvent) {
  if (event.key === " ") spaceUp();
}
function spaceUp() {
  spaceHeld.value = false;
}

function key(event: KeyboardEvent) {
  // A panel that took the key for itself.
  if (event.defaultPrevented) {
    return;
  }
  const control = event.ctrlKey || event.metaKey;
  if (menu.value) {
    // Escape puts the menu away; up and down go through its items.
    if (event.key === "Escape") {
      event.preventDefault();
      closeMenu();
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const buttons = [...(menuBox.value?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
      const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const step = event.key === "ArrowDown" ? 1 : buttons.length - 1;
      buttons[(at + step) % buttons.length]?.focus();
      return;
    }
    if (event.key === "Enter" || event.key === " ") {
      return;
    }
    // Any other key does what it does, and the menu goes.
    closeMenu();
  }
  if (control && !event.altKey && (event.key === "s" || event.key === "o")) {
    event.preventDefault();
    void attempt(event.key === "s" ? save : openFolder);
    return;
  }
  // Alt+F: the File menu, as a desktop application has it.
  if (event.altKey && !control && (event.key === "f" || event.key === "F")) {
    event.preventDefault();
    void openFileMenu();
    return;
  }
  const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement || event.target instanceof HTMLTextAreaElement;
  if (typing || event.altKey) {
    return;
  }
  // Space held moves the sheet with a drag; not a press of the focused
  // button, nor a scroll of the page.
  if (event.key === " ") {
    event.preventDefault();
    spaceHeld.value = true;
    return;
  }
  if (event.key === "?") {
    event.preventDefault();
    keysOpen.value = !keysOpen.value;
    return;
  }
  // Escape gives up what is in hand on the sheet first; with nothing in
  // hand, it closes the panel opened last.
  if (event.key === "Escape" && !control) {
    const now = status.value;
    const inHand = now && (now.wiring || now.tool !== "select");
    if (!inHand && closeTopPanel()) {
      event.preventDefault();
      return;
    }
  }
  notice.value = null;
  // With the wave last pressed on, Delete takes the selected row's
  // probe away.
  if (waveFocus && (event.key === "Delete" || event.key === "Backspace") && selectedRow.value) {
    event.preventDefault();
    removeProbe();
    return;
  }
  // With the wave last pressed on, Z shows the time from the marker to
  // the cursor.
  if (waveFocus && !control && (event.key === "z" || event.key === "Z")) {
    event.preventDefault();
    zoomToSpan();
    return;
  }
  // With the wave last pressed on, Ctrl+Z takes back an input set there.
  if (waveFocus && control && !event.shiftKey && event.key === "z" && (sim.value?.undo ?? 0) > 0) {
    event.preventDefault();
    undoFrom();
    return;
  }
  if (project?.key(event.key, control, event.shiftKey)) {
    event.preventDefault();
    repaint();
  }
}

function tool(name: string) {
  project?.set_tool(name);
  repaint();
}

function act(what: "undo" | "redo" | "fit") {
  project?.[what]();
  repaint();
}

/// Fit: the schematic on screen, out from under whatever is over it (the
/// Transform view, the Testbench, the Verilog, the block designer), and
/// all of it in view. A run being simulated goes on, its values on it.
/// The whole module in view, as F does; the panels stay as they are.
function fit() {
  act("fit");
}

// ---- around the canvas ----

/// Why the last value typed in a property was refused, under its field
/// (by the selection and the field's key), until a value is given again
/// or the selection changes. Not cleared as each key is typed: drawing
/// the field again would put back its old value over what is typed.
const fieldError = ref<{ id: string; key: string; text: string } | null>(null);
watch(
  () => properties.value?.id,
  () => (fieldError.value = null),
);

function setField(field: Field, event: Event) {
  const input = event.target as HTMLInputElement | HTMLSelectElement;
  if (!project || !properties.value || input.value === field.value) {
    return;
  }
  notice.value = null;
  fieldError.value = null;
  if (!project.set(properties.value.id, field.key, input.value)) {
    // Refused: the field shows again what is so, and why beside it.
    input.value = field.value;
    const said = (JSON.parse(project.status()) as { message: string | null }).message;
    fieldError.value = { id: properties.value.id, key: field.key || field.label, text: said ?? "not taken" };
  } else if (field.key === "new-param") {
    input.value = "";
  }
  repaint();
}

function showModule(name: string) {
  // A Verilog block has no drawing: its pins are arranged instead.
  if (modules.value.find((entry) => entry.name === name)?.verilog) {
    designing.value = name;
    return;
  }
  void attempt(() => project?.show_module(name));
}

function addModule() {
  void attempt(() => {
    project?.add_module(newModule.value);
    newModule.value = "";
  });
}

function removeModule(name: string) {
  void attempt(() => project?.remove_module(name));
}

function setTop(name: string) {
  void attempt(() => project?.set_top(name));
}

function rename(event: Event) {
  if (project) {
    project.name = (event.target as HTMLInputElement).value;
    (event.target as HTMLInputElement).value = project.name;
    seen = "";
    repaint();
  }
}

function lookAt(problem: Problem) {
  if (problem.at) {
    project?.look_at(problem.at[0], problem.at[1]);
    repaint();
  }
}

/// Selects what a connection in the properties is on, and shows it.
function goTo(link: Link) {
  project?.go_to(link.id);
  repaint();
}

// ---- the simulator ----

// While Simulate is on, the project's top module is run in a worker, and
// what its ports and nets carry is drawn on the sheet. An input changed
// is a message to the worker, and its answer is the next frame.
let simulator: Simulator | null = null;

// ---- the testbench ----

const benchOpen = ref(false);
/// Changes when another project is on screen, for the panel to read its
/// testbenches again.
const benchVersion = ref(0);
const benchResult = ref<{ run: BenchRun } | { error: string } | null>(null);
const benchBusy = ref(false);
/// The latest time a testbench may reach without `$finish`.
const BENCH_LIMIT = 100_000_000;

/// Plays a testbench from time zero, simulating first if need be: its
/// run is then what the waveform and the sheet show.
async function runBench(name: string, text: string) {
  lastTestbench = { name, text };
  benchBusy.value = true;
  try {
    if (!simulating.value) {
      await toggleSim();
    }
    if (!simulator || !simulating.value) {
      benchResult.value = { error: simError.value || "the project cannot be simulated" };
      return;
    }
    running.value = false;
    const { run, state } = await simulator.testbench(name, text, BENCH_LIMIT);
    benchResult.value = { run };
    // Its own wires and regs, kept once `$dumpvars` named it: rows after
    // the design's, by the testbench's name and theirs.
    benchRows.value = run.watched.map(([each]) => ({ probe: `${WATCHED}${each}`, name: `${run.module}.${each}`, radix: "hex" }));
    wave?.set_probes(waveRows());
    // What `$dumpvars` named, the waveform's probes in place of those
    // there were.
    if (run.dumps.length > 0 && project) {
      try {
        const made = JSON.parse(project.probe_dumps(JSON.stringify(run.dumps))) as { probes: number; left_out: number };
        wave?.set_probes(waveRows());
        dirty.value = project.dirty();
        say(`$dumpvars: ${made.probes} probes${made.left_out > 0 ? `, ${made.left_out} more left out` : ""}`);
      } catch (error) {
        say(`$dumpvars: ${error instanceof Error ? error.message : String(error)}`, true);
      }
    }
    wave?.clear_cursor();
    wave?.fit();
    show(state);
    // Fitted again once the waveform has the room it is given, and what
    // it then shows asked for.
    await laidOut();
    wave?.fit();
    void refreshWave();
  } catch (error) {
    benchResult.value = { error: error instanceof Error ? error.message : String(error) };
  } finally {
    benchBusy.value = false;
  }
}

/// The waveform's cursor at a time of the run, and the sheet then.
function benchAt(time: number) {
  if (!wave) {
    return;
  }
  wave.cursor_at(time);
  paintWave();
  void showValues();
  void refreshWave();
}

// ---- the serial console ----

/// The console's window, what it has shown, how many bytes of what the
/// worker read that is, and how it was last attached (to attach it again
/// when the simulation opens again).
const consoleOpen = ref(false);
const consoleText = ref("");
let consoleSeen = 0;
let consoleSetting: ConsoleSetting | null = null;
let consoleReading = false;

/// What the console read since last asked, added to what it shows.
async function readConsole(state: SimState | null) {
  const attached = state?.console;
  if (!attached || !simulator || consoleReading) {
    return;
  }
  // Fewer than seen: read again from the start, after a reset.
  if (attached.length < consoleSeen) {
    consoleSeen = 0;
    consoleText.value = "";
  }
  if (attached.length === consoleSeen) {
    return;
  }
  consoleReading = true;
  try {
    const more = await simulator.consoleRead(consoleSeen);
    consoleSeen += [...more].length;
    consoleText.value += more;
  } finally {
    consoleReading = false;
  }
  // More came while that was on its way.
  if ((sim.value?.console?.length ?? 0) > consoleSeen) {
    void readConsole(sim.value);
  }
}

async function attachConsole(setting: ConsoleSetting) {
  if (!simulator) {
    return;
  }
  consoleSetting = setting;
  consoleSeen = 0;
  consoleText.value = "";
  show(await simulator.console(setting.tx, setting.rx, setting.cycles));
}

async function detachConsole() {
  consoleSetting = null;
  if (simulator) {
    show(await simulator.console("", "", 0));
  }
}

async function sendConsole(text: string) {
  if (simulator) {
    show(await simulator.consoleSend(text));
  }
}

/// A testbench's own wires and regs its run kept, as rows of the
/// waveform after the design's probes: never the project's, and gone
/// when the run is. Asked for by `tb:` and the name.
const WATCHED = "tb:";
const benchRows = ref<{ probe: string; name: string; radix: string }[]>([]);
/// The waveform's rows: the top module's probes, then those.
function waveRows(): string {
  const probes = JSON.parse(project?.probes() ?? "[]") as unknown[];
  const own = benchRows.value.map((row) => ({ probe: row.probe, of: row.probe, name: row.name, radix: row.radix }));
  return JSON.stringify([...probes, ...own]);
}

/// While the Testbench panel is open with its run in the waveform, the
/// modules and the schematic are put away and the waveform takes their
/// room; the simulation's controls stay, on the right.
const benchFocus = computed(() => benchOpen.value && simulating.value && benchWaves.value);
// The waveform fitted to its new room as it is given it, or gives it back.
watch(benchFocus, async () => {
  await laidOut();
  wave?.fit();
  void refreshWave();
});
/// Once what changed is laid out and the canvases told their sizes.
async function laidOut() {
  await nextTick();
  await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
}

/// Whether the waveform pane shows a testbench's run, as ticked in the
/// Testbench panel; remembered in this browser. Unticked, the pane is
/// hidden while the panel is open, and the run is still kept.
const benchWaves = ref(remembered("creda-bench-waves") !== "0");
function remembered(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
async function setBenchWaves(shown: boolean) {
  benchWaves.value = shown;
  try {
    localStorage.setItem("creda-bench-waves", shown ? "1" : "0");
  } catch {
    // Not remembered; it holds for now.
  }
  if (shown) {
    await laidOut();
    wave?.fit();
    void refreshWave();
  }
}

function benchChanged() {
  dirty.value = project?.dirty() ?? false;
}
const simulating = ref(false);
const sim = ref<SimState | null>(null);
// Why the project cannot be simulated as it is, if it cannot.
const simError = ref("");
// From an input changed by hand to the frame that showed what came of
// it, in milliseconds.
const simLag = ref(0);
// The circuit the worker has, as the text Rust gives for it, and whether
// a newer one is on its way.
let simCircuit = "";
// The level the worker was last asked to give the values of: its path,
// or "-" for none.
let looking = "";
let opening = false;
let asked = 0;

function show(state: SimState | null) {
  sim.value = state;
  // The run they were of is gone: a testbench's own rows with it.
  if (benchRows.value.length > 0 && !state?.watched) {
    benchRows.value = [];
    wave?.set_probes(waveRows());
  }
  void readConsole(state);
  if (!state) {
    project?.clear_values();
    sheetTime.value = null;
  }
  void showValues();
  repaint();
  void refreshWave();
}

// The time whose values are on the sheet, when that is not now: the
// waveform's cursor, where it is anywhere but the present.
const sheetTime = ref<number | null>(null);
/// A time as the page writes it: in hex, upper case, as the waveform's
/// axis writes it.
const inHex = (time: number) => Math.round(time).toString(16).toUpperCase();
let showing = 0;

/// Tells the worker which level is on the sheet, and shows what it
/// answers. A module looked at as no instance has no values.
async function look() {
  if (!project || !simulator || !sim.value || simError.value) {
    return;
  }
  const path = project.sim_path() ?? null;
  looking = path ?? "-";
  if (path === null) {
    project.clear_values();
    repaint();
    return;
  }
  try {
    const state = await simulator.look(path);
    // While a run is going its own messages show where it has got to.
    if (!running.value) {
      show(state);
    }
  } catch {
    // The simulation went away under the request.
  }
}

/// Puts values on the sheet: what the signals carry now, or, with the
/// waveform's cursor in the past, what they carried then.
async function showValues() {
  const state = sim.value;
  if (!state || !project || !simulator) {
    return;
  }
  // What the worker sent is of one level. If another is on the sheet
  // now, or none, it is not drawn; the values asked for are on their
  // way.
  if (project.sim_path() !== state.look) {
    project.clear_values();
    repaint();
    return;
  }
  const mine = ++showing;
  const cursor = waveStatus.value?.cursor ?? null;
  if (cursor === null || cursor >= state.time) {
    sheetTime.value = null;
    visitedShown = JSON.stringify(state.visited ?? null);
    project.set_visited(visitedShown);
    project.set_values(JSON.stringify(state.values));
  } else {
    let then: Record<string, string>;
    try {
      then = await simulator.at(cursor);
    } catch {
      return;
    }
    // Something newer was asked for while this was on its way.
    if (mine !== showing || !project) {
      return;
    }
    sheetTime.value = cursor;
    project.set_values(JSON.stringify(then));
  }
  repaint();
}

/// Back to the present: the cursor goes, and the sheet is live.
function backToNow() {
  wave?.clear_cursor();
  paintWave();
  void showValues();
  void refreshWave();
}

/// Starts the simulation, or starts it again for the circuit as it now
/// is, keeping what each input was given.
async function openSim() {
  if (!project || opening) {
    return;
  }
  opening = true;
  try {
    if (!simulator) {
      simulator = new Simulator();
      simulator.onRun = (state, rate, stopped, error, hit) => {
        if (!simulating.value) {
          return;
        }
        simRate.value = rate;
        if (stopped) {
          running.value = false;
          if (hit) atBreak(hit);
          else say(error ?? "the run stopped", true);
        }
        show(state);
      };
      simulator.onHit = atBreak;
    }
    running.value = false;
    const circuit = project.circuit();
    const paths = project.all_files();
    const texts = paths.map((path) => project?.file(path) ?? "");
    const keep = (sim.value?.inputs ?? []).filter((input) => input.keep !== null).map((input): [string, string] => [input.name, input.keep as string]);
    simCircuit = circuit;
    try {
      // As the project says it powers up, the first time.
      show(await simulator.open(paths, texts, sim.value?.zero ?? project?.powers_up_zero() ?? false, keep));
      simError.value = "";
      // The breakpoints, given to the simulator as it now is.
      breakHit.value = null;
      simGeneration.value += 1;
      // An input shown as a clock is one from the start.
      for (const name of JSON.parse(project.shown_clocks()) as string[]) {
        const input = sim.value?.inputs.find((each) => each.name === name);
        if (input && input.clock === null) {
          await control({ kind: "clock", input: name, period: 10 });
        }
      }
      // An input with a value at the start has it, unless it is kept
      // from before. After the clocks: with a clock, setting an input
      // does not move time on, so the run still starts at 0.
      for (const [name, value] of JSON.parse(project.shown_starts()) as [string, string][]) {
        const input = sim.value?.inputs.find((each) => each.name === name);
        if (input && input.clock === null && !keep.some(([kept]) => kept === name)) await setInput(name, value);
      }
      // A console attached before keeps reading the simulation opened
      // again.
      if (consoleSetting && sim.value && !sim.value.console) {
        try {
          show(await simulator.console(consoleSetting.tx, consoleSetting.rx, consoleSetting.cycles));
        } catch {
          consoleSetting = null;
        }
      }
      // A simulation opens looking at the top.
      looking = "";
      if (project.sim_path() !== "") {
        void look();
      }
    } catch (error) {
      // Not a circuit as it stands. The sheet shows no values, and the
      // next change to it is tried again.
      simError.value = error instanceof Error ? error.message : String(error);
      project.clear_values();
      repaint();
    }
  } finally {
    opening = false;
  }
  // Changed again while that was on its way.
  if (simulating.value && project && project.circuit() !== simCircuit) {
    await openSim();
  }
}

async function toggleSim() {
  simulating.value = !simulating.value;
  if (simulating.value) {
    sim.value = null;
    await openSim();
  } else {
    simError.value = "";
    running.value = false;
    show(null);
    await simulator?.close();
  }
}

// Whether a run is going, how fast in cycles a second, and what the
// controls are set to.
const running = ref(false);
const simRate = ref(0);
const runSpeed = ref(10);
/// Breakpoints: whether their panel is open, the one that last stopped a
/// run, and the simulator's starts, each of which is given them.
const breaksOpen = ref(false);
const breakHit = ref<BreakHit | null>(null);
/// The breakpoints, as the page keeps them: given to each simulator, and
/// put back with the page.
const breakList = ref<{ signal: string; condition: string; enabled: boolean }[]>([]);
const simGeneration = ref(0);
function atBreak(hit: BreakHit) {
  breakHit.value = hit;
  breaksOpen.value = true;
  say(`Stopped at a breakpoint: ${hit.signal} ${hit.condition}, ${hit.signal} = ${hit.value}, at time ${inHex(hit.time)}`);
}
const manyCycles = ref(100);

/// Asks the worker for something that ends a run in hand, and shows
/// what came of it.
async function control(body: Parameters<Simulator["ask_for"]>[0]) {
  if (!simulator || !simulating.value) {
    return;
  }
  const starting = body.kind === "run";
  try {
    const state = await simulator.ask_for(body);
    running.value = starting;
    show(state);
  } catch (error) {
    running.value = false;
    throw error;
  }
}

/// Makes an input a clock, or a clock a plain input at 0 again.
function toggleClock(input: SimInput) {
  void attempt(() => (input.clock === null ? control({ kind: "clock", input: input.name, period: 10 }) : setInput(input.name, "0")));
}

// ---- a value typed on the sheet ----

/// The field over an input on the sheet: which input, where, what is
/// typed, why it was refused, and whether it is a clock's period.
interface SheetField {
  name: string;
  x: number;
  y: number;
  text: string;
  error: string;
  clock: boolean;
}
const sheetField = ref<SheetField | null>(null);
const sheetFieldInput = ref<HTMLInputElement | null>(null);

/// Opens the field over an input's symbol, holding its value (or its
/// period, if it is a clock), all of it selected.
async function openField(input: SimInput, event: PointerEvent) {
  const place = project?.input_at(input.name) ?? [];
  const [x, y] = place.length === 2 ? [place[0], place[1]] : [event.offsetX, event.offsetY];
  sheetField.value = {
    name: input.name,
    x,
    y,
    text: input.clock !== null ? String(input.clock) : (input.text ?? ""),
    error: "",
    clock: input.clock !== null,
  };
  await nextTick();
  sheetFieldInput.value?.focus();
  sheetFieldInput.value?.select();
}

/// Where each input is on the sheet, as JSON, for those who look: read
/// again whenever the sheet is drawn.
function inputPlaces(): string {
  void status.value;
  const places: Record<string, number[]> = {};
  for (const input of sim.value?.inputs ?? []) {
    places[input.name] = Array.from(project?.input_at(input.name) ?? []);
  }
  return JSON.stringify(places);
}

function closeField() {
  sheetField.value = null;
}

/// Enter: the value given; if it is refused, the field stays, saying why.
async function commitField() {
  const field = sheetField.value;
  if (!field) {
    return;
  }
  try {
    if (field.clock) {
      await control({ kind: "clock", input: field.name, period: Number(field.text) });
    } else {
      await setInput(field.name, field.text);
    }
    sheetField.value = null;
  } catch (error) {
    if (sheetField.value === field) {
      field.error = error instanceof Error ? error.message : String(error);
      await nextTick();
      sheetFieldInput.value?.focus();
    }
  }
}

/// A press elsewhere leaves the input as it was, unless the field is
/// saying why what was typed was refused: then it waits to be put right
/// or let go with Escape.
function fieldBlurred() {
  if (sheetField.value && !sheetField.value.error) {
    sheetField.value = null;
  }
}

// ---- an input set in the waveform, from a time ----

/// The field over an input's row in the waveform: which input, from
/// what time, where, what is typed, why it was refused, and whether it
/// is a clock's period.
interface WaveField {
  name: string;
  time: number;
  x: number;
  y: number;
  text: string;
  error: string;
  clock: boolean;
}
const waveField = ref<WaveField | null>(null);
const waveFieldInput = ref<HTMLInputElement | null>(null);

/// Bits, the most significant first, as they can be typed back.
function typedBack(bits: string): string {
  if (bits.length === 1) return bits;
  if (/[xz]/.test(bits)) return `0b${bits}`;
  return `0x${BigInt(`0b${bits}`).toString(16)}`;
}

/// A double click on the plot: on an input's row, the field to set it
/// from the time there, holding what it was then.
async function waveTwice(event: MouseEvent) {
  if (!wave || !simulator || !sim.value) return;
  const found = wave.place_at(event.offsetX, event.offsetY);
  if (!found) return;
  const place = JSON.parse(found) as { probe: string; of: string; name: string; time: number; top: number };
  const input = sim.value.inputs.find((each) => each.id === place.of);
  if (!input) {
    say(`\`${place.name}\` is not an input of the top module: only those are set from a time`, true);
    return;
  }
  const canvas = event.target as HTMLCanvasElement;
  const then = await simulator.at(place.time);
  waveField.value = {
    name: input.name,
    time: place.time,
    x: canvas.offsetLeft + event.offsetX,
    y: canvas.offsetTop + place.top,
    text: input.clock !== null ? String(input.clock) : typedBack(then[input.id] ?? input.bits ?? "0"),
    error: "",
    clock: input.clock !== null,
  };
  await nextTick();
  waveFieldInput.value?.focus();
  waveFieldInput.value?.select();
}

/// Enter: the input set from that time, and the run played again; if it
/// is refused, the field stays, saying why.
async function commitWaveField() {
  const field = waveField.value;
  if (!field) return;
  try {
    running.value = false;
    if (field.clock) {
      await control({ kind: "clock-from", input: field.name, time: field.time, period: Number(field.text) });
    } else {
      await control({ kind: "from", input: field.name, time: field.time, value: field.text });
    }
    waveField.value = null;
  } catch (error) {
    if (waveField.value === field) {
      field.error = error instanceof Error ? error.message : String(error);
      await nextTick();
      waveFieldInput.value?.focus();
    }
  }
}

function waveFieldBlurred() {
  if (waveField.value && !waveField.value.error) waveField.value = null;
}

/// The last input set from a time taken back, the run played again.
function undoFrom() {
  void attempt(() => control({ kind: "unfrom" }));
}

function setPeriod(input: SimInput, event: Event) {
  const field = event.target as HTMLInputElement;
  void attempt(async () => {
    try {
      await control({ kind: "clock", input: input.name, period: Number(field.value) });
    } catch (error) {
      field.value = String(input.clock ?? "");
      throw error;
    }
  });
}

/// A run does not go on behind a page that is not looked at.
function hidden() {
  if (document.hidden && running.value) {
    void attempt(() => control({ kind: "pause" }));
  }
}

async function setInput(name: string, value: string) {
  if (!simulator || !simulating.value) {
    return;
  }
  asked = performance.now();
  // A change by hand ends a run in hand, as any request does.
  running.value = false;
  show(await simulator.set(name, value));
}

/// Shows a value in a field, unless the field is being typed in: an
/// answer from the worker must not take away what a hand is writing.
const vShown = {
  mounted: (field: HTMLInputElement, binding: { value: string | null }) => {
    field.value = binding.value ?? "";
  },
  updated: (field: HTMLInputElement, binding: { value: string | null }) => {
    if (document.activeElement !== field) {
      field.value = binding.value ?? "";
    }
  },
};

/// An input pressed: one bit turns over, more are typed in the panel.
function pressInput(input: SimInput) {
  if (input.clock !== null) {
    // A clock is not turned over by hand; its button in the panel
    // stops it.
    return;
  }
  if (input.width === 1) {
    void attempt(() => setInput(input.name, input.bits === "1" ? "0" : "1"));
  } else {
    document.querySelector<HTMLInputElement>(`#sim [data-input="${input.name}"] input`)?.select();
  }
}

function typeInput(input: SimInput, event: Event) {
  const field = event.target as HTMLInputElement;
  void attempt(async () => {
    try {
      await setInput(input.name, field.value);
    } catch (error) {
      field.value = input.text ?? "";
      throw error;
    }
  });
}

// ---- the waveform ----

// Under the sheet while simulating: a row for each probe of the top
// module, against time. The history is the worker's; the wave says what
// it needs, the worker answers, and the answer is drawn.
interface WaveRow {
  probe: string;
  of: string;
  name: string;
  radix: string;
  open: boolean;
  value: string | null;
}
interface WaveStatus {
  from: number;
  scale: number;
  end: number;
  cursor: number | null;
  marker: number | null;
  selected: string | null;
  rows: WaveRow[];
}
const waveCanvas = ref<HTMLCanvasElement | null>(null);
const waveStatus = ref<WaveStatus | null>(null);
/// The width of the waveform's canvas, as last sized: the plot is this
/// less the names, 130 pixels.
const waveWidth = ref(0);
/// The times shown, from the left of the plot to its right.
function waveSpan(): { from: number; to: number } | null {
  const status = waveStatus.value;
  const plot = waveWidth.value - 130;
  if (!status || plot <= 0 || status.scale <= 0) return null;
  return { from: status.from, to: status.from + plot / status.scale };
}
/// The slider's thumb, as parts of the whole run: where it starts and how
/// much of it is shown.
const waveThumb = computed(() => {
  const span = waveSpan();
  const end = waveStatus.value?.end ?? 0;
  if (!span || end <= 0) return null;
  const from = Math.min(Math.max(span.from / end, 0), 1);
  const to = Math.min(Math.max(span.to / end, from), 1);
  return { left: from * 100, width: Math.max((to - from) * 100, 0.5) };
});
const waveHeight = ref(Number(remembered("creda-wave-height")) || 190);
/// The most the waveform may be: three quarters of the window.
const waveMost = () => Math.max(120, Math.round(window.innerHeight * 0.75));

// ---- the sidebars: sized by their dividers, folded away by a double
// click on them; remembered in this browser ----

const leftWidth = ref(Number(remembered("creda-left-width")) || 200);
const leftFolded = ref(remembered("creda-left-folded") === "1");
const rightWidth = ref(Number(remembered("creda-right-width")) || 260);
const rightFolded = ref(remembered("creda-right-folded") === "1");
function keep(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // Not kept; it holds for now.
  }
}
watch(leftFolded, (folded) => keep("creda-left-folded", folded ? "1" : null));
watch(rightFolded, (folded) => keep("creda-right-folded", folded ? "1" : null));
const waveItems = ref(0);
// For measuring: how long the last drawing of the waveform took, how
// long the worker's last answer took from being asked to being drawn,
// both in milliseconds, and how many answers there have been.
const wavePaint = ref(0);
const waveAnswer = ref(0);
const waveAnswers = ref(0);
let wave: Wave | null = null;
/// The label beside the pointer resting on the plot: the row under it,
/// the time there, and its value in hex; where on the page, and whether
/// it goes left of the pointer, near the right edge.
const waveHover = ref<{ x: number; y: number; left: boolean; name: string; time: number; value: string | null; text: string } | null>(null);
let waveObserver: ResizeObserver | null = null;
// Whether a request is with the worker, and whether the view has
// changed since it was made.
let asking = false;
let stale = false;
// Whether the keys go to the wave: it was the last thing pressed on.
let waveFocus = false;

const selectedRow = computed(() => waveStatus.value?.rows.find((row) => row.probe === waveStatus.value?.selected) ?? null);

function paintWave() {
  const context = waveCanvas.value?.getContext("2d");
  if (!wave || !context) {
    return;
  }
  const began = performance.now();
  waveItems.value = wave.draw(context, window.devicePixelRatio);
  wavePaint.value = performance.now() - began;
  const before = waveStatus.value;
  const now = JSON.parse(wave.status()) as WaveStatus;
  waveStatus.value = now;
  // The cursor moved: the sheet shows that instant.
  if (now.cursor !== (before?.cursor ?? null)) {
    void showValues();
  }
}

/// Asks the worker for what the wave now shows, and draws the answer.
/// One request at a time: a view that moves while one is out is asked
/// for again when it comes back.
async function refreshWave() {
  if (!wave || !simulator || !sim.value || simError.value) {
    paintWave();
    return;
  }
  if (asking) {
    stale = true;
    return;
  }
  asking = true;
  try {
    do {
      stale = false;
      // Drawn at once with what is known, so the view moves with the
      // hand; the answer fills it in a moment later.
      paintWave();
      const asked = performance.now();
      const answer = await simulator.window(wave.request());
      wave?.set_window(answer);
      paintWave();
      waveAnswer.value = performance.now() - asked;
      waveAnswers.value += 1;
    } while (stale && wave);
  } catch {
    // The simulation went away under the request; there is nothing to
    // draw until it is back.
  } finally {
    asking = false;
  }
}

function resizeWave() {
  const element = waveCanvas.value;
  if (!element || element.clientWidth === 0 || element.clientHeight === 0) {
    return;
  }
  const { clientWidth: width, clientHeight: height } = element;
  waveWidth.value = width;
  element.width = Math.round(width * window.devicePixelRatio);
  element.height = Math.round(height * window.devicePixelRatio);
  if (wave) {
    wave.resize(width, height);
  } else {
    wave = new Wave(width, height);
    wave.set_probes(waveRows());
  }
  void refreshWave();
}

// The canvas is there only while simulating.
watch(simulating, async (on) => {
  await nextTick();
  waveObserver?.disconnect();
  waveObserver = null;
  if (on && waveCanvas.value) {
    waveObserver = new ResizeObserver(resizeWave);
    waveObserver.observe(waveCanvas.value);
    resizeWave();
  } else {
    wave?.free();
    wave = null;
    waveStatus.value = null;
  }
});

function waveDown(event: PointerEvent) {
  waveHover.value = null;
  (document.activeElement as HTMLElement | null)?.blur?.();
  (event.target as Element).setPointerCapture(event.pointerId);
  waveFocus = true;
  wave?.pointer_down(event.offsetX, event.offsetY, event.shiftKey);
  void refreshWave();
}

function waveMove(event: PointerEvent) {
  if (event.buttons !== 0) {
    waveHover.value = null;
    wave?.pointer_move(event.offsetX, event.offsetY);
    void refreshWave();
  } else {
    hoverWave(event);
  }
}

/// The pointer resting on the plot: the value of the row under it, in
/// hex, as the row is drawn there. Where the row changes more often than
/// can be shown, it says so. Nothing off the rows, and while the field to
/// set an input is open.
function hoverWave(event: PointerEvent) {
  const found = waveField.value ? undefined : wave?.hover_at(event.offsetX, event.offsetY);
  if (!found) {
    waveHover.value = null;
    return;
  }
  const at = JSON.parse(found) as { name: string; time: number; bits: number; hex: string | null };
  const canvas = event.target as HTMLCanvasElement;
  waveHover.value = {
    x: canvas.offsetLeft + event.offsetX,
    y: canvas.offsetTop + event.offsetY,
    left: event.offsetX > canvas.clientWidth - 240,
    name: at.name,
    time: at.time,
    value: at.hex,
    text: `${at.hex ?? "changes too often to show: zoom in"} @ ${at.time.toString(16).toUpperCase()}`,
  };
}

// ---- the slider over the time axis ----
// The whole bar is the whole run; the thumb is what the plot shows. A
// drag of the thumb moves the view, a drag of either end of it zooms,
// and a press on the bar beside it takes the thumb there.

let sliderDrag: { mode: "move" | "from" | "to"; x: number; from: number; to: number; width: number } | null = null;

function sliderDown(event: PointerEvent) {
  const span = waveSpan();
  const end = waveStatus.value?.end ?? 0;
  if (!wave || !span || end <= 0) return;
  const track = event.currentTarget as HTMLElement;
  track.setPointerCapture(event.pointerId);
  waveHover.value = null;
  const part = (event.target as HTMLElement).dataset.part;
  let { from, to } = span;
  if (part !== "thumb" && part !== "from" && part !== "to") {
    // Beside the thumb: centred where pressed, then dragged from there.
    const box = track.getBoundingClientRect();
    const at = ((event.clientX - box.left) / box.width) * end;
    const half = (to - from) / 2;
    from = at - half;
    to = at + half;
    wave.show_span(from, to);
    void refreshWave();
  }
  const mode = part === "from" || part === "to" ? part : "move";
  sliderDrag = { mode, x: event.clientX, from, to, width: track.clientWidth };
}

function sliderMove(event: PointerEvent) {
  const end = waveStatus.value?.end ?? 0;
  if (!wave || !sliderDrag || end <= 0) return;
  const drag = sliderDrag;
  const by = ((event.clientX - drag.x) / Math.max(drag.width, 1)) * end;
  // No nearer than the waveform goes: 200 pixels to a time unit.
  const least = Math.max((waveWidth.value - 130) / 200, 1e-3);
  let { from, to } = drag;
  if (drag.mode === "move") {
    from += by;
    to += by;
    const room = Math.max(end, drag.to);
    if (from < 0) [from, to] = [0, to - from];
    if (to > room) [from, to] = [from - (to - room), room];
  } else if (drag.mode === "from") {
    from = Math.min(Math.max(from + by, 0), to - least);
  } else {
    to = Math.max(Math.min(to + by, Math.max(end, drag.to)), from + least);
  }
  wave.show_span(from, to);
  void refreshWave();
}

function sliderUp() {
  sliderDrag = null;
}

function waveUp(event: PointerEvent) {
  const moved = wave?.pointer_up(event.offsetX, event.offsetY);
  // A press on a row's name selects its net on the sheet: every wire of
  // it. The gutter the names are in is 130 pixels wide.
  if (wave && project && event.offsetX < 130) {
    const now = JSON.parse(wave.status()) as WaveStatus;
    const row = now.rows.find((each) => each.probe === now.selected);
    // A testbench's own has nothing on the sheet.
    if (row && !row.of.startsWith(WATCHED)) {
      project.select_signal(row.of);
      repaint();
    }
  }
  if (moved && project && !JSON.parse(moved).probe.startsWith(WATCHED)) {
    const { probe, index } = JSON.parse(moved) as { probe: string; index: number };
    project.move_probe(probe, index);
    repaint();
  }
  void refreshWave();
}

/// The width of the waveform's names, left of the plot.
const WAVE_GUTTER = 130;

function waveWheel(event: WheelEvent) {
  waveHover.value = null;
  // Two fingers: sideways along the time, up and down through the rows.
  // A wheel's notch: over the names, through the rows; with Shift, along
  // the time; else, or a pinch, zooms the time.
  if (fromTrackpad(event)) {
    if (Math.abs(event.deltaX) >= Math.abs(event.deltaY)) {
      wave?.pan(-event.deltaX);
    } else {
      wave?.scroll_by(event.deltaY);
    }
  } else if (!event.ctrlKey && event.shiftKey) {
    wave?.pan(-(event.deltaY || event.deltaX));
  } else if (!event.ctrlKey && event.offsetX < WAVE_GUTTER) {
    wave?.scroll_by(event.deltaY);
  } else {
    wave?.wheel(event.offsetX, zoomOf(event));
  }
  void refreshWave();
}

/// The time from the marker to the cursor, in view.
function zoomToSpan() {
  if (wave?.zoom_to_span()) {
    void refreshWave();
  }
}

/// Finds the next row with these letters in its name.
const waveFind = ref("");
function findRow() {
  if (!wave || !waveFind.value) return;
  const found = wave.find(waveFind.value);
  if (found) {
    void refreshWave();
  } else {
    say(`no row is called anything like \`${waveFind.value}\``, true);
  }
}

function fitWave() {
  wave?.fit();
  void refreshWave();
}

function setRadix(event: Event) {
  const row = selectedRow.value;
  const watched = benchRows.value.find((each) => each.probe === row?.probe);
  if (watched) {
    watched.radix = (event.target as HTMLSelectElement).value;
    wave?.set_probes(waveRows());
    void refreshWave();
    return;
  }
  if (row && project) {
    project.set_radix(row.probe, (event.target as HTMLSelectElement).value);
    repaint();
  }
}

function removeProbe() {
  const row = selectedRow.value;
  if (row && benchRows.value.some((each) => each.probe === row.probe)) {
    benchRows.value = benchRows.value.filter((each) => each.probe !== row.probe);
    wave?.set_probes(waveRows());
    void refreshWave();
    return;
  }
  if (row && project) {
    project.remove_probe(row.probe);
    repaint();
  }
}

/// The divider between the sheet and the wave, dragged.

// ---- files ----

/// True if what is unsaved may be thrown away.
function mayDiscard(): boolean {
  return !project?.dirty() || window.confirm(`${project.name} has changes that are not saved. Discard them?`);
}

/// Puts another project in place of the one on screen.
function replace(next: Project, kept: Folder | null) {
  project?.free();
  project = next;
  benchVersion.value += 1;
  benchResult.value = null;
  // A simulation is of the project that was; it starts again on this.
  sim.value = null;
  simCircuit = "";
  folder.value = kept;
  seen = "";
  repaint();
}

/// The design's Verilog, shown in a window over the sheet.
const verilogOpen = ref(false);

/// The Verilog blocks, the project's and the library's, in a panel.
const blocksOpen = ref(false);

function newProject() {
  if (mayDiscard()) {
    replace(Project.empty("untitled", ...size(), Date.now()), null);
  }
}

async function load(from: Folder) {
  if (!(await allowed(from, true))) {
    throw new Error(`the browser was not allowed to use the folder ${from.name}`);
  }
  const { paths, texts } = await readFolder(from);
  replace(new Project(paths, texts, ...size(), Date.now()), from);
  lastFolder.value = null;
  await remember(from);
  say(`opened ${projectName.value || from.name} from the folder ${from.name}`);
}

async function openFolder() {
  if (!folders) {
    zipInput.value?.click();
  } else if (mayDiscard()) {
    await load(await pickFolder());
  }
}

async function reopen() {
  if (lastFolder.value && mayDiscard()) {
    await load(lastFolder.value);
  }
}

/// Verilog brought in as a block, made by CReda without Yosys.
async function importVerilog(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (file && project) {
    const text = await file.text();
    const made = JSON.parse(project.import_verilog(file.name, text, "", "")) as { said: string; block: string };
    say(made.said);
    // Its pins to arrange, before it is placed.
    blocksOpen.value = false;
    designing.value = made.block || null;
    repaint();
  }
}

/// The Verilog block in the block designer, if one is.
const designing = ref<string | null>(null);

// ---- the panels over and beside the sheet: Escape closes the one on top ----

/// The panels open, the one opened last at the end.
const openOrder = ref<string[]>([]);
const PANELS: [string, () => boolean, () => void][] = [
  ["flow", () => flowOpen.value, () => (flowOpen.value = false)],
  ["bench", () => benchOpen.value, () => (benchOpen.value = false)],
  ["verilog", () => verilogOpen.value, () => (verilogOpen.value = false)],
  ["blocks", () => blocksOpen.value, () => (blocksOpen.value = false)],
  ["console", () => consoleOpen.value, () => (consoleOpen.value = false)],
  ["tables", () => tablesOpen.value, () => toggleTables()],
  ["designer", () => designing.value !== null, () => (designing.value = null)],
];
for (const [name, isOpen] of PANELS) {
  watch(isOpen, (open) => {
    openOrder.value = openOrder.value.filter((each) => each !== name);
    if (open) openOrder.value.push(name);
  }, { immediate: true });
}
/// Closes the panel opened last, if one is open; says whether one was.
function closeTopPanel(): boolean {
  const name = openOrder.value.at(-1);
  const panel = PANELS.find(([each]) => each === name);
  if (!panel) return false;
  panel[2]();
  return true;
}

// ---- the File menu, a menu button (WAI-ARIA): arrows move in it,
// Escape closes it and gives the focus back, a press elsewhere closes it ----

const fileOpen = ref(false);
const fileButton = ref<HTMLButtonElement | null>(null);
const fileBox = ref<HTMLElement | null>(null);
const fileItems = () => [...(fileBox.value?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])];
async function openFileMenu() {
  fileOpen.value = true;
  await nextTick();
  fileItems()[0]?.focus();
}
function closeFileMenu(focusBack: boolean) {
  fileOpen.value = false;
  if (focusBack) fileButton.value?.focus();
}
/// Moves the focus in the menu: 1 down, -1 up, 0 the first, else the last.
function stepFileMenu(step: number) {
  const items = fileItems();
  const at = items.indexOf(document.activeElement as HTMLButtonElement);
  const next = step === 0 ? 0 : step === 1 || step === -1 ? (at + step + items.length) % items.length : items.length - 1;
  items[next]?.focus();
}
function outsideFile(event: PointerEvent) {
  if (fileOpen.value && !(event.target as Element).closest?.("#file")) closeFileMenu(false);
}

/// A block picked from the palette by the keyboard: the tool, put down
/// by a press on the sheet, as a click on its entry does.
function pick(name: string) {
  project?.set_tool(name);
  project?.pointer_away();
  repaint();
}

/// A build with no backend (built with neither server set, as the
/// published page is, and opened with neither `?flow=` nor `?aws=`):
/// Transform only says so.
const noBackend = import.meta.env.PROD && !import.meta.env.VITE_FLOW_SERVER && !import.meta.env.VITE_AWS_AGENT && flowServer === "" && awsAgent === "";
function transform() {
  if (noBackend) window.alert("Backend not available\nLibreLane, Vivado and FPGA not connected\nContact Owner");
  else flowOpen.value = !flowOpen.value;
}

/// The Keys list, opened and closed by `?` as well as by its heading.
const keysOpen = ref(false);

/// From the designer: the block to put down with the next click.
function placeBlock(name: string) {
  designing.value = null;
  tool(name);
  say(`click on the sheet to place ${name}; Escape gives it up`);
}

async function openZip(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (file && mayDiscard()) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    replace(Project.from_zip(bytes, ...size(), Date.now()), null);
    say(`opened ${file.name}`);
  }
}

/// The run so far, to keep: its waveforms, and what was done to the
/// inputs. `creda play` with the second writes the first again.
async function saveVcd() {
  if (project && simulator && simulating.value) {
    const text = await simulator.vcd();
    download(`${project.top()}.vcd`, text, "text/plain");
    say(`${project.top()}.vcd has the run up to time ${sim.value?.time ?? 0}`);
  }
}

async function saveBench() {
  if (project && simulator && simulating.value) {
    download("bench.ron", await simulator.bench(), "text/plain");
    say("bench.ron has what was done to the inputs; `creda play` runs it again");
  }
}

function saveZip() {
  if (project) {
    download(`${project.folder()}.zip`, project.zip());
    say(`${project.folder()}.zip has every file of the project`);
  }
}

/// The module on screen as a picture: all of it, as the sheet draws it,
/// without the grid, the selection or a run's values.
function saveSvg() {
  if (project) {
    const name = `${project.module_name()}.svg`;
    download(name, project.svg(), "image/svg+xml");
    say(`${name} has a picture of ${project.module_name()}`);
  }
}

/// The largest side of a PNG, in pixels: a big design is drawn finer
/// than twice the screen's pixels only as far as this allows.
const PNG_MOST = 8192;

async function savePng() {
  if (!project) {
    return;
  }
  const [width, height] = project.picture_size();
  const ratio = Math.min(2, PNG_MOST / Math.max(width, height));
  const element = document.createElement("canvas");
  element.width = Math.ceil(width * ratio);
  element.height = Math.ceil(height * ratio);
  const context = element.getContext("2d");
  if (!context) {
    throw new Error("this browser cannot draw the picture");
  }
  project.draw_picture(context, ratio);
  const blob = await new Promise<Blob | null>((done) => element.toBlob(done, "image/png"));
  if (!blob) {
    throw new Error("the picture could not be made");
  }
  const name = `${project.module_name()}.png`;
  download(name, new Uint8Array(await blob.arrayBuffer()), "image/png");
  say(`${name} has a picture of ${project.module_name()}, ${element.width} by ${element.height} pixels`);
}

/// Writes what has changed to the project's folder. A project that has
/// no folder yet is given one, and written there whole.
async function save() {
  if (!project) {
    return;
  }
  if (!folders) {
    saveZip();
    return;
  }
  let to = folder.value;
  let paths = project.changed_files();
  let removed = project.removed_files();
  if (!to) {
    to = await pickFolder();
    if (!(await allowed(to, true))) {
      throw new Error(`the browser was not allowed to write to the folder ${to.name}`);
    }
    // Written whole. If a project is there already it is replaced, and
    // its other modules must go, or they would be read as this one's.
    paths = project.all_files();
    const there = (await readFolder(to)).paths;
    if (there.length > 0 && !window.confirm(`The folder ${to.name} already holds a project. Replace it with ${project.name}?`)) {
      return;
    }
    removed = there.filter((path) => !paths.includes(path));
  } else if (!(await allowed(to, true))) {
    throw new Error(`the browser was not allowed to write to the folder ${to.name}`);
  }
  const files = paths.map((path): [string, string] => [path, project?.file(path) ?? ""]);
  await writeFolder(to, files, removed);
  project.mark_saved();
  folder.value = to;
  lastFolder.value = null;
  seen = "";
  await remember(to);
  say(files.length + removed.length === 0 ? "nothing had changed" : `saved to the folder ${to.name}: ${[...paths, ...removed.map((path) => `${path} removed`)].join(", ")}`);
}

function leaving(event: BeforeUnloadEvent) {
  if (project?.dirty() && !forgetting) {
    event.preventDefault();
  }
}

/// A project from what was kept, or nothing (and why said) if it cannot
/// be read now.
function projectFrom(kept: Snapshot, width: number, height: number): Project | null {
  try {
    const next = new Project(
      kept.files.map(([path]) => path),
      kept.files.map(([, text]) => text),
      width,
      height,
      Date.now(),
    );
    next.set_saved_json(kept.saved);
    return next;
  } catch (error) {
    restoring = null;
    say(`what this browser kept could not be put back: ${error instanceof Error ? error.message : String(error)}`, true);
    return null;
  }
}

/// The rest of what was kept, once the project is on screen: where the
/// sheet was, the panels, and the run.
async function putBack() {
  const kept = restoring;
  if (!kept || !project) {
    restoring = null;
    return;
  }
  try {
    folder.value = kept.folder;
    try {
      if (kept.view.path !== null) project.go(kept.view.path);
      else project.show_module(kept.view.module);
    } catch {
      // A level that is no longer there: the top, as it opened.
    }
    project.set_view(kept.view.zoom, kept.view.x, kept.view.y);
    seen = "";
    repaint();
    flowOpen.value = kept.panels.flow;
    benchOpen.value = kept.panels.bench;
    breaksOpen.value = kept.panels.breaks;
    runSpeed.value = kept.panels.speed;
    let said = `put back ${project.name} as it was left${project.dirty() ? ", not saved" : ""}`;
    if (kept.panels.simulating && kept.sim) {
      breakList.value = kept.sim.breakpoints;
      await toggleSim();
      if (simulator && simulating.value && !simError.value) {
        if (kept.sim.testbench) {
          await runBench(kept.sim.testbench.name, kept.sim.testbench.text);
        } else if (kept.sim.time > 0 && kept.sim.bench) {
          say(`putting the run back to time ${inHex(kept.sim.time)}…`);
          show(await simulator.restore(kept.sim.bench));
          void refreshWave();
        }
        said += `, its run at time ${inHex(sim.value?.time ?? 0)}`;
      }
    }
    say(said);
  } catch (error) {
    say(`not all that was kept could be put back: ${error instanceof Error ? error.message : String(error)}`, true);
  } finally {
    restoring = null;
  }
}

/// What was kept last, as a key: the page is kept again only when it
/// has changed. The files are written out again only when the project
/// has.
let keptKey = "";
let keptFiles: { key: string; files: [string, string][]; saved: string } = { key: "", files: [], saved: "{}" };
let keepTimer = 0;
let keepingNow = false;

async function keepPage() {
  if (!keepAllowed || restoring || !project || opening || keepingNow) return;
  const now = status.value;
  if (!now) return;
  keepingNow = true;
  try {
    const filesKey = `${now.revision} ${dirty.value} ${projectName.value}`;
    if (filesKey !== keptFiles.key) {
      const at = project;
      keptFiles = { key: filesKey, files: at.all_files().map((path): [string, string] => [path, at.file(path) ?? ""]), saved: at.saved_json() };
    }
    // Plain data, not the page's reactive copies, which the browser's
    // database cannot keep.
    const view = JSON.parse(JSON.stringify({ path: now.path, module: now.module, zoom: zoom.value, x: origin.value[0], y: origin.value[1] })) as Snapshot["view"];
    const panels = { simulating: simulating.value, flow: flowOpen.value, bench: benchOpen.value, breaks: breaksOpen.value, speed: runSpeed.value };
    const live = simulating.value && simulator && sim.value ? simulator : null;
    // A run going is kept when it stops, not every moment it goes on.
    const time = live ? (running.value ? -1 : (sim.value?.time ?? 0)) : 0;
    const key = JSON.stringify({ files: filesKey, folder: folder.value?.name ?? "", view, panels, time, breaks: breakList.value, testbench: lastTestbench?.name ?? "" });
    if (key === keptKey || time < 0) return;
    const run: Snapshot["sim"] = live
      ? { bench: lastTestbench ? "" : await live.bench(), time, testbench: lastTestbench, breakpoints: JSON.parse(JSON.stringify(breakList.value)) as { signal: string; condition: string; enabled: boolean }[] }
      : null;
    await saveSnapshot({ version: 1, at: Date.now(), files: keptFiles.files, saved: keptFiles.saved, folder: folder.value ? toRaw(folder.value) : null, view, panels, sim: run });
    keptKey = key;
  } catch {
    // Kept next time.
  } finally {
    keepingNow = false;
  }
}

function keepWhenHidden() {
  if (document.visibilityState === "hidden") void keepPage();
}

/// File, Start fresh: forgets what this browser kept, and opens the page
/// as new.
async function startAfresh() {
  if (!mayDiscard()) return;
  keepAllowed = false;
  forgetting = true;
  window.clearInterval(keepTimer);
  await clearSnapshot();
  location.replace(`${location.pathname}?fresh`);
}

onMounted(async () => {
  // What was kept is read before the sheet is first sized, where the
  // project is made: it is put back in place of the demo.
  restoring = await keptPage;
  observer = new ResizeObserver(resize);
  if (canvas.value) {
    observer.observe(canvas.value);
  }
  window.addEventListener("keydown", key);
  window.addEventListener("keyup", keyUp);
  window.addEventListener("blur", spaceUp);
  window.addEventListener("pointerdown", outsideMenu, true);
  window.addEventListener("pointerdown", outsideFile, true);
  window.addEventListener("blur", closeMenu);
  window.addEventListener("beforeunload", leaving);
  document.addEventListener("visibilitychange", hidden);
  resize();
  if (folders) {
    lastFolder.value = await recall();
  }
  await putBack();
  keepTimer = window.setInterval(() => void keepPage(), 2000);
  document.addEventListener("visibilitychange", keepWhenHidden);
  window.addEventListener("pagehide", keepPage);
});

onBeforeUnmount(() => {
  observer?.disconnect();
  window.removeEventListener("keydown", key);
  window.removeEventListener("keyup", keyUp);
  window.removeEventListener("blur", spaceUp);
  window.removeEventListener("pointerdown", outsideMenu, true);
  window.removeEventListener("pointerdown", outsideFile, true);
  window.removeEventListener("blur", closeMenu);
  window.removeEventListener("beforeunload", leaving);
  document.removeEventListener("visibilitychange", hidden);
  cancelAnimationFrame(frame);
  waveObserver?.disconnect();
  wave?.free();
  wave = null;
  project?.free();
  project = null;
  simulator?.stop();
});
</script>

<template>
  <header>
    <h1>CReda</h1>
    <span id="version">{{ version() }}</span>
    <a id="manual-link" href="manual/" target="_blank" rel="noopener" title="Pictures of each part of CReda, in a new tab">Manual</a>
    <span id="dirty" :title="dirty ? 'There are changes that are not saved' : 'Everything is saved'">{{ dirty ? "●" : "" }}</span>
    <input id="project-name" :value="projectName" :data-dirty="dirty" title="The project's name" spellcheck="false" @change="rename" @keydown.enter="($event.target as HTMLElement).blur()" />
    <div id="file" class="menu-button" @keydown.escape.stop="closeFileMenu(true)">
      <button id="file-menu" ref="fileButton" type="button" aria-haspopup="menu" :aria-expanded="fileOpen" aria-controls="files" title="New, open and save the project (Alt+F)" @click="fileOpen ? closeFileMenu(false) : openFileMenu()" @keydown.down.prevent="openFileMenu()">File ▾</button>
      <div v-show="fileOpen" id="files" ref="fileBox" role="menu" aria-labelledby="file-menu" @keydown.down.prevent="stepFileMenu(1)" @keydown.up.prevent="stepFileMenu(-1)" @keydown.home.prevent="stepFileMenu(0)" @keydown.end.prevent="stepFileMenu(-0.5)" @keydown.tab="closeFileMenu(false)" @click="closeFileMenu(false)">
        <button id="new" type="button" role="menuitem" title="A new, empty project" @click="newProject">New</button>
        <button v-if="folders" id="open" type="button" role="menuitem" title="Open a project's folder" @click="attempt(openFolder)">Open folder…<kbd>Ctrl+O</kbd></button>
        <button v-if="lastFolder" id="reopen" type="button" role="menuitem" :title="`Open the folder ${lastFolder.name} again`" @click="attempt(reopen)">Reopen {{ lastFolder.name }}</button>
        <button id="save" type="button" role="menuitem" :title="folders ? (folder ? `Save to the folder ${folder.name}` : 'Save to a folder') : 'Save as a zip'" @click="attempt(save)">Save<kbd>Ctrl+S</kbd></button>
        <hr />
        <button id="open-zip" type="button" role="menuitem" title="Open a project from a zip file" @click="zipInput?.click()">Open zip…</button>
        <button id="save-zip" type="button" role="menuitem" title="Download the project as a zip file" @click="attempt(saveZip)">Save as zip</button>
        <hr />
        <button id="save-svg" type="button" role="menuitem" title="Download the module on screen as a picture: all of it, without the grid or the selection" @click="attempt(saveSvg)">Save picture (SVG)</button>
        <button id="save-png" type="button" role="menuitem" title="Download the module on screen as a PNG image: all of it, without the grid or the selection" @click="attempt(savePng)">Save picture (PNG)</button>
        <hr />
        <button id="fresh" type="button" role="menuitem" title="Forget the project and the run this browser kept, and start with the demo" @click="attempt(startAfresh)">Start fresh</button>
      </div>
      <input id="zip-input" ref="zipInput" type="file" accept=".zip,application/zip" hidden @change="attempt(() => openZip($event))" />
    </div>
    <span class="spacer" />
    <nav id="tools" aria-label="Tools">
      <button type="button" data-tool="select" :class="{ on: status?.tool === 'select' }" :aria-pressed="status?.tool === 'select'" title="Select and move (S)" @click="tool('select')">Select</button>
      <button type="button" data-tool="wire" :class="{ on: status?.tool === 'wire' }" :aria-pressed="status?.tool === 'wire'" title="Draw a wire (W)" @click="tool('wire')">Wire</button>
    </nav>
    <span class="divider" aria-hidden="true" />
    <button id="undo" type="button" title="Undo (Ctrl+Z)" :disabled="!status?.canUndo" @click="act('undo')">Undo</button>
    <button id="redo" type="button" title="Redo (Ctrl+Shift+Z)" :disabled="!status?.canRedo" @click="act('redo')">Redo</button>
    <button id="fit" type="button" title="Show everything in the module (F)" @click="fit">Fit</button>
    <span class="divider" aria-hidden="true" />
    <nav id="views" aria-label="Views">
      <button id="blocks-toggle" type="button" :class="{ on: blocksOpen }" :aria-pressed="blocksOpen" title="The Verilog blocks: the project's (pins, edit, delete) and your library of them (add, place, edit, delete)" @click="blocksOpen = !blocksOpen">Blocks</button>
      <button id="verilog-toggle" type="button" :class="{ on: verilogOpen }" :aria-pressed="verilogOpen" title="The drawing as Verilog: the top and every module it uses, to read and to save" @click="verilogOpen = !verilogOpen">Verilog</button>
      <button id="bench-toggle" type="button" :class="{ on: benchOpen }" :aria-pressed="benchOpen" title="A testbench in Verilog: written, run on the top module, what it printed and what failed" @click="benchOpen = !benchOpen">Testbench</button>
      <button id="flow-toggle" type="button" :class="{ on: flowOpen }" :aria-pressed="flowOpen" title="Transform the design: into a chip using LibreLane or FPGA development" @click="transform">Transform</button>
    </nav>
    <span class="divider" aria-hidden="true" />
    <button id="sim-toggle" type="button" :class="{ on: simulating }" :aria-pressed="simulating" title="Simulate the top module: values on the wires, inputs that can be pressed" @click="attempt(toggleSim)">Simulate</button>
  </header>
  <main>
    <Flow v-if="flowOpen && transformKind === 'librelane'" :server="flowServer" :project-verilog="projectVerilog" :project-design="projectDesign" @close="flowOpen = false" @aws="transformTo('aws')" />
    <AwsFpga v-if="flowOpen && transformKind === 'aws'" :agent="awsAgent" :poll="awsPoll" :simulation-run="simulationRun" :project-verilog="projectVerilog" @close="flowOpen = false" @librelane="transformTo('librelane')" />
    <aside v-show="!benchFocus && !leftFolded" id="left" :style="{ width: `${leftWidth}px` }">
      <section id="modules">
        <h2>Modules</h2>
        <ul>
          <li v-for="entry in modules" :key="entry.name" :class="{ on: entry.current }" :data-module="entry.name">
            <button type="button" class="name" :title="`Show ${entry.name}`" @click="showModule(entry.name)">{{ entry.name }}</button>
            <span v-if="entry.top" class="top" title="The top module: simulation starts here">top</span>
            <template v-else>
              <span v-if="entry.verilog" class="top" data-verilog title="A Verilog block, imported: click its name to arrange its pins, and place it from the palette. It has no drawing">verilog</span>
              <button v-else type="button" class="small" data-act="top" :title="`Make ${entry.name} the top module`" @click="setTop(entry.name)">make top</button>
              <button type="button" class="small" data-act="remove" :title="`Remove ${entry.name}`" @click="removeModule(entry.name)">×</button>
            </template>
          </li>
        </ul>
        <form @submit.prevent="addModule">
          <input id="new-module" v-model="newModule" placeholder="new module" spellcheck="false" />
          <button id="add-module" type="submit" title="Add a module with this name">Add</button>
        </form>
        <button id="import-verilog" type="button" title="Bring in Verilog (.v, .sv) as a block to place, made into a netlist here, without Yosys" @click="verilogInput?.click()">Import Verilog</button>
        <input id="verilog-input" ref="verilogInput" type="file" accept=".v,.sv" hidden @change="attempt(() => importVerilog($event))" />
      </section>
      <section v-if="treeRows.length > 0" id="tree">
        <h2>Instances</h2>
        <ul>
          <li :class="{ on: status?.path?.length === 0 }">
            <button type="button" class="name" title="The top module" @click="go([])">{{ status?.trail[0]?.name ?? modules.find((entry) => entry.top)?.name }}</button>
          </li>
          <li v-for="row in treeRows" :key="row.node.path.join('/')" :class="{ on: row.node.current }" :data-path="row.node.path.join('/')" :style="{ paddingLeft: `${0.25 + (row.depth + 1) * 0.75}rem` }">
            <button type="button" class="name" :title="`Go into ${row.node.name}, a ${row.node.of}`" @click="go(row.node.path)">{{ row.node.name }}</button>
            <span class="top">{{ row.node.of }}</span>
          </li>
        </ul>
      </section>
      <section id="palette">
        <input id="palette-search" v-model="paletteSearch" type="search" placeholder="find a block: nand3, parity…" spellcheck="false" title="Any part of a block's name, or of what it does. A gate and a number finds it with that many inputs, or that wide" />
        <details v-for="group in groups" :key="group.name" open :data-group="group.name">
          <summary>{{ group.name }}</summary>
          <div class="entries">
            <button v-for="entry in group.entries" :key="entry.tool" type="button" :data-tool="entry.tool" :class="{ on: status?.tool === entry.tool }" :aria-pressed="status?.tool === entry.tool" :title="entry.summary" @pointerdown="grab(entry.tool, $event)" @keydown.enter.prevent="pick(entry.tool)" @keydown.space.prevent="pick(entry.tool)">
              {{ entry.label }}
            </button>
          </div>
        </details>
        <p v-if="groups.length === 0" id="palette-none" class="note">nothing is called that</p>
      </section>
    </aside>
    <Splitter v-show="!benchFocus" id="left-divider" axis="x" :grow="1" :size="leftWidth" :least="140" :most="480" label="modules and palette" :folded="leftFolded" @size="leftWidth = $event" @done="keep('creda-left-width', String(leftWidth))" @fold="leftFolded = $event" />
    <div id="sheet">
      <canvas
        v-show="!benchFocus"
        id="schematic"
        ref="canvas"
        :class="[status?.tool === 'select' ? 'select' : 'draw', { panning: spaceHeld }]"
        :data-drawn="drawn"
        :data-zoom="zoom"
        :data-origin-x="origin[0]"
        :data-origin-y="origin[1]"
        :data-items="items"
        :data-paint="paintTime"
        :data-status="JSON.stringify(status)"
        @wheel.prevent="wheel"
        @pointerdown="down"
        @pointermove="move"
        @pointerup="up"
        @pointercancel="up"
        @pointerleave="leaveSheet"
        @dblclick="twice"
        @contextmenu.prevent
      />
      <div v-if="sheetHover" id="sheet-hover" :class="{ left: sheetHover.left }" :style="{ left: `${sheetHover.x}px`, top: `${sheetHover.y}px` }" :data-name="sheetHover.name" :data-width="sheetHover.width" :data-value="sheetHover.value">{{ sheetHover.text }}</div>
      <form v-if="sheetField" id="sheet-field" :style="{ left: `${sheetField.x}px`, top: `${sheetField.y}px` }" :data-input="sheetField.name" @submit.prevent="commitField">
        <label for="sheet-field-value">{{ sheetField.name }}<span v-if="sheetField.clock" class="note"> · a clock: its period</span></label>
        <input id="sheet-field-value" ref="sheetFieldInput" v-model="sheetField.text" spellcheck="false" autocomplete="off" :title="sheetField.clock ? 'The period, an even number of time units; Enter sets it, Escape leaves it' : 'A number, 0x hex, 0b binary, or x; Enter sets it, Escape leaves it'" @input="sheetField.error = ''" @keydown.escape.prevent="closeField" @blur="fieldBlurred" />
        <p v-if="sheetField.error" id="sheet-field-error">{{ sheetField.error }}</p>
      </form>
      <section v-if="tablesOpen && tables" id="tables">
        <button type="button" class="close" title="Close the tables (Escape)" @click="toggleTables">Close</button>
        <h3>State table</h3>
        <p v-if="tables.ways.length > MOST_WAYS" class="note">{{ tables.ways.length }} ways of the inputs: too many to set out.</p>
        <table v-else id="state-table">
          <tr>
            <th>state</th>
            <th v-for="way in tables.ways" :key="way">{{ way || "always" }}</th>
          </tr>
          <tr v-for="row in tables.rows" :key="row.name" :data-state="row.name">
            <th>{{ row.name }}</th>
            <td v-for="(cell, place) in row.cells" :key="place">{{ cell.next }}<template v-if="tables.outputs.length > 0"> / {{ shows(cell.shows) }}</template></td>
          </tr>
        </table>
        <h3>The same, by code</h3>
        <table v-if="tables.ways.length <= MOST_WAYS" id="code-table">
          <tr>
            <th>{{ tables.variables.slice(0, tables.width).join(" ") }}</th>
            <th v-for="way in tables.ways" :key="way">{{ way || "always" }}</th>
          </tr>
          <tr v-for="row in tables.rows" :key="row.name">
            <th>{{ binary(row.code, tables.width) }}</th>
            <td v-for="(cell, place) in row.cells" :key="place">{{ binary(cell.code, tables.width) }}<template v-if="tables.outputs.length > 0"> / {{ cell.shows.join(" ") }}</template></td>
          </tr>
        </table>
        <h3>Maps</h3>
        <p v-if="tables.maps.length === 0" class="note">{{ tables.every_way ? `${tables.variables.length} variables: too many to map` : "the inputs are too wide to try every way" }}</p>
        <div class="maps">
          <figure v-for="map in tables.maps" :key="map.name" :data-map="map.name">
            <figcaption>{{ map.name }}</figcaption>
            <table v-if="tables.variables.length <= 6" class="kmap">
              <tr>
                <th>{{ kmap(map).side }} \ {{ kmap(map).top }}</th>
                <th v-for="column in kmap(map).columns" :key="column">{{ column }}</th>
              </tr>
              <tr v-for="row in kmap(map).rows" :key="row.label">
                <th>{{ row.label }}</th>
                <td v-for="(cell, place) in row.cells" :key="place" :class="cell === '1' ? 'one' : cell === 'x' ? 'any' : ''">{{ cell }}</td>
              </tr>
            </table>
            <code class="equation">{{ map.name }} = {{ map.equation }}</code>
            <span class="note">{{ map.least ? "at least cost" : "a short cover, not shown to be least" }}</span>
          </figure>
        </div>
        <h3>Encodings</h3>
        <table id="encodings">
          <tr>
            <th>encoding</th>
            <th>flip-flops</th>
            <th>products</th>
            <th>literals</th>
          </tr>
          <tr v-for="[name, flops, cost] in tables.encodings" :key="name" :data-encoding="name">
            <th>{{ name }}</th>
            <td>{{ flops }}</td>
            <td>{{ cost ? cost[0] : "–" }}</td>
            <td>{{ cost ? cost[1] : "–" }}</td>
          </tr>
        </table>
        <h3>Codes no state has</h3>
        <p v-if="tables.unused.length === 0" class="note">none: every code is a state's</p>
        <ul v-else id="unused">
          <li v-for="[code, leads] in tables.unused" :key="code">{{ binary(code, tables.width) }}: {{ leads }}</li>
          <li v-if="tables.more_unused > 0">and {{ tables.more_unused }} more</li>
        </ul>
      </section>
      <div v-if="menu" id="menu" ref="menuBox" role="menu" :style="{ left: `${menu.x}px`, top: `${menu.y}px` }" @contextmenu.prevent @wheel.prevent="closeMenu">
        <template v-for="(item, index) in menu.items" :key="index">
          <hr v-if="item === null" />
          <button v-else type="button" role="menuitem" :data-menu="item.label" :disabled="!item.on" @click="choose(item)">
            <span>{{ item.label }}</span><kbd>{{ item.shown }}</kbd>
          </button>
        </template>
      </div>
      <nav v-if="status && (status.path === null || status.path.length > 0)" v-show="!benchFocus" id="trail">
        <template v-if="status.path !== null">
          <template v-for="(step, index) in status.trail" :key="index">
            <span v-if="index > 0" class="sep">›</span>
            <button type="button" :class="{ on: index === status.trail.length - 1 }" :title="index === 0 ? 'The top module' : `${step.name}, a ${step.of}`" @click="go(status.path.slice(0, index))">{{ step.name }}</button>
          </template>
          <span class="note">{{ status.module }} · U goes up</span>
        </template>
        <template v-else>
          <span class="note">{{ status.module }}, as no one instance<template v-if="status.ways.length > 0">; go in through</template></span>
          <button v-for="way in status.ways" :key="way.path.join('/')" type="button" :data-way="way.path.join('/')" @click="go(way.path)">{{ way.label }}</button>
          <span v-if="status.ways.length === 0" class="note">: it is not used under the top</span>
        </template>
      </nav>
      <!-- The simulation's controls, between the sheet and the waveform
           while simulating: run, step, and the time. -->
      <div v-if="simulating && sim && !simError" id="sim-bar" role="toolbar" aria-label="Simulation">
        <button v-if="!running" id="sim-run" type="button" class="stopped" :title="sim.cycle === null ? 'Make an input a clock to run' : 'Stopped: run until paused'" :disabled="sim.cycle === null" @click="attempt(() => control({ kind: 'run', rate: runSpeed }))">Run</button>
        <button v-else id="sim-pause" type="button" class="on running" title="Running: stop where it is" @click="attempt(() => control({ kind: 'pause' }))">Pause</button>
        <select id="sim-speed" v-model.number="runSpeed" title="How fast Run goes, in cycles a second" :disabled="running">
          <option :value="1">1/s</option>
          <option :value="10">10/s</option>
          <option :value="100">100/s</option>
          <option :value="1000">1000/s</option>
          <option :value="0">full speed</option>
        </select>
        <button id="sim-reset" type="button" title="Back to time zero, the inputs as they are" @click="attempt(() => control({ kind: 'reset', zero: sim?.zero ?? false }))">Reset</button>
        <span class="divider" aria-hidden="true" />
        <button id="sim-edge" type="button" title="To the next edge of the clock" :disabled="sim.cycle === null || running" @click="attempt(() => control({ kind: 'edges', count: 1 }))">Edge</button>
        <button id="sim-cycle" type="button" title="One cycle of the clock" :disabled="sim.cycle === null || running" @click="attempt(() => control({ kind: 'cycles', count: 1 }))">Cycle</button>
        <input id="sim-many" v-model.number="manyCycles" type="number" min="1" title="How many cycles the next button runs" aria-label="cycles" />
        <button id="sim-n" type="button" title="That many cycles" :disabled="sim.cycle === null || running" @click="attempt(() => control({ kind: 'cycles', count: Math.max(1, Math.floor(manyCycles) || 1) }))">Cycles</button>
        <span class="divider" aria-hidden="true" />
        <span id="sim-bar-time">time {{ inHex(sim.time) }}</span>
        <span class="divider" aria-hidden="true" />
        <button id="sim-breaks-open" type="button" :class="{ on: breaksOpen }" title="Breakpoints: conditions on a signal that stop a run, at any speed" @click="breaksOpen = !breaksOpen">Breakpoints</button>
      </div>
      <Breakpoints v-if="simulating && sim && !simError" v-show="breaksOpen" v-model:kept="breakList" :simulator="simulator" :generation="simGeneration" :hit="breakHit" />
      <div v-if="simulating" v-show="benchWaves || !benchOpen" id="wave" :class="{ full: benchFocus }" :style="benchFocus ? {} : { height: `${waveHeight}px` }">
        <Splitter v-show="!benchFocus" id="wave-divider" axis="y" :grow="-1" :size="waveHeight" :least="90" :most="waveMost()" label="waveform" @size="waveHeight = $event" @done="keep('creda-wave-height', String(waveHeight))" @fold="waveHeight = waveHeight > 90 ? 90 : 190" />
        <div id="wave-bar">
          <span v-if="(!waveStatus || waveStatus.rows.length === 0) && benchFocus" id="wave-hint">nothing probed: put <code>$dumpvars(1, dut);</code> in the testbench for the design's, <code>$dumpvars(1, testbench);</code> for its own wires, or untick waveforms to pick wires on the schematic</span>
          <span v-else-if="!waveStatus || waveStatus.rows.length === 0" id="wave-hint">select a wire or a port and press P to probe it</span>
          <template v-else-if="selectedRow">
            <span id="wave-selected">{{ selectedRow.name }}</span>
            <select id="wave-radix" :value="selectedRow.radix" title="How the value is written" @change="setRadix">
              <option>hex</option>
              <option>binary</option>
              <option>decimal</option>
              <option>signed</option>
              <option title="The name of an ALU's operation for the code">operation</option>
            </select>
            <button id="wave-remove" type="button" title="Take the probe away (Delete)" @click="removeProbe">Remove</button>
          </template>
          <span v-else id="wave-hint">press on a name to select its row, on the plot for the cursor, with Shift for a marker; double click an input's row to set it from that time</span>
          <span class="spacer" />
          <button v-if="(sim?.undo ?? 0) > 0" id="wave-undo" type="button" title="Take back the last input set from a time, and play the run again (Ctrl+Z)" @click="undoFrom">Undo set</button>
          <input v-if="waveStatus && waveStatus.rows.length > 0" id="wave-find" v-model="waveFind" type="search" placeholder="find a row" spellcheck="false" title="Part of a row's name; Enter goes to the next with it" @keydown.enter.prevent="findRow" />
          <span v-if="waveStatus?.cursor != null" id="wave-cursor">cursor {{ inHex(waveStatus.cursor) }}<template v-if="waveStatus.marker != null"> · marker {{ inHex(waveStatus.marker) }} · {{ inHex(Math.abs(waveStatus.cursor - waveStatus.marker)) }} apart</template></span>
          <button id="wave-span" type="button" :disabled="waveStatus?.cursor == null || waveStatus?.marker == null" title="Show the time from the marker to the cursor (Z); Shift with a press puts the marker" @click="zoomToSpan">Zoom to span</button>
          <button id="wave-fit" type="button" title="Show the whole run, and keep up with it" @click="fitWave">Fit</button>
        </div>
        <div v-if="waveThumb" id="wave-slider" title="All of the run: drag the thumb to see another part, drag an end of it to zoom" @pointerdown="sliderDown" @pointermove="sliderMove" @pointerup="sliderUp" @pointercancel="sliderUp">
          <div id="wave-thumb" data-part="thumb" :style="{ left: `${waveThumb.left}%`, width: `${waveThumb.width}%` }"><span class="end from" data-part="from"></span><span class="end to" data-part="to"></span></div>
        </div>
        <canvas id="waveform" ref="waveCanvas" :data-status="JSON.stringify(waveStatus)" :data-items="waveItems" :data-paint="wavePaint" :data-answer="waveAnswer" :data-answers="waveAnswers" @wheel.prevent="waveWheel" @pointerdown="waveDown" @pointermove="waveMove" @pointerup="waveUp" @pointercancel="waveUp" @pointerleave="waveHover = null" @dblclick="waveTwice" @contextmenu.prevent />
        <div v-if="waveHover" id="wave-hover" :class="{ left: waveHover.left }" :style="{ left: `${waveHover.x}px`, top: `${waveHover.y}px` }" :data-name="waveHover.name" :data-time="waveHover.time" :data-value="waveHover.value">{{ waveHover.text }}</div>
        <form v-if="waveField" id="wave-field" :style="{ left: `${waveField.x}px`, top: `${waveField.y}px` }" :data-input="waveField.name" :data-time="waveField.time" @submit.prevent="commitWaveField">
          <label for="wave-field-value">{{ waveField.name }} from {{ inHex(waveField.time) }}<span v-if="waveField.clock" class="note"> · a clock: its period</span></label>
          <input id="wave-field-value" ref="waveFieldInput" v-model="waveField.text" spellcheck="false" autocomplete="off" :title="waveField.clock ? 'The period from this time, an even number of time units; Enter sets it, Escape leaves it' : 'The value from this time: a number, 0x hex, 0b binary, or x; Enter sets it and plays the run again, Escape leaves it'" @input="waveField.error = ''" @keydown.escape.prevent="waveField = null" @blur="waveFieldBlurred" />
          <p v-if="waveField.error" id="wave-field-error">{{ waveField.error }}</p>
        </form>
      </div>
    </div>
    <BlocksPanel
      v-if="blocksOpen"
      :get="() => project"
      :version="paints"
      @close="blocksOpen = false"
      @changed="repaint"
      @pins="(name) => { blocksOpen = false; designing = name; }"
      @place="(name) => { blocksOpen = false; placeBlock(name); }"
      @import="verilogInput?.click()"
      @said="(text, bad) => say(text, bad)"
    />
    <Console
      v-if="consoleOpen && simulating && sim && !simError"
      :sim="sim"
      :attached="sim.console"
      :text="consoleText"
      :project="project?.top() ?? ''"
      @close="consoleOpen = false"
      @attach="(setting) => attempt(() => attachConsole(setting))"
      @detach="attempt(detachConsole)"
      @send="(text) => attempt(() => sendConsole(text))"
      @clear="consoleText = ''"
    />
    <VerilogView v-if="verilogOpen" :get="() => project" :version="paints" @close="verilogOpen = false" @saved="(name) => say(`saved ${name}`)" />
    <BlockDesigner v-if="designing" :key="designing" :get="() => project" :name="designing" :version="paints" @changed="repaint" @place="placeBlock" @close="designing = null" @problem="(text) => say(text, true)" />
    <Testbench v-if="benchOpen" :get="() => project" :version="benchVersion" :result="benchResult" :busy="benchBusy" :waves="benchWaves" @waves="setBenchWaves" @run="(name, text) => attempt(() => runBench(name, text))" @goto="benchAt" @changed="benchChanged" @close="benchOpen = false" />
    <Splitter id="right-divider" axis="x" :grow="-1" :size="rightWidth" :least="200" :most="520" label="properties and simulation" :folded="rightFolded" @size="rightWidth = $event" @done="keep('creda-right-width', String(rightWidth))" @fold="rightFolded = $event" />
    <aside v-show="!rightFolded" id="right" :style="{ width: `${rightWidth}px` }">
      <section id="properties">
        <h2>{{ properties?.title }}</h2>
        <button v-if="status?.machine" id="machine-tables" type="button" :class="{ on: tablesOpen }" :aria-pressed="tablesOpen" title="The state table, the Karnaugh maps and their equations, the encodings side by side, and the codes no state has" @click="toggleTables">Tables and maps</button>
        <label v-for="field in properties?.fields" :key="`${properties?.id} ${field.key} ${field.label}`" :data-field="field.key || field.label">
          <span>{{ field.label }}</span>
          <output v-if="field.fixed">{{ field.value }}</output>
          <select v-else-if="field.choices.length > 0" :value="field.value" @change="setField(field, $event)">
            <option v-for="choice in field.choices" :key="choice">{{ choice }}</option>
          </select>
          <input v-else :value="field.value" :placeholder="field.hint" spellcheck="false" :aria-invalid="fieldError?.id === properties?.id && fieldError?.key === (field.key || field.label)" @change="setField(field, $event)" @keydown.enter="($event.target as HTMLElement).blur()" />
          <span v-if="fieldError && fieldError.id === properties?.id && fieldError.key === (field.key || field.label)" class="field-error" role="alert">{{ fieldError.text }}</span>
        </label>
        <div v-if="properties && (properties.links.length > 0 || properties.wires > 0)" id="connections">
          <h3>Connections</h3>
          <ul>
            <li v-for="(link, number) in properties.links" :key="`${number} ${link.id} ${link.text}`" :data-role="link.role">
              <span class="role">{{ number === 0 || properties.links[number - 1].role !== link.role ? ROLE_WORDS[link.role] : "" }}</span>
              <button type="button" :title="`Select ${link.text.split('.')[0]} and show it`" @click="goTo(link)">{{ link.text }}</button>
            </li>
            <li v-if="!properties.links.some((link) => link.role !== 'takes')" class="warn"><span class="role">driven by</span><span>nothing</span></li>
            <li v-if="!properties.links.some((link) => link.role !== 'drives')" class="warn"><span class="role">feeds</span><span>nothing</span></li>
            <li class="wires"><span class="role">wires</span><span>{{ properties.wires }}</span></li>
          </ul>
        </div>
      </section>
      <section v-if="simulating" id="sim" :data-time="sim?.time" :data-lag="simLag" :data-running="running" :data-rate="simRate" :data-history="sim?.history" :data-memory="sim?.memory" :data-look="sim?.look" :data-places="inputPlaces()">
        <h2>
          Simulation <span v-if="sim" class="count">time {{ inHex(sim.time) }}</span>
          <span v-if="running" id="sim-rate" class="count"> · {{ Math.round(simRate).toLocaleString("en") }} cycles/s</span>
        </h2>
        <div v-if="sim && !simError" id="sim-controls">
          <select id="sim-powerup" :value="sim.zero ? 'zero' : 'x'" title="What registers hold before anything is stored; changing it resets" @change="attempt(() => control({ kind: 'reset', zero: ($event.target as HTMLSelectElement).value === 'zero' }))">
            <option value="x">power up X</option>
            <option value="zero">power up 0</option>
          </select>
          <button id="sim-vcd" type="button" title="The run so far as a VCD file, for GTKWave or Surfer" @click="attempt(saveVcd)">Save VCD</button>
          <button id="sim-bench" type="button" title="What has been done to the inputs, as a file that `creda play` runs again" @click="attempt(saveBench)">Save bench</button>
          <button id="console-toggle" type="button" :class="{ on: consoleOpen }" :aria-pressed="consoleOpen" title="A serial console: a UART's bytes read off an output, and lines typed sent to an input" @click="consoleOpen = !consoleOpen">Console</button>
          <p v-if="sim.cycle === null" class="note">make an input a clock to step or run</p>
        </div>
        <p v-if="simError" id="sim-error">{{ simError }}</p>
        <p v-else-if="sim && status?.path === null" id="sim-nowhere" class="note">{{ status.module }} is shown as no one instance of it, so there are no values on its wires: choose one above the sheet</p>
        <p v-else-if="sim && status && status.path !== null && status.path.length > 0" id="sim-inside" class="note">the wires show the values inside {{ status.trail.slice(1).map((step) => step.name).join(".") }}; the inputs and outputs here are the top module's</p>
        <p v-if="sim && sim.from > 0" id="sim-from" class="note">the history starts at time {{ inHex(sim.from) }}: what was before it was dropped to keep it to {{ Math.round(sim.history / 1048576) }} MB</p>
        <p v-if="sheetTime !== null" id="sim-then">
          the sheet shows time {{ sheetTime === null ? sheetTime : inHex(sheetTime) }}, where the cursor is
          <button id="sim-now" type="button" title="Take the cursor away: the sheet shows the present" @click="backToNow">Now</button>
        </p>
        <template v-if="sim && !simError">
          <label v-for="input in sim.inputs" :key="input.id" :data-input="input.name" :class="{ noted: !!portHelp[input.name]?.note }">
            <span :title="portHelp[input.name]?.note || undefined">{{ input.name }}</span>
            <span v-if="input.width === 1" class="bit">
              <button v-if="input.clock === null" type="button" data-act="value" :class="{ on: input.bits === '1' }" :title="`Turn ${input.name} over`" @click="pressInput(input)">{{ input.bits }}</button>
              <input v-else v-shown="String(input.clock)" data-act="period" type="number" min="2" step="2" :title="`The period of ${input.name}, in time units`" @change="setPeriod(input, $event)" @keydown.enter="($event.target as HTMLElement).blur()" />
              <button type="button" data-act="clock" :class="{ on: input.clock !== null }" :aria-pressed="input.clock !== null" :title="input.clock === null ? `Make ${input.name} a clock` : `Stop ${input.name} being a clock`" @click="toggleClock(input)">clock</button>
            </span>
            <select v-else-if="portHelp[input.name]?.names.length" data-act="named" :value="valueOf(input.bits)" :title="`${input.name}: one of its named values`" @change="attempt(() => setInput(input.name, ($event.target as HTMLSelectElement).value))">
              <option v-if="!portHelp[input.name].names.some(([value]) => String(value) === valueOf(input.bits))" :value="valueOf(input.bits)">{{ input.text }}</option>
              <option v-for="[value, name] in portHelp[input.name].names" :key="value" :value="String(value)">{{ value }} {{ name }}</option>
            </select>
            <input v-else v-shown="input.text" :title="`${input.width} bits: a number, 0x hex, 0b binary, or x`" spellcheck="false" @change="typeInput(input, $event)" @keydown.enter="($event.target as HTMLElement).blur()" />
            <small v-if="portHelp[input.name]?.note" class="port-note">{{ portHelp[input.name].note }}</small>
          </label>
          <label v-for="output in sim.outputs" :key="output.id" :data-output="output.name" :class="{ noted: !!portHelp[output.name]?.note }">
            <span :title="portHelp[output.name]?.note || undefined">{{ output.name }}</span>
            <output>{{ output.text }}<template v-if="nameOf(output.name, output.bits)"> <span class="value-name">{{ nameOf(output.name, output.bits) }}</span></template></output>
            <small v-if="portHelp[output.name]?.note" class="port-note">{{ portHelp[output.name].note }}</small>
          </label>
        </template>
      </section>
      <section id="problems">
        <h2>Problems <span class="count">{{ problems.length }}</span></h2>
        <ul>
          <li v-for="(problem, number) in problems" :key="number" :class="{ place: problem.at }" :title="problem.at ? 'Show where' : ''" @click="lookAt(problem)">{{ problem.text }}</li>
          <li v-if="problems.length === 0" class="none">nothing unfinished or wrong</li>
        </ul>
      </section>
      <details id="keys" :open="keysOpen" @toggle="keysOpen = ($event.target as HTMLDetailsElement).open">
        <summary>Keys</summary>
        <dl>
          <template v-for="[keys, what] in SHORTCUTS" :key="keys">
            <dt>{{ keys }}</dt>
            <dd>{{ what }}</dd>
          </template>
        </dl>
      </details>
    </aside>
  </main>
  <footer>
    <span id="hint" :class="{ refused: status?.message || notice?.bad }">{{ hint }}</span>
    <span class="spacer" />
    <span id="status">{{ status?.module }} · {{ status?.instances }} instances · {{ status?.wires }} wires · {{ Math.round((zoom / 16) * 100) }}% · {{ items }} items</span>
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
header button {
  min-height: 28px;
  white-space: nowrap;
}
main {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
}
/* Whole numbers of pixels wide, as the header is tall. */
aside {
  box-sizing: border-box;
  flex: none;
  display: flex;
  flex-direction: column;
  overflow-y: auto;
  font-size: 0.85rem;
}
#left {
  border-right: 1px solid #26303a;
}
#right {
  border-left: 1px solid #26303a;
}
#sheet {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
}
#sheet {
  position: relative;
}
#sheet-field {
  position: absolute;
  z-index: 6;
  transform: translate(-50%, 0.6rem);
  display: flex;
  flex-direction: column;
  gap: 0.2rem;
  padding: 0.35rem 0.45rem;
  border: 1px solid #388bfd;
  border-radius: 5px;
  background: #0d1117;
  font-size: 0.8rem;
  box-shadow: 0 4px 12px #0008;
}
#sheet-field input {
  width: 9rem;
  font-family: ui-monospace, monospace;
}
#wave-slider {
  position: relative;
  flex: none;
  height: 12px;
  /* Under the plot, and clear of the divider at the right sidebar. */
  margin: 3px 8px 1px 130px;
  border: 1px solid #30363d;
  border-radius: 6px;
  background: #161b22;
  cursor: pointer;
  touch-action: none;
}
#wave-thumb {
  position: absolute;
  top: 0;
  bottom: 0;
  min-width: 10px;
  border-radius: 5px;
  background: #388bfd55;
  border: 1px solid #388bfd;
  box-sizing: border-box;
  cursor: grab;
}
#wave-thumb .end {
  position: absolute;
  top: 0;
  bottom: 0;
  width: 6px;
  background: #388bfd;
  cursor: ew-resize;
}
#wave-thumb .end.from {
  left: 0;
  border-radius: 4px 0 0 4px;
}
#wave-thumb .end.to {
  right: 0;
  border-radius: 0 4px 4px 0;
}
#wave-hover,
#sheet-hover {
  position: absolute;
  z-index: 5;
  transform: translate(14px, 14px);
  padding: 0.2rem 0.45rem;
  border: 1px solid #30363d;
  border-radius: 4px;
  background: #0d1117;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 0.8rem;
  white-space: nowrap;
  pointer-events: none;
  box-shadow: 0 4px 12px #0008;
}
#wave-hover.left,
#sheet-hover.left {
  transform: translate(calc(-100% - 14px), 14px);
}
#wave-field {
  position: absolute;
  z-index: 6;
  transform: translate(-50%, 0);
  display: flex;
  flex-direction: column;
  gap: 0.2rem;
  padding: 0.35rem 0.45rem;
  border: 1px solid #388bfd;
  border-radius: 5px;
  background: #0d1117;
  font-size: 0.8rem;
  box-shadow: 0 4px 12px #0008;
}
#wave-field input {
  width: 9rem;
  font-family: ui-monospace, monospace;
}
#wave-field-error {
  margin: 0;
  max-width: 14rem;
  color: #f85149;
}
#sheet-field-error {
  margin: 0;
  max-width: 14rem;
  color: #f85149;
}
#tables {
  position: absolute;
  inset: 8px;
  z-index: 5;
  overflow: auto;
  padding: 0.5rem 1rem 1rem;
  border: 1px solid #26303a;
  border-radius: 6px;
  background: #101418;
  font-size: 0.85rem;
}
#tables h3 {
  margin: 1rem 0 0.4rem;
  font-size: 0.9rem;
}
#tables table {
  border-collapse: collapse;
}
#tables th,
#tables td {
  padding: 0.15rem 0.5rem;
  border: 1px solid #26303a;
  text-align: left;
  font-variant-numeric: tabular-nums;
}
#tables .close {
  float: right;
}
#tables .maps {
  display: flex;
  flex-wrap: wrap;
  gap: 1rem;
}
#tables figure {
  margin: 0;
}
#tables .kmap td {
  text-align: center;
  min-width: 1.5rem;
}
#tables .kmap td.one {
  background: #1f3a25;
}
#tables .kmap td.any {
  color: #8b949e;
}
#tables .equation {
  display: block;
  margin-top: 0.3rem;
}
#menu {
  position: absolute;
  z-index: 10;
  display: flex;
  flex-direction: column;
  min-width: 11rem;
  padding: 0.25rem;
  border: 1px solid #26303a;
  border-radius: 6px;
  background: #101418;
  box-shadow: 0 6px 18px #00000080;
  font-size: 0.85rem;
}
#menu button {
  display: flex;
  justify-content: space-between;
  gap: 1.5rem;
  border: none;
  background: none;
  text-align: left;
  padding: 0.3rem 0.6rem;
}
#menu button:hover:not(:disabled),
#menu button:focus-visible {
  background: #1f6feb40;
  outline: none;
}
#menu button:disabled {
  color: #6e7681;
}
#menu kbd {
  color: #8b949e;
  font-family: inherit;
}
#menu hr {
  width: 100%;
  margin: 0.25rem 0;
  border: none;
  border-top: 1px solid #26303a;
}
/* Over the top of the sheet, so that the canvas is the size it was. */
#trail {
  position: absolute;
  top: 6px;
  left: 8px;
  display: flex;
  align-items: center;
  gap: 0.3rem;
  padding: 0.2rem 0.5rem;
  border: 1px solid #26303a;
  border-radius: 4px;
  background: #101418e0;
  font-size: 0.8rem;
}
#trail button {
  padding: 0 0.35rem;
  font-size: 0.8rem;
}
#trail button.on {
  color: #f0b72f;
}
#trail .sep,
#trail .note {
  color: #8b949e;
}
#tree ul {
  list-style: none;
  margin: 0;
  padding: 0;
}
#tree li {
  display: flex;
  align-items: center;
  gap: 0.25rem;
  border-radius: 4px;
}
#tree li.on {
  background: #18212b;
}
#tree .name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  text-align: left;
  background: none;
  border-color: transparent;
  padding-left: 0.25rem;
}
#tree li.on .name {
  color: #f0b72f;
}
#tree .top {
  color: #8b949e;
  font-size: 0.8rem;
  padding-right: 0.25rem;
}
#sheet > canvas {
  flex: 1;
  min-height: 0;
  height: auto;
}
/* Whole pixels tall, so that both canvases are. */
#wave {
  position: relative;
  flex: none;
  display: flex;
  flex-direction: column;
  border-top: 1px solid #26303a;
  box-sizing: border-box;
}
#wave.full {
  flex: 1;
  min-height: 0;
  border-top: none;
}
#sim-bar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 0.35rem;
  box-sizing: border-box;
  height: 36px;
  padding: 0 0.75rem;
  border-top: 1px solid #26303a;
  background: #0f1318;
  font-size: 0.85rem;
  white-space: nowrap;
  overflow-x: auto;
}
#sim-bar button,
#sim-bar select {
  min-height: 26px;
}
#sim-bar .divider {
  flex: none;
  width: 1px;
  height: 18px;
  background: #26303a;
}
#sim-bar-time {
  color: #8b949e;
  font-variant-numeric: tabular-nums;
}
#wave-find {
  width: 9rem;
}
#wave-bar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 0.5rem;
  box-sizing: border-box;
  height: 26px;
  padding: 0 0.75rem;
  font-size: 0.8rem;
  color: #8b949e;
  white-space: nowrap;
  overflow: hidden;
}
#wave-bar button,
#wave-bar select {
  padding: 0 0.4rem;
  font-size: 0.8rem;
}
#wave-selected {
  color: #f0b72f;
}
#wave-cursor {
  font-variant-numeric: tabular-nums;
}
#waveform {
  flex: 1;
  min-height: 0;
}
section {
  padding: 0.5rem 0.75rem;
  border-bottom: 1px solid #26303a;
}
h2 {
  margin: 0.25rem 0 0.4rem;
  font-size: 0.8rem;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: #8b949e;
}
ul {
  list-style: none;
  margin: 0;
  padding: 0;
}
input,
select {
  box-sizing: border-box;
  min-width: 0;
  background: #0b0e11;
  color: inherit;
  border: 1px solid #26303a;
  border-radius: 4px;
  padding: 0.15rem 0.4rem;
  font: inherit;
  font-size: 0.85rem;
}
input:focus,
select:focus {
  outline: none;
  border-color: #58a6ff;
}
/* At least 4.5:1 on the page's background (WCAG 1.4.3). */
input::placeholder,
textarea::placeholder {
  color: #8b949e;
  opacity: 1;
}
#project-name {
  flex: none;
  width: 11rem;
  border-color: transparent;
  background: transparent;
}
#project-name:hover {
  border-color: #26303a;
}
#manual-link {
  color: #58a6ff;
  font-size: 0.85rem;
}
#dirty {
  width: 0.6rem;
  margin-right: -0.6rem;
  color: #f0b72f;
  font-size: 0.8rem;
}
/* The File menu: a button, and below it the menu while it is open. */
#file {
  position: relative;
  flex: none;
}
#files {
  position: absolute;
  z-index: 40;
  top: calc(100% + 4px);
  left: 0;
  display: flex;
  flex-direction: column;
  min-width: 13rem;
  padding: 4px;
  background: #161b22;
  border: 1px solid #30363d;
  border-radius: 6px;
  box-shadow: 0 8px 24px rgb(0 0 0 / 40%);
}
#files button {
  display: flex;
  justify-content: space-between;
  gap: 1.5rem;
  min-height: 28px;
  text-align: left;
  border-color: transparent;
  background: none;
}
#files button:hover,
#files button:focus-visible {
  background: #1f2937;
}
#files hr {
  width: 100%;
  margin: 4px 0;
  border: none;
  border-top: 1px solid #30363d;
}
kbd {
  color: #8b949e;
  font: inherit;
  font-size: 0.8rem;
}
header .divider {
  flex: none;
  width: 1px;
  height: 20px;
  background: #26303a;
}
#views {
  display: flex;
  gap: 0.25rem;
}
/* Every control shows where the keyboard is (WCAG 2.4.7). */
:focus-visible {
  outline: 2px solid #58a6ff;
  outline-offset: 2px;
}
canvas:focus-visible {
  outline-offset: -2px;
}
canvas.panning {
  cursor: grab;
}
#properties label .field-error {
  grid-column: 1 / -1;
  overflow: visible;
  color: #f85149;
  font-size: 0.8rem;
  white-space: normal;
}
[aria-invalid="true"] {
  border-color: #f85149;
}
#modules li {
  display: flex;
  align-items: center;
  gap: 0.25rem;
  margin: 0 -0.25rem;
  padding: 0 0.25rem;
  border-radius: 4px;
}
#modules li.on {
  background: #18212b;
}
#modules .name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  text-align: left;
  background: none;
  border-color: transparent;
  padding-left: 0;
}
#modules li.on .name {
  color: #f0b72f;
}
#modules .top {
  color: #8b949e;
  font-size: 0.8rem;
}
#modules .small {
  visibility: hidden;
  padding: 0 0.3rem;
  font-size: 0.8rem;
}
#modules li:hover .small,
#modules .small:focus {
  visibility: visible;
}
#modules form {
  display: flex;
  gap: 0.25rem;
  margin-top: 0.4rem;
}
#modules form input {
  flex: 1;
}
#palette {
  flex: 1;
  border-bottom: none;
}
#palette-search {
  width: 100%;
  box-sizing: border-box;
  margin-bottom: 0.5rem;
  font-size: 0.8rem;
}
#palette summary {
  margin: 0 0 0.3rem;
  color: #8b949e;
  font-size: 0.8rem;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  cursor: pointer;
}
#palette .entries {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0.25rem;
  margin-bottom: 0.6rem;
}
#palette button {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  padding: 0.15rem 0.2rem;
  font-size: 0.8rem;
}
#properties label {
  display: grid;
  grid-template-columns: 6.5rem 1fr;
  align-items: center;
  gap: 0.4rem;
  margin-bottom: 0.25rem;
}
#properties label span {
  overflow: hidden;
  text-overflow: ellipsis;
  color: #8b949e;
}
#properties output {
  overflow-wrap: anywhere;
}
#connections h3 {
  margin: 0.6rem 0 0.3rem;
  font-size: 0.8rem;
  font-weight: 600;
  color: #8b949e;
}
#connections ul {
  margin: 0;
  padding: 0;
  list-style: none;
}
#connections li {
  display: grid;
  grid-template-columns: 6.5rem 1fr;
  align-items: center;
  gap: 0.4rem;
  margin-bottom: 0.15rem;
}
#connections .role {
  color: #8b949e;
}
#connections button {
  justify-self: start;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 0 0.2rem;
  background: none;
  border-color: transparent;
  text-align: left;
}
#connections button:hover {
  text-decoration: underline;
}
#connections li.warn span:last-child {
  color: #f0b72f;
}
#problems {
  flex: 1;
}
#problems .count {
  color: #e6edf3;
}
#problems li {
  margin-bottom: 0.35rem;
  overflow-wrap: anywhere;
  color: #f0b72f;
}
#problems li.place {
  cursor: pointer;
}
#problems li.place:hover {
  text-decoration: underline;
}
#problems li.none {
  color: #5c6773;
}
#keys {
  padding: 0.5rem 0.75rem;
  color: #8b949e;
}
#keys summary {
  cursor: pointer;
}
#keys dl {
  margin: 0.4rem 0 0;
}
#keys dt {
  color: #e6edf3;
}
#keys dd {
  margin: 0 0 0.3rem;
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
  white-space: nowrap;
}
#hint {
  overflow: hidden;
  text-overflow: ellipsis;
}
#sim label {
  display: grid;
  grid-template-columns: 6.5rem 1fr;
  align-items: center;
  gap: 0.4rem;
  margin-bottom: 0.25rem;
}
#sim .port-note {
  grid-column: 1 / -1;
  margin-top: -0.15rem;
  color: #8b949e;
  font-size: 0.8rem;
  line-height: 1.3;
}
#sim .value-name {
  color: #8b949e;
}
#sim select[data-act="named"] {
  min-width: 0;
}
#sim label > span:first-child {
  overflow: hidden;
  text-overflow: ellipsis;
  color: #8b949e;
}
#sim .bit {
  display: flex;
  gap: 0.25rem;
}
#sim .bit [data-act="value"] {
  min-width: 2rem;
  font-variant-numeric: tabular-nums;
}
#sim .bit [data-act="period"] {
  width: 3.5rem;
}
#sim .bit [data-act="clock"] {
  font-size: 0.8rem;
}
#sim-controls {
  display: flex;
  flex-wrap: wrap;
  gap: 0.25rem;
  margin-bottom: 0.5rem;
}
#sim-controls button,
#sim-controls select {
  padding: 0.1rem 0.4rem;
  font-size: 0.8rem;
}
#sim-many {
  width: 3.5rem;
}
#sim-controls .break {
  flex-basis: 100%;
  height: 0;
}
#sim-controls .note {
  flex-basis: 100%;
  margin: 0.2rem 0 0;
}
#sim output {
  color: #f0e68c;
  font-variant-numeric: tabular-nums;
}
#sim .count {
  color: #e6edf3;
  text-transform: none;
  letter-spacing: 0;
}
#sim p {
  margin: 0 0 0.4rem;
  color: #8b949e;
}
#sim #sim-then {
  color: #f0b72f;
}
#sim #sim-then button {
  margin-left: 0.3rem;
  padding: 0 0.4rem;
  font-size: 0.8rem;
}
#sim #sim-error {
  color: #f85149;
  overflow-wrap: anywhere;
}
#sim-toggle {
  margin-left: 0.5rem;
}
#hint.refused {
  color: #f85149;
}
#sim-run.stopped {
  background: #b62324;
  border-color: #f85149;
  color: #fff;
}
#sim-run.stopped:disabled {
  background: #3d1d1f;
  border-color: #6e3630;
  color: #8b949e;
}
#sim-pause.running {
  background: #1a7f37;
  border-color: #3fb950;
  color: #fff;
}
</style>
