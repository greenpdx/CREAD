// The AWS agent (`creda-fpga serve`, in the server's repository), called from the page: builds of a
// design for an F2 FPGA, and sessions of one on an F2, driven. The agent
// holds the AWS credentials; the page holds only its token. It answers
// cross-origin with CORS and `Cross-Origin-Resource-Policy`, as the page,
// cross-origin isolated, needs.

/// `VITE_AWS_AGENT` in the `.env` at the repository's root (see
/// `.env.example`), or an agent on this machine.
export const DEFAULT_AGENT: string = import.meta.env.VITE_AWS_AGENT || "https://localhost:8090";

export interface AwsRun {
  id: string;
  top?: string;
  /// `starting`, `preparing`, `building`, `imaging`, `built`, `failed`.
  build: string;
  detail: string;
  afi?: string | null;
  agfi?: string | null;
  /// The AFI's state: `pending`, `available`, `failed`.
  image?: string | null;
  over?: boolean;
}

export interface AwsSession {
  id: string;
  run: string;
  instance: string;
  state: string;
  address?: string | null;
  /// `starting`, `preparing`, `loading`, `ready`, `failed`, `ended`.
  status: string;
  detail: string;
}

export interface MapPort {
  name: string;
  width: number;
  offset: number;
  words: number;
}

export interface DesignMap {
  top: string;
  inputs: MapPort[];
  outputs: MapPort[];
  clocks: string[];
}

/// A built run's placement and routing on the FPGA, as the agent reads it
/// from the run's interchange files: boxes are `[top row, left column,
/// bottom row, right column]`, both ends in.
export interface FpgaLayout {
  part: string;
  /// The design's sites, with a margin.
  region: [number, number, number, number] | null;
  /// All that is drawn: routes reach far, to AWS's shell and its clock.
  reach: [number, number, number, number] | null;
  sites: { site: string; type: string; tile: string; row: number; column: number; cells: { cell: string; type: string; bel: string }[] }[];
  /// Each path the tiles it goes through, as `[row, column]`.
  nets: { net: string; type: string; pips: number; sinks: number; paths: [number, number][][] }[];
  missing: string[];
  counts: { cells: Record<string, number>; sites: Record<string, number>; nets: number; routed: number; pips: number; constants: number };
  utilization: string;
  routes: string;
  grid: { rows: number; columns: number };
}

/// The part's tiles in a window: `[name, type, row, column, [[site, type]]]`.
export type FpgaTile = [string, string, number, number, [string, string][]];

export interface Reading {
  outputs: Record<string, string>;
  cycles: number;
}

/// One thing the builds and runs need, and how to make it ready.
export interface Check {
  key: string;
  ok: boolean;
  text: string;
  /// `setup`: the page does it; `hand`: on the agent's machine; `link`:
  /// in AWS's console.
  fix?: { how: "setup" | "hand" | "link"; text: string; link?: string | null } | null;
}

export interface Running {
  kind: "build" | "session";
  id: string;
  instance: string;
  type: string;
  since: number;
  hourly: number | null;
  so_far: number | null;
}

export interface Costs {
  running: Running[];
  hourly: number;
  limit: number;
  region: string;
  prices: { build: number | null; build_type: string; run: number | null; run_type: string };
}

/// Dollars, as `$1.98`; or what is not known.
export const dollars = (value: number | null | undefined): string => (value === null || value === undefined ? "price not known" : `$${value.toFixed(2)}`);

/// Whether nothing more will happen to a run.
export const runOver = (run: AwsRun): boolean => run.build === "failed" || ["available", "failed", "unavailable"].includes(run.image ?? "");

/// A run's state in a word: its AFI's once it has one.
export const runState = (run: AwsRun): string => (run.image ? `AFI ${run.image}` : run.build);

export class AwsAgent {
  constructor(
    readonly url: string,
    readonly token = "",
  ) {}

  private async call(path: string, init: RequestInit = {}): Promise<Response> {
    const headers: Record<string, string> = {};
    if (this.token) headers.Authorization = `Bearer ${this.token}`;
    if (init.body !== undefined) headers["Content-Type"] = "application/json";
    let response: Response;
    try {
      response = await fetch(`${this.url.replace(/\/+$/, "")}/api/aws${path}`, { ...init, headers });
    } catch {
      throw new Error(`the agent at ${this.url} does not answer: is \`creda-fpga serve\` running?`);
    }
    if (!response.ok) {
      const text = await response.text();
      let error = text.trim();
      try {
        error = (JSON.parse(text) as { error?: string }).error ?? error;
      } catch {
        // Not JSON: the text as it is.
      }
      throw new Error(error || `${response.status}`);
    }
    return response;
  }

