// The LibreLane server, called from the page: its seven own calls (runs
// listed, a run sent, its status, its log, its files listed, one file
// read, a run deleted), and `outputs`, where its key results are. The server sends CORS headers and
// `Cross-Origin-Resource-Policy: cross-origin`, so the page, cross-origin
// isolated as it is, may call it directly.

/// `VITE_FLOW_SERVER` in the `.env` at the repository's root (see
/// `.env.example`), or a server on this machine.
export const DEFAULT_SERVER: string = import.meta.env.VITE_FLOW_SERVER || "https://localhost:8080";

export interface RunStatus {
  id: string;
  status: string;
  design_name?: string;
  name?: string;
  pdk?: string;
  submitted_by?: string;
  created?: number;
  started?: number;
  runtime_s?: number;
  size_bytes?: number;
  metrics?: Record<string, unknown>;
  timing?: {
    setup_ws?: number;
    setup_tns?: number;
    setup_vio?: number;
    hold_ws?: number;
    hold_tns?: number;
    hold_vio?: number;
    corners?: Record<string, Record<string, number>>;
  };
  error?: string;
}

export interface RunFile {
  path: string;
  size: number;
  mtime: number;
}

export interface Corner {
  corner?: string;
  rc?: string;
  process?: string;
  path: string;
}

/// Where a run's key results are, as paths in the run.
export interface Outputs {
  netlist?: string;
  powered_netlist?: string;
  gds?: string;
  def?: string;
  lef?: string;
  odb?: string;
  sdc?: string;
  metrics?: string;
  render?: string;
  sdf?: Corner[];
  lib?: Corner[];
  spef?: Corner[];
}

export interface RunFilter {
  design?: string;
  user?: string;
  status?: string;
  name?: string;
  limit?: number;
  offset?: number;
}

export interface Job {
  design_name: string;
  name?: string;
  files: Record<string, string>;
  config: Record<string, unknown>;
  pdk?: string;
  /// How long it may take, in seconds, if not the server's own limit.
  timeout_s?: number;
}

/// One of LibreLane's settings, as the server's LibreLane has it.
export interface Variable {
  name: string;
  type: string;
  default: unknown;
  units: string | null;
  /// Given by the PDK, unless set.
  pdk: boolean;
  /// The steps of the flow that take it; none for the flow's own.
  steps: string[];
  description: string;
}

/// What a run's changes are when it is made again: the settings given
/// (`null` takes one away), its name, PDK and time limit.
export interface Changes {
  config?: Record<string, unknown>;
  name?: string | null;
  pdk?: string | null;
  timeout_s?: number | null;
}

/// The settings that are not LibreLane's, by name.
export function unknownSettings(config: Record<string, unknown>, variables: Variable[]): string[] {
  if (variables.length === 0) return [];
  const known = new Set(variables.map((variable) => variable.name));
  return Object.keys(config).filter((key) => !known.has(key));
}

/// The changes that make `before` into `after`: what is set anew or
/// otherwise, and `null` for what is taken away.
export function changesOf(before: Record<string, unknown>, after: Record<string, unknown>): Record<string, unknown> {
  const changes: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(after)) {
    if (JSON.stringify(before[key]) !== JSON.stringify(value)) changes[key] = value;
  }
  for (const key of Object.keys(before)) {
    if (!(key in after)) changes[key] = null;
  }
  return changes;
}

/// A path of a run as it stands in a URL: each part escaped, the slashes kept.
export const escapePath = (path: string): string => path.split("/").map(encodeURIComponent).join("/");

export const finished = (status: string): boolean => status === "succeeded" || status === "failed";

export class FlowServer {
  constructor(
    readonly url: string,
    readonly token = "",
  ) {}

  private address(path: string): string {
    return `${this.url.replace(/\/+$/, "")}${path}`;
  }

  private headers(json = false): Record<string, string> {
    const headers: Record<string, string> = {};
    if (this.token) headers.Authorization = `Bearer ${this.token}`;
    if (json) headers["Content-Type"] = "application/json";
    return headers;
  }

