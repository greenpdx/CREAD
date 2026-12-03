// The page's end of the simulator's worker: a request goes out, a
// promise of the simulation's state comes back.

import type { Answer, Request } from "./sim.worker";

type Body = Request extends infer Each ? (Each extends { id: number } ? Omit<Each, "id"> : never) : never;

export interface SimInput {
  id: string;
  name: string;
  width: number;
  /// Its bits, the most significant first.
  bits: string | null;
  /// Its value as it can be typed back.
  text: string | null;
  /// Its period, if it is a clock.
  clock: number | null;
  /// What opening the simulation again takes to keep it as it is.
  keep: string | null;
}

export interface SimOutput {
  id: string;
  name: string;
  width: number;
  bits: string;
  /// As it is written on the sheet: a bit, or hex.
  text: string;
}

export interface SimState {
  time: number;
  /// The period of the fastest clock, if any input is one.
  cycle: number | null;
  /// Whether registers powered up as zero, and not as X.
  zero: boolean;
  /// What the history takes, in bytes, and the time it starts at: after
  /// zero once the oldest of it has been dropped.
  history: number;
  from: number;
  /// The memory the worker has taken in all, in bytes.
  memory: number;
  /// The bits of every port and net of the level being looked at, by
  /// ID, and which level that is: its path, the IDs of the instances
  /// from the top joined by `/`, empty for the top.
  values: Record<string, string>;
  /// Of the state machine at the level looked at: what the run has been
  /// through, by ID; null if it is not a machine.
  visited: { states: string[]; transitions: string[] } | null;
  look: string;
  inputs: SimInput[];
  outputs: SimOutput[];
  /// How many inputs set from a time past there are to undo.
  undo: number;
  /// How many of a testbench's own wires and regs the run has kept.
  watched: number;
  /// The serial console, if one is attached: its lines, its bit in
  /// cycles, how many bytes it has read, how many it has still to send,
  /// and how many came with no stop bit.
  console: SimConsole | null;
}

export interface SimConsole {
  tx: string | null;
  rx: string | null;
  cycles: number;
  length: number;
  queued: number;
  broken: number;
}

/// A testbench's run: what it printed, each with its time and line;
/// what failed; whether it reached `$finish`.
export interface BenchRun {
  entries: { time: number; line: number; text: string; failed: boolean }[];
  failures: { time: number; line: number; message: string }[];
  finished: boolean;
  dumpfile: string | null;
  /// What `$dumpvars` named: how many levels (0 for all) from which
  /// place, by the names of the instances on the way ("" for the top).
  dumps: [number, string][];
  /// The testbench's own wires and regs its run kept, by name and width,
  /// once a `$dumpvars` named it; and the testbench module's name.
  watched: [string, number][];
  module: string;
  time: number;
}

/// A breakpoint, as the simulator has it.
export interface Breakpoint {
  id: number;
  signal: string;
  condition: string;
  enabled: boolean;
  hits: number;
}

/// A breakpoint that came true and stopped a run: the value in hex.
export interface BreakHit {
  id: number;
  signal: string;
  condition: string;
  value: string;
  time: number;
}

export class Simulator {
  private worker = new Worker(new URL("./sim.worker.ts", import.meta.url), { type: "module" });
  private waiting = new Map<number, { resolve: (answer: SimState | string | null) => void; reject: (error: Error) => void }>();
  private next = 1;
  /// Told where a run has got to, about once a frame: the state, cycles
  /// a second, whether it has stopped, and why if it stopped by itself.
  onRun: (state: SimState, rate: number, stopped: boolean, error?: string, hit?: BreakHit) => void = () => {};
  /// Told when steps or cycles asked for stopped at a breakpoint, before
  /// the answer.
  onHit: (hit: BreakHit) => void = () => {};

  constructor() {
    this.worker.onmessage = (event: MessageEvent<Answer>) => {
      if ("run" in event.data) {
        const hit = event.data.hit ? (JSON.parse(event.data.hit) as BreakHit) : undefined;
        this.onRun(JSON.parse(event.data.state) as SimState, event.data.rate, event.data.stopped, event.data.error, hit);
        return;
      }
      if ("hit" in event.data && event.data.hit) this.onHit(JSON.parse(event.data.hit) as BreakHit);
      const waiter = this.waiting.get(event.data.id);
      this.waiting.delete(event.data.id);
      if ("error" in event.data) {
        waiter?.reject(new Error(event.data.error));
      } else if ("window" in event.data) {
        waiter?.resolve(event.data.window);
      } else {
        waiter?.resolve(event.data.state === null ? null : (JSON.parse(event.data.state) as SimState));
      }
    };
    this.worker.onerror = (event) => {
      for (const waiter of this.waiting.values()) {
        waiter.reject(new Error(event.message || "the simulator's worker failed to start"));
      }
      this.waiting.clear();
    };
  }

