// A run's layout, off the page's thread: its GDS read once, and then what
// each view of it shows, as `creda_layout`'s scene finds it, each cell kept
// once however many times it is placed. Nothing here is as large as the
// chip: a view gives what it shows, its cells too small to see drawn as
// boxes. The page asks and gets one answer to each question; it never
// waits on one for a frame.

import init, { LayoutView } from "../pkg/creda_web.js";

type Rect = [number, number, number, number];

export type LayoutRequest =
  /// The GDS, drawn as `pdk` is (see `tech`).
  | { id: number; kind: "open"; gds: Uint8Array; pdk: string }
  /// Its process read from its files: its KLayout `.lyp` and its stack,
  /// either empty to keep what is known.
  | { id: number; kind: "tech"; lyp: string; stack: string }
  /// What a view shows: its rectangle in GDS units, how many of them a
  /// pixel is, and its labels too if asked for.
  | { id: number; kind: "draw"; view: Rect; perPixel: number; labels: boolean }
  /// The DEF, to name what is under the pointer.
  | { id: number; kind: "def"; text: string }
  | { id: number; kind: "at"; x: number; y: number }
  /// A layer raised into solids, as much as a view shows.
  | { id: number; kind: "solid"; index: number; view: Rect; perPixel: number };

export interface LayoutAnswer {
  id: number;
  error?: string;
  top?: string;
  perMicron?: number;
  bounds?: number[];
  /// The layers, as JSON.
  layers?: string;
  /// What is known of its process, as JSON: `{pdk, named, stacked}`.
  tech?: string;
  /// What a view shows, as `LayoutView.draw` packs it.
  packed?: Int32Array;
  /// Its labels, as JSON.
  labels?: string;
  /// What the DEF read said, as JSON.
  def?: string;
  /// What is under a point, as JSON.
  here?: string;
  solid?: Float32Array;
}

const ready = init();
let view: LayoutView | null = null;

self.onmessage = async (event: MessageEvent<LayoutRequest>) => {
  await ready;
  const asked = event.data;
  const answer: LayoutAnswer = { id: asked.id };
  const transfer: Transferable[] = [];
  try {
    switch (asked.kind) {
      case "open":
        view?.free();
        view = null;
        view = new LayoutView(asked.gds, asked.pdk);
        answer.top = view.top();
        answer.perMicron = view.per_micron();
        answer.bounds = Array.from(view.bounds());
        answer.layers = view.layers();
        answer.tech = view.tech();
        break;
      case "tech":
        if (!view) throw new Error("no layout read");
        view.read_tech(asked.lyp, asked.stack);
        answer.layers = view.layers();
        answer.tech = view.tech();
        break;
      case "draw": {
        if (!view) throw new Error("no layout read");
        const [x0, y0, x1, y1] = asked.view;
        answer.packed = view.draw(x0, y0, x1, y1, asked.perPixel, asked.labels);
        answer.labels = asked.labels ? view.drawn_labels() : "[]";
        transfer.push(answer.packed.buffer);
        break;
      }
      case "def":
        if (!view) throw new Error("no layout read");
        answer.def = view.read_def(asked.text);
        break;
      case "at":
        answer.here = view ? view.at(asked.x, asked.y) : "[]";
        break;
      case "solid": {
        if (!view) throw new Error("no layout read");
        const [x0, y0, x1, y1] = asked.view;
        answer.solid = view.solid(asked.index, x0, y0, x1, y1, asked.perPixel);
        transfer.push(answer.solid.buffer);
        break;
      }
    }
  } catch (error) {
    answer.error = error instanceof Error ? error.message : String(error);
  }
  (self as unknown as Worker).postMessage(answer, transfer);
};