  private async call(path: string, init: RequestInit = {}): Promise<Response> {
    let response: Response;
    try {
      response = await fetch(this.address(path), { ...init, headers: { ...this.headers(init.body !== undefined), ...init.headers } });
    } catch {
      throw new Error(`the server at ${this.url} does not answer`);
    }
    if (!response.ok) {
      const text = await response.text();
      let error = text.trim();
      try {
        error = (JSON.parse(text) as { error?: string }).error ?? error;
      } catch {
        // Not JSON: the text as it is.
      }
      throw new Error(`${path}: ${response.status} ${error}`);
    }
    return response;
  }

  private async json<T>(path: string, init: RequestInit = {}): Promise<T> {
    return (await (await this.call(path, init)).json()) as T;
  }

  /// The runs, newest first, those the filter lets through.
  runs(filter: RunFilter = {}): Promise<RunStatus[]> {
    const query = new URLSearchParams();
    for (const [key, value] of Object.entries(filter)) {
      if (value !== undefined && value !== "") query.set(key, String(value));
    }
    const asked = query.toString();
    return this.json<RunStatus[]>(`/api/runs${asked ? `?${asked}` : ""}`);
  }

  /// Sends a run; its id.
  async submit(job: Job): Promise<string> {
    const reply = await this.json<{ id?: string }>("/api/runs", { method: "POST", body: JSON.stringify(job) });
    if (!reply.id) throw new Error("the server gave the run no id");
    return reply.id;
  }

  /// Stops a run: one queued before it runs, one running where it is
  /// (it is `stopping` until LibreLane has ended).
  stop(id: string): Promise<RunStatus & { stopping?: boolean }> {
    return this.json(`/api/runs/${encodeURIComponent(id)}/stop`, { method: "POST", body: "{}" });
  }

  /// A run made again of a run's job, with these changes; its id.
  async again(id: string, changes: Changes): Promise<string> {
    const reply = await this.json<{ id?: string }>(`/api/runs/${encodeURIComponent(id)}/again`, { method: "POST", body: JSON.stringify(changes) });
    if (!reply.id) throw new Error("the server gave the run no id");
    return reply.id;
  }

  /// LibreLane's settings, as the server's LibreLane has them.
  variables(): Promise<Variable[]> {
    return this.json<Variable[]>("/api/variables");
  }

  /// The processes a run may ask for, and the default (`/api/pdks`); null
  /// from a server that does not list them.
  async pdks(): Promise<{ pdks: string[]; default: string } | null> {
    let response: Response;
    try {
      response = await fetch(this.address("/api/pdks"), { headers: this.headers() });
    } catch {
      throw new Error(`the server at ${this.url} does not answer`);
    }
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(`/api/pdks: ${response.status} ${(await response.text()).trim()}`);
    return (await response.json()) as { pdks: string[]; default: string };
  }

  status(id: string): Promise<RunStatus> {
    return this.json<RunStatus>(`/api/runs/${encodeURIComponent(id)}`);
  }

  async remove(id: string): Promise<void> {
    await this.call(`/api/runs/${encodeURIComponent(id)}`, { method: "DELETE" });
  }

  async files(id: string, prefix = ""): Promise<RunFile[]> {
    const query = prefix ? `?prefix=${encodeURIComponent(prefix)}` : "";
    const listed = await this.json<RunFile[] | { files: RunFile[] }>(`/api/runs/${encodeURIComponent(id)}/files${query}`);
    return Array.isArray(listed) ? listed : listed.files;
  }

  outputs(id: string): Promise<Outputs> {
    return this.json<Outputs>(`/api/runs/${encodeURIComponent(id)}/outputs`);
  }

  /// What a process is drawn with, as the server keeps it (`/api/tech/<pdk>`):
  /// its KLayout layer properties and its stack, either null if it has none;
  /// null altogether for a process it does not know.
  async tech(pdk: string): Promise<{ lyp: string | null; stack: string | null } | null> {
    const path = `/api/tech/${encodeURIComponent(pdk)}`;
    let response: Response;
    try {
      response = await fetch(this.address(path), { headers: this.headers() });
    } catch {
      throw new Error(`the server at ${this.url} does not answer`);
    }
    // Unknown, or a server from before it kept processes' drawings.
    if (response.status === 404) return null;
    if (!response.ok) throw new Error(`${path}: ${response.status} ${(await response.text()).trim()}`);
    return (await response.json()) as { lyp: string | null; stack: string | null };
  }

