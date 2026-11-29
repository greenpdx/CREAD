// The LibreLane server, called from the page: its seven own calls (runs
// listed, a run sent, its status, its log, its files listed, one file
// read, a run deleted), and `outputs`, where its key results are. The server sends CORS headers and
// `Cross-Origin-Resource-Policy: cross-origin`, so the page, cross-origin
// isolated as it is, may call it directly.

export const DEFAULT_SERVER = "http://192.0.2.10:8080";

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

  async file(id: string, path: string): Promise<Uint8Array> {
    const response = await this.call(`/api/runs/${encodeURIComponent(id)}/files/${escapePath(path)}`);
    return new Uint8Array(await response.arrayBuffer());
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