  private ask(body: Body): Promise<SimState | string | null> {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.worker.postMessage({ id, ...body });
    });
  }

  /// Starts simulating a project from its files, with these inputs
  /// given these values from the start.
  async open(paths: string[], texts: string[], zero: boolean, keep: [string, string][]): Promise<SimState> {
    const state = await this.ask({ kind: "open", paths, texts, zero, keepNames: keep.map(([name]) => name), keepTexts: keep.map(([, text]) => text) });
    return state as SimState;
  }

  /// Answers a waveform's request from the history, both as JSON. A run
  /// in hand goes on.
  async window(request: string): Promise<string> {
    return (await this.ask({ kind: "window", request })) as string;
  }

  /// Gives an input a value, from text.
  async set(input: string, value: string): Promise<SimState> {
    return (await this.ask({ kind: "set", input, value })) as SimState;
  }

  /// What every port and net carried at a time: the bits of each by
  /// its ID. A run in hand goes on.
  async at(time: number): Promise<Record<string, string>> {
    return JSON.parse((await this.ask({ kind: "at", time })) as string) as Record<string, string>;
  }

  /// Chooses the level whose values the state has, by its path. A run
  /// in hand goes on.
  async look(path: string): Promise<SimState> {
    return (await this.ask({ kind: "look", path })) as SimState;
  }

  /// The run so far as the text of a VCD file, and what has been done
  /// to the inputs as the text of a bench file. A run in hand goes on.
  async vcd(): Promise<string> {
    return (await this.ask({ kind: "vcd" })) as string;
  }

  async bench(): Promise<string> {
    return (await this.ask({ kind: "bench" })) as string;
  }

  /// A run put back from a bench, as `bench` gave it: played from time
  /// zero to where it was taken, its waveform with it.
  async restore(text: string): Promise<SimState> {
    return (await this.ask({ kind: "restore", text })) as SimState;
  }

  /// Any other request: each answers with the state after it.
  async ask_for(body: { kind: "clock"; input: string; period: number } | { kind: "from"; input: string; time: number; value: string } | { kind: "clock-from"; input: string; time: number; period: number } | { kind: "unfrom" } | { kind: "edges" | "cycles"; count: number } | { kind: "reset"; zero: boolean } | { kind: "run"; rate: number } | { kind: "pause" }): Promise<SimState> {
    return (await this.ask(body)) as SimState;
  }

  /// Plays a testbench from time zero: its run is then what is
  /// simulated. A testbench that cannot be played is an error, its
  /// problems a line each.
  async testbench(name: string, text: string, limit: number): Promise<{ run: BenchRun; state: SimState }> {
    return JSON.parse((await this.ask({ kind: "testbench", name, text, limit })) as string) as { run: BenchRun; state: SimState };
  }

  /// Attaches a serial console to the top module's lines (an empty name
  /// for none), a bit `cycles` cycles; with 0, lets it go. A run in hand
  /// goes on.
  async console(tx: string, rx: string, cycles: number): Promise<SimState> {
    return (await this.ask({ kind: "console", tx, rx, cycles })) as SimState;
  }

  /// Text sent on the console's line in. A run in hand goes on.
  async consoleSend(text: string): Promise<SimState> {
    return (await this.ask({ kind: "console-send", text })) as SimState;
  }

  /// What the console has read from its `from`th byte on.
  async consoleRead(from: number): Promise<string> {
    return (await this.ask({ kind: "console-read", from })) as string;
  }

  /// Breakpoints: each change answered with all of them. A run in hand
  /// goes on.
  async breakAdd(signal: string, condition: string): Promise<Breakpoint[]> {
    return JSON.parse((await this.ask({ kind: "break-add", signal, condition })) as string) as Breakpoint[];
  }

  async breakRemove(breakId: number): Promise<Breakpoint[]> {
    return JSON.parse((await this.ask({ kind: "break-remove", breakId })) as string) as Breakpoint[];
  }

  async breakEnable(breakId: number, on: boolean): Promise<Breakpoint[]> {
    return JSON.parse((await this.ask({ kind: "break-enable", breakId, on })) as string) as Breakpoint[];
  }

  async breaks(): Promise<Breakpoint[]> {
    return JSON.parse((await this.ask({ kind: "breaks" })) as string) as Breakpoint[];
  }

  /// Every signal a breakpoint can be put on, and its width.
  async signalNames(): Promise<[string, number][]> {
    return JSON.parse((await this.ask({ kind: "signal-names" })) as string) as [string, number][];
  }

  async close(): Promise<void> {
    await this.ask({ kind: "close" });
  }

  stop() {
    this.worker.terminate();
  }
}
