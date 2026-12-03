// The simulator, off the main thread. The page sends a request and gets
// one answer to it; nothing here is ever waited for by a frame.
//
// The worker holds one simulation at a time: of the project last opened.
// Every answer that is not an error carries its state, as JSON: the time
// and what every port and net of the top module carries.
//
// A run goes on between requests, in slices of a few milliseconds, and
// tells the page where it has got to about once a frame. Any request
// but a change of speed ends it.

import init, { Live } from "../pkg/creda_web.js";

export type Request =
  | { id: number; kind: "open"; paths: string[]; texts: string[]; zero: boolean; keepNames: string[]; keepTexts: string[] }
  | { id: number; kind: "set"; input: string; value: string }
  | { id: number; kind: "clock"; input: string; period: number }
  /// An input given a value, or made a clock, from a time already run:
  /// the run played again to where it was. And the last taken back.
  | { id: number; kind: "from"; input: string; time: number; value: string }
  | { id: number; kind: "clock-from"; input: string; time: number; period: number }
  | { id: number; kind: "unfrom" }
  | { id: number; kind: "edges"; count: number }
  | { id: number; kind: "cycles"; count: number }
  | { id: number; kind: "reset"; zero: boolean }
  /// A run put back: a bench, as `bench` gives it, played from time
  /// zero to where it was taken.
  | { id: number; kind: "restore"; text: string }
  /// Runs until paused. `rate` is cycles a second, or 0 for flat out.
  | { id: number; kind: "run"; rate: number }
  | { id: number; kind: "pause" }
  /// What a waveform needs to draw itself, as JSON. It reads the
  /// history and ends nothing: a run in hand goes on.
  | { id: number; kind: "window"; request: string }
  /// What every port and net carried at a time, as JSON. A run in hand
  /// goes on.
  | { id: number; kind: "at"; time: number }
  /// The run so far as the text of a VCD file, or what has been done to
  /// the inputs as the text of a bench file. A run in hand goes on.
  | { id: number; kind: "vcd" }
  /// Chooses the level whose values the state has: the IDs of the
  /// instances from the top down to it, joined by `/`. A run in hand
  /// goes on.
  | { id: number; kind: "look"; path: string }
  | { id: number; kind: "bench" }
  | { id: number; kind: "close" }
  /// A testbench played from time zero; answered with its run and the
  /// state after it, as JSON `{run, state}`.
  | { id: number; kind: "testbench"; name: string; text: string; limit: number }
  /// A serial console attached to the top module's lines (either may
  /// be empty, for none), a bit so many cycles; none if `cycles` is 0.
  /// Text sent on its line in; what it has read from a byte on. A run
  /// in hand goes on.
  | { id: number; kind: "console"; tx: string; rx: string; cycles: number }
  | { id: number; kind: "console-send"; text: string }
  | { id: number; kind: "console-read"; from: number }
  /// Breakpoints put, taken away, turned on or off, or listed; each
  /// answered with the list, as JSON. A run in hand goes on, and stops
  /// at them from the next cycle.
  | { id: number; kind: "break-add"; signal: string; condition: string }
  | { id: number; kind: "break-remove"; breakId: number }
  | { id: number; kind: "break-enable"; breakId: number; on: boolean }
  | { id: number; kind: "breaks" }
  /// Every signal a breakpoint can be put on, as JSON `[[name, width]]`.
  | { id: number; kind: "signal-names" };

export type Answer =
  /// `hit`, if steps or cycles stopped at a breakpoint: which, as JSON.
  | { id: number; state: string | null; hit?: string }
  | { id: number; window: string }
  | { id: number; error: string }
  /// Not an answer to anything: where a run has got to, how fast it is
  /// going in cycles a second, and whether it has stopped, with why if
  /// it stopped by itself.
  | { run: true; state: string; rate: number; stopped: boolean; error?: string; hit?: string };

const ready = init();
const post = (answer: Answer) => (self as unknown as Worker).postMessage(answer);
let live: Live | null = null;

/// How long a slice of a run is, and how often the page is told, in
/// milliseconds.
const SLICE = 8;
const TELL = 16;

/// The run in hand: a number that a newer run, or a pause, changes.
let running = 0;

/// Lets a waiting request in. A message to oneself, not a timer, which a
/// browser may hold back when the page is not in front.
const channel = new MessageChannel();
function giveWay(): Promise<void> {
  return new Promise((resolve) => {
    channel.port1.onmessage = () => resolve();
    channel.port2.postMessage(0);
  });
}
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

