// Where projects are kept: a folder on disk, through the File System
// Access API where the browser has it, or a zip file anywhere. Nothing
// here knows what is in the files.

type Permission = "granted" | "denied" | "prompt";

/// What the standard library's types leave out of a folder handle.
export interface Folder extends FileSystemDirectoryHandle {
  queryPermission?(options: { mode: "readwrite" }): Promise<Permission>;
  requestPermission?(options: { mode: "readwrite" }): Promise<Permission>;
}

type Picker = (options: { mode: "readwrite" }) => Promise<Folder>;

const picker = (): Picker | undefined => (window as unknown as { showDirectoryPicker?: Picker }).showDirectoryPicker;

/// Whether this browser can open a folder at all.
export const hasFolders = (): boolean => picker() !== undefined;

/// Asks the person for a folder. Rejects if they choose none.
export function pickFolder(): Promise<Folder> {
  const pick = picker();
  if (!pick) {
    return Promise.reject(new Error("this browser cannot open folders; use a zip"));
  }
  return pick.call(window, { mode: "readwrite" });
}

/// Whether the folder may be read and written, asking the person if it
/// is not yet settled and `ask` is true. Asking needs a click or a key.
export async function allowed(folder: Folder, ask: boolean): Promise<boolean> {
  const options = { mode: "readwrite" } as const;
  if (!folder.queryPermission) {
    return true;
  }
  if ((await folder.queryPermission(options)) === "granted") {
    return true;
  }
  return ask && folder.requestPermission !== undefined && (await folder.requestPermission(options)) === "granted";
}

/// The text files of a project's folder: `creda.toml`, what is in
/// `modules/`, the Verilog blocks of `verilog/` and the memories of
/// `memory/`, each with its
/// path from the folder.
export async function readFolder(folder: Folder): Promise<{ paths: string[]; texts: string[] }> {
  const paths: string[] = [];
  const texts: string[] = [];
  const read = async (path: string, handle: FileSystemFileHandle) => {
    paths.push(path);
    texts.push(await (await handle.getFile()).text());
  };
  try {
    await read("creda.toml", await folder.getFileHandle("creda.toml"));
  } catch {
    // No project here; Rust says so, in its own words.
    return { paths, texts };
  }
  let modules: FileSystemDirectoryHandle;
  try {
    modules = await folder.getDirectoryHandle("modules");
  } catch {
    return { paths, texts };
  }
  const found: [string, FileSystemFileHandle][] = [];
  for await (const [name, handle] of modules.entries()) {
    if (handle.kind === "file" && name.endsWith(".ron")) {
      found.push([name, handle]);
    }
  }
  found.sort(([a], [b]) => (a < b ? -1 : 1));
  for (const [name, handle] of found) {
    await read(`modules/${name}`, handle);
  }
  // Verilog blocks: for each, the Verilog and the netlist made of it.
  // And the contents of memories, a file of hex words each.
  const within = async (dir: string, ends: string[]) => {
    try {
      const inside = await folder.getDirectoryHandle(dir);
      const kept: [string, FileSystemFileHandle][] = [];
      for await (const [name, handle] of inside.entries()) {
        if (handle.kind === "file" && ends.some((end) => name.endsWith(end))) {
          kept.push([name, handle]);
        }
      }
      kept.sort(([a], [b]) => (a < b ? -1 : 1));
      for (const [name, handle] of kept) {
        await read(`${dir}/${name}`, handle);
      }
    } catch {
      // A project without any has no such folder.
    }
  };
  await within("verilog", [".json", ".v"]);
  await within("memory", [".hex"]);
  return { paths, texts };
}

/// The folder a path's file is in, made if it is not there, and the
/// file's name.
async function parent(folder: Folder, path: string, create: boolean): Promise<[FileSystemDirectoryHandle, string]> {
  const parts = path.split("/");
  const name = parts.pop() as string;
  let at: FileSystemDirectoryHandle = folder;
  for (const part of parts) {
    at = await at.getDirectoryHandle(part, { create });
  }
  return [at, name];
}

/// Writes files into a folder and removes others from it. A file is
/// replaced whole, and only once all of it is written.
export async function writeFolder(folder: Folder, files: [string, string][], removed: string[]): Promise<void> {
  for (const [path, text] of files) {
    const [at, name] = await parent(folder, path, true);
    const writable = await (await at.getFileHandle(name, { create: true })).createWritable();
    await writable.write(text);
    await writable.close();
  }
  for (const path of removed) {
    try {
      const [at, name] = await parent(folder, path, false);
      await at.removeEntry(name);
    } catch {
      // Already gone.
    }
  }
}

// The folder last used is remembered across visits, in the browser's
// own database, since a handle cannot be kept anywhere else.

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("creda", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("folders");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function settled<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export async function remember(folder: Folder): Promise<void> {
  try {
    const store = (await database()).transaction("folders", "readwrite").objectStore("folders");
    await settled(store.put(folder, "last"));
  } catch {
    // Not remembered; nothing else depends on it.
  }
}

export async function recall(): Promise<Folder | null> {
  try {
    const store = (await database()).transaction("folders", "readonly").objectStore("folders");
    return ((await settled(store.get("last"))) as Folder | undefined) ?? null;
  } catch {
    return null;
  }
}

/// Hands the person a file to keep.
export function download(name: string, bytes: Uint8Array | string, type = "application/zip"): void {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([bytes as BlobPart], { type }));
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
}
