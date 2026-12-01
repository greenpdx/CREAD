// The AWS agent (`creda aws serve`), called from the page: builds of a
// design for an F2 FPGA, and sessions of one on an F2, driven. The agent
// holds the AWS credentials; the page holds only its token. It answers
// cross-origin with CORS and `Cross-Origin-Resource-Policy`, as the page,
// cross-origin isolated, needs.

export const DEFAULT_AGENT = "http://192.0.2.10:8090";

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

export interface Reading {
  outputs: Record<string, string>;
  cycles: number;
}

export interface DoctorLine {
  ok: boolean;
  text: string;
}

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
      throw new Error(`the agent at ${this.url} does not answer: is \`creda aws serve\` running?`);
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

  async doctor(): Promise<DoctorLine[]> {
    return (await this.json<{ lines: DoctorLine[] }>("/doctor")).lines;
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
  replay(id: string, cycles: { inputs: string[]; cycles: string[][] }): Promise<{ outputs: string[]; cycles: string[][] }> {
    return this.json(`/sessions/${encodeURIComponent(id)}/replay`, { method: "POST", body: JSON.stringify({ inputs: cycles.inputs, cycles: cycles.cycles }) });
  }

  io(id: string, set: Record<string, string>, step: number): Promise<Reading> {
    return this.json(`/sessions/${encodeURIComponent(id)}/io`, { method: "POST", body: JSON.stringify({ set, step }) });
  }
}