  async file(id: string, path: string): Promise<Uint8Array> {
    const response = await this.call(`/api/runs/${encodeURIComponent(id)}/files/${escapePath(path)}`);
    return new Uint8Array(await response.arrayBuffer());
  }

  /// Several files in one request, in the order asked: each its bytes,
  /// or null where the server could not send it so (too large).
  async readMany(id: string, paths: string[]): Promise<(Uint8Array | null)[]> {
    const read = await this.json<{ path: string; encoding?: string; content?: string; error?: string }[]>(`/api/runs/${encodeURIComponent(id)}/files`, {
      method: "POST",
      body: JSON.stringify({ paths }),
    });
    if (!Array.isArray(read) || read.length !== paths.length) throw new Error(`the server gave ${Array.isArray(read) ? read.length : "no"} files for ${paths.length}`);
    return read.map((item) => {
      if (item.error !== undefined || item.content === undefined) return null;
      if (item.encoding === "base64") return Uint8Array.from(atob(item.content), (c) => c.charCodeAt(0));
      return new TextEncoder().encode(item.content);
    });
  }

  /// Follows a run's log: each line given to `line`, `end` called once
  /// when the log ends (`true`) or breaks off (`false`). The returned
  /// function stops following.
  follow(id: string, line: (text: string) => void, end: (whole: boolean) => void): () => void {
    // An EventSource sends no headers: the token goes in the URL.
    const query = this.token ? `?token=${encodeURIComponent(this.token)}` : "";
    const source = new EventSource(this.address(`/api/runs/${encodeURIComponent(id)}/log${query}`));
    let done = false;
    const finish = (whole: boolean) => {
      if (done) return;
      done = true;
      // Closed at once: left open, an EventSource connects again, and the
      // whole log would come a second time.
      source.close();
      end(whole);
    };
    source.onmessage = (event) => {
      if (!done) line(event.data as string);
    };
    source.addEventListener("end", () => finish(true));
    source.onerror = () => finish(false);
    return () => finish(false);
  }
}

/// A step of the flow a line of LibreLane's log starts, if it starts one:
/// `Running 'Yosys.Synthesis' at ...`.
export function stepOf(line: string): string | null {
  const found = /Running '([^']+)'/.exec(line);
  return found ? found[1] : null;
}