  private async json<T>(path: string, init: RequestInit = {}): Promise<T> {
    return (await (await this.call(path, init)).json()) as T;
  }

  health(): Promise<{ agent: string; token: boolean }> {
    return this.json("/health");
  }

  doctor(): Promise<{ ready: boolean; checks: Check[] }> {
    return this.json("/doctor");
  }

  setup(region: string, limit: number | null): Promise<{ said: string[] }> {
    return this.json("/setup", { method: "POST", body: JSON.stringify(limit === null ? { region } : { region, limit }) });
  }

  limit(limit: number): Promise<{ limit: number }> {
    return this.json("/limit", { method: "POST", body: JSON.stringify({ limit }) });
  }

  costs(): Promise<Costs> {
    return this.json("/costs");
  }

  async stopBuild(id: string): Promise<void> {
    await this.call(`/runs/${encodeURIComponent(id)}`, { method: "DELETE" });
  }

  async reports(id: string): Promise<string[]> {
    return (await this.json<{ reports: string[] }>(`/runs/${encodeURIComponent(id)}/reports`)).reports;
  }

  async report(id: string, name: string): Promise<string> {
    return (await this.call(`/runs/${encodeURIComponent(id)}/reports/${encodeURIComponent(name)}`)).text();
  }

  /// A run deleted: its AFI and its files. Refused while a machine of it
  /// runs, or it is on an F2. What was done, in words.
  async deleteRun(id: string): Promise<string[]> {
    return (await this.json<{ said: string[] }>(`/runs/${encodeURIComponent(id)}/delete`, { method: "POST" })).said;
  }

  /// A built run's layout: 404 until its interchange files are made.
  layout(id: string): Promise<FpgaLayout> {
    return this.json(`/runs/${encodeURIComponent(id)}/layout`);
  }

  /// The part's tiles in a window of rows and columns, both ends in.
  async tiles(id: string, rows: [number, number], columns: [number, number]): Promise<FpgaTile[]> {
    return (await this.json<{ tiles: FpgaTile[] }>(`/runs/${encodeURIComponent(id)}/layout/tiles?rows=${rows[0]}..${rows[1]}&cols=${columns[0]}..${columns[1]}`)).tiles;
  }

  async runs(): Promise<AwsRun[]> {
    return (await this.json<{ runs: AwsRun[] }>("/runs")).runs;
  }

  run(id: string): Promise<AwsRun> {
    return this.json(`/runs/${encodeURIComponent(id)}`);
  }

  async log(id: string): Promise<string> {
    return (await this.call(`/runs/${encodeURIComponent(id)}/log`)).text();
  }

  build(files: Record<string, string>, top: string): Promise<{ id: string; said: string[] }> {
    return this.json("/runs", { method: "POST", body: JSON.stringify({ files, top }) });
  }

  async sessions(): Promise<AwsSession[]> {
    return (await this.json<{ sessions: AwsSession[] }>("/sessions")).sessions;
  }

  start(run: string): Promise<{ id: string; said: string[] }> {
    return this.json("/sessions", { method: "POST", body: JSON.stringify({ run }) });
  }

  async stop(id: string): Promise<void> {
    await this.call(`/sessions/${encodeURIComponent(id)}`, { method: "DELETE" });
  }

  map(id: string): Promise<DesignMap> {
    return this.json(`/sessions/${encodeURIComponent(id)}/map`);
  }

  /// A run's cycles on the session's design: each cycle's inputs written,
  /// its outputs read, one cycle stepped. What was read, each cycle.
  /// A run's cycles, for `replay`: its inputs at each cycle of its clock,
  /// as the design's map places them; the agent works them out of the VCD.
  cycles(vcd: string, map: DesignMap, scope: string): Promise<{ inputs: string[]; cycles: string[][]; count: number; clock: string; scope: string }> {
    return this.json("/cycles", { method: "POST", body: JSON.stringify({ vcd, map, scope }) });
  }

  /// What the F2 read (`replay`'s answer) compared with the run, by the agent.
  compare<T>(vcd: string, map: DesignMap, scope: string, readings: { outputs: string[]; cycles: string[][] }): Promise<T> {
    return this.json("/compare", { method: "POST", body: JSON.stringify({ vcd, map, scope, readings }) });
  }

  replay(id: string, cycles: { inputs: string[]; cycles: string[][] }): Promise<{ outputs: string[]; cycles: string[][] }> {
    return this.json(`/sessions/${encodeURIComponent(id)}/replay`, { method: "POST", body: JSON.stringify({ inputs: cycles.inputs, cycles: cycles.cycles }) });
  }

  io(id: string, set: Record<string, string>, step: number): Promise<Reading> {
    return this.json(`/sessions/${encodeURIComponent(id)}/io`, { method: "POST", body: JSON.stringify({ set, step }) });
  }
}