async function run(rate: number) {
  const mine = ++running;
  // Cycles to a slice when flat out: found by timing them.
  let chunk = 64;
  let told = performance.now();
  let since = told;
  let done = 0;
  let owed = 0;
  let last = told;
  let hit = "";
  try {
    while (running === mine && live) {
      const start = performance.now();
      if (rate > 0) {
        // So many a second: what is owed since the last look.
        owed += ((start - last) / 1000) * rate;
        last = start;
        const now = Math.min(Math.floor(owed), Math.max(1, Math.ceil(rate / 30)));
        if (now > 0) {
          hit = live.run_until(now);
          owed -= now;
          done += now;
        }
      } else {
        hit = live.run_until(chunk);
        done += chunk;
        const took = performance.now() - start;
        chunk = Math.max(1, Math.min(1 << 20, Math.round((chunk * SLICE) / Math.max(took, 0.05))));
      }
      if (hit) {
        // A breakpoint came true: the run stops there.
        running += 1;
        post({ run: true, state: live.state(), rate: 0, stopped: true, hit });
        return;
      }
      const now = performance.now();
      if (now - told >= TELL) {
        post({ run: true, state: live.state(), rate: (done * 1000) / (now - since), stopped: false });
        told = now;
        if (now - since > 1000) {
          since = now;
          done = 0;
        }
      }
      await (rate > 0 ? sleep(4) : giveWay());
    }
  } catch (error) {
    if (running === mine) {
      running += 1;
      post({ run: true, state: live ? live.state() : "null", rate: 0, stopped: true, error: error instanceof Error ? error.message : String(error) });
    }
  }
}

self.onmessage = async (event: MessageEvent<Request>) => {
  const request = event.data;
  try {
    await ready;
    if (request.kind === "window" || request.kind === "at" || request.kind === "vcd" || request.kind === "bench") {
      if (!live) {
        throw new Error("nothing is being simulated");
      }
      const text = request.kind === "at" ? live.values_at(request.time) : request.kind === "vcd" ? live.vcd() : request.kind === "bench" ? live.bench() : live.window(request.request);
      post({ id: request.id, window: text });
      return;
    }
    if (request.kind === "testbench") {
      running += 1;
      if (!live) {
        throw new Error("nothing is being simulated");
      }
      const run = live.play_testbench(request.name, request.text, request.limit);
      post({ id: request.id, window: `{"run":${run},"state":${live.state()}}` });
      return;
    }
    if (request.kind === "console" || request.kind === "console-send" || request.kind === "console-read") {
      if (!live) {
        throw new Error("nothing is being simulated");
      }
      if (request.kind === "console-read") {
        post({ id: request.id, window: live.console_read(request.from) });
        return;
      }
      if (request.kind === "console-send") {
        live.console_type(request.text);
      } else if (request.cycles > 0) {
        live.console_attach(request.tx, request.rx, request.cycles);
      } else {
        live.console_detach();
      }
      post({ id: request.id, state: live.state() });
      return;
    }
    if (request.kind.startsWith("break") || request.kind === "signal-names") {
      if (!live) {
        throw new Error("nothing is being simulated");
      }
      if (request.kind === "signal-names") {
        post({ id: request.id, window: live.signal_names() });
        return;
      }
      if (request.kind === "break-add") live.break_add(request.signal, request.condition);
      else if (request.kind === "break-remove") live.break_remove(request.breakId);
      else if (request.kind === "break-enable") live.break_enable(request.breakId, request.on);
      post({ id: request.id, window: live.breakpoints() });
      return;
    }
    if (request.kind === "look") {
      if (!live) {
        throw new Error("nothing is being simulated");
      }
      live.look(request.path);
      post({ id: request.id, state: live.state() });
      return;
    }
    // Whatever else is asked, a run in hand ends first.
    running += 1;
    let hit = "";
    if (request.kind === "open") {
      live?.free();
      live = null;
      live = new Live(request.paths, request.texts, request.zero, request.keepNames, request.keepTexts);
    } else if (request.kind === "close") {
      live?.free();
      live = null;
    } else if (!live) {
      throw new Error("nothing is being simulated");
    } else if (request.kind === "set") {
      live.set_input(request.input, request.value);
    } else if (request.kind === "clock") {
      live.set_clock(request.input, request.period);
    } else if (request.kind === "from") {
      live.set_input_from(request.input, request.time, request.value);
    } else if (request.kind === "clock-from") {
      live.set_clock_from(request.input, request.time, request.period);
    } else if (request.kind === "unfrom") {
      live.undo_set_from();
    } else if (request.kind === "edges") {
      live.step_edges(request.count);
    } else if (request.kind === "cycles") {
      hit = live.run_until(request.count);
    } else if (request.kind === "reset") {
      live.reset(request.zero);
    } else if (request.kind === "restore") {
      live.restore_bench(request.text);
    } else if (request.kind === "run") {
      // One cycle now, so that what cannot run says so in the answer.
      hit = live.run_until(1);
    }
    post({ id: request.id, state: live ? live.state() : null, ...(hit ? { hit } : {}) });
    // The run goes on after its answer, so that a breakpoint it meets at
    // once is told after the page has heard that it is running.
    if (request.kind === "run" && !hit) void run(request.rate);
  } catch (error) {
    post({ id: request.id, error: error instanceof Error ? error.message : String(error) });
  }
};