/// How a line of the log reads: an error, a warning, or neither. Errors
/// as LibreLane and OpenROAD say them, in capitals: a tool's own
/// "Error:" in passing (ABC's "the network is combinational") is not one.
export function levelOf(line: string): "error" | "warning" | "" {
  if (/\bERROR\b/.test(line)) return "error";
  if (/\b(WARNING|Warning:|\[WARNING)/.test(line)) return "warning";
  return "";
}

/// JSON as Python writes it: `Infinity`, `-Infinity` and `NaN` as bare
/// words, which LibreLane's metrics have (a slack with no path). Read
/// as the strings they are.
export function parseLenient(text: string): unknown {
  return JSON.parse(text.replace(/("(?:[^"\\]|\\.)*")|(-?Infinity|NaN)/g, (whole, quoted: string | undefined) => (quoted ? whole : `"${whole}"`)));
}

/// A size in bytes, said shortly.
export function sizeOf(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} kB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  return `${(bytes / 1024 / 1024 / 1024).toFixed(1)} GB`;
}

/// A folder or a file of a run's index, as a row of its tree.
export interface TreeRow {
  path: string;
  name: string;
  depth: number;
  folder: boolean;
  size: number;
  files: number;
}

/// The rows of a run's file index, folders first and each by name; those
/// under a folder not in `open` left out.
export function treeRows(files: RunFile[], open: Set<string>): TreeRow[] {
  interface Node {
    folders: Map<string, Node>;
    files: RunFile[];
    size: number;
    count: number;
  }
  const fresh = (): Node => ({ folders: new Map(), files: [], size: 0, count: 0 });
  const root = fresh();
  for (const file of files) {
    const parts = file.path.split("/");
    let node = root;
    node.size += file.size;
    node.count += 1;
    for (const part of parts.slice(0, -1)) {
      let next = node.folders.get(part);
      if (!next) {
        next = fresh();
        node.folders.set(part, next);
      }
      node = next;
      node.size += file.size;
      node.count += 1;
    }
    node.files.push(file);
  }
  const rows: TreeRow[] = [];
  const walk = (node: Node, at: string, depth: number) => {
    for (const name of [...node.folders.keys()].sort()) {
      const folder = node.folders.get(name)!;
      const path = `${at}${name}/`;
      rows.push({ path, name, depth, folder: true, size: folder.size, files: folder.count });
      if (open.has(path)) walk(folder, path, depth + 1);
    }
    for (const file of [...node.files].sort((a, b) => a.path.localeCompare(b.path))) {
      rows.push({ path: file.path, name: file.path.slice(at.length), depth, folder: false, size: file.size, files: 1 });
    }
  };
  walk(root, "", 0);
  return rows;
}

/// The kinds of file a run takes, as the server allows them: flat names.
export const RUN_FILES = /^[^/\\]+\.(v|sv|vh|svh|sdc|cfg)$/;
/// The most the server takes in one run's request.
export const MOST_SENT = 5 * 1024 * 1024;

/// The modules a Verilog text declares, in order.
export function modulesIn(text: string): string[] {
  const bare = text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
  return [...bare.matchAll(/\bmodule\s+([A-Za-z_][\w$]*)/g)].map((found) => found[1]);
}

/// The top of a run's Verilog, as far as can be told: the one module no
/// other module names, if there is just one such.
export function topOf(files: Record<string, string>): string {
  const bare = Object.values(files)
    .join("\n")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\/\/.*$/gm, "");
  const modules = modulesIn(bare);
  const named = (name: string) => (bare.replace(new RegExp(`\\bmodule\\s+${name}\\b`, "g"), "").match(new RegExp(`\\b${name}\\b`, "g")) ?? []).length > 0;
  const unused = modules.filter((name) => !/\$/.test(name) && !named(name));
  return unused.length === 1 ? unused[0] : "";
}

/// A job file as `creda flow run` and the server take it.
export function jobOf(text: string): Job {
  const value = JSON.parse(text) as Partial<Job>;
  if (typeof value !== "object" || value === null || Array.isArray(value)) throw new Error("a job file is a JSON object");
  const files: Record<string, string> = {};
  for (const [name, source] of Object.entries(value.files ?? {})) {
    if (typeof source !== "string") throw new Error(`the file \`${name}\` is not text`);
    files[name] = source;
  }
  const config = value.config ?? {};
  if (typeof config !== "object" || Array.isArray(config)) throw new Error("its config is not an object");
  const timeout = typeof value.timeout_s === "number" ? value.timeout_s : undefined;
  return { design_name: String(value.design_name ?? ""), name: value.name ? String(value.name) : undefined, files, config, pdk: value.pdk ? String(value.pdk) : undefined, timeout_s: timeout };
}

/// What is wrong with a run before it is sent, as the server would say it.
export function jobProblems(job: Job): string[] {
  const problems: string[] = [];
  if (!job.design_name.trim()) problems.push("which module is the top?");
  if (Object.keys(job.files).length === 0) problems.push("no Verilog to send");
  else if (!Object.keys(job.files).some((name) => /\.(v|sv)$/.test(name))) problems.push("no .v or .sv file");
  for (const name of Object.keys(job.files)) {
    if (!RUN_FILES.test(name)) problems.push(`${name}: not a kind the server takes (.v .sv .vh .svh .sdc .cfg)`);
  }
  for (const key of ["DESIGN_NAME", "VERILOG_FILES"]) {
    if (key in job.config) problems.push(`${key}: the server sets it`);
  }
  if (job.design_name.trim() && Object.keys(job.files).length && !Object.values(job.files).some((text) => modulesIn(text).includes(job.design_name.trim()))) {
    problems.push(`no module ${job.design_name.trim()} in the files`);
  }
  if ((job.name ?? "").length > 100) problems.push("the name is over 100 characters");
  if (new TextEncoder().encode(JSON.stringify(job)).length > MOST_SENT) problems.push("over 5 MB: the server takes no more");
  return problems;
}
