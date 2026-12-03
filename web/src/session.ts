// The page as it was left: kept in the browser's own database a moment
// after each change, and put back when the page is opened again. It is
// this browser's alone; saving to a folder or a zip is what keeps a
// project for good.

import type { Folder } from "./storage";

/// Everything put back.
export interface Snapshot {
  version: 1;
  /// When it was taken, as `Date.now()`.
  at: number;
  /// The project's files now, each a path and its text.
  files: [string, string][];
  /// The files as last read or written, as `Project.saved_json` gives
  /// them: what is not saved shows so again.
  saved: string;
  /// The folder it was read from or written to, if one.
  folder: Folder | null;
  /// Where the sheet was: the path of instances (null for a module
  /// looked at as none), the module, the zoom and the point at the top
  /// left.
  view: { path: string[] | null; module: string; zoom: number; x: number; y: number };
  panels: { simulating: boolean; flow: boolean; bench: boolean; breaks: boolean; speed: number };
  /// The run, if simulating: what was done to the inputs as a bench
  /// file, or the testbench last played; and the breakpoints.
  sim: {
    bench: string;
    time: number;
    testbench: { name: string; text: string } | null;
    breakpoints: { signal: string; condition: string; enabled: boolean }[];
  } | null;
}

const DATABASE = "creda-session";
const STORE = "kept";
const KEY = "last";

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DATABASE, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

/// The page as last kept, if it was, and is one this page can read.
export async function loadSnapshot(): Promise<Snapshot | null> {
  try {
    const store = (await database()).transaction(STORE, "readonly").objectStore(STORE);
    const found = (await done(store.get(KEY))) as Snapshot | undefined;
    return found?.version === 1 && Array.isArray(found.files) && found.files.length > 0 ? found : null;
  } catch {
    return null;
  }
}

export async function saveSnapshot(snapshot: Snapshot): Promise<void> {
  try {
    const store = (await database()).transaction(STORE, "readwrite").objectStore(STORE);
    await done(store.put(snapshot, KEY));
  } catch {
    // Not kept: a private window, or the browser out of room. The page
    // works on; it only starts afresh next time.
  }
}

export async function clearSnapshot(): Promise<void> {
  try {
    const store = (await database()).transaction(STORE, "readwrite").objectStore(STORE);
    await done(store.delete(KEY));
  } catch {
    // Nothing kept to forget.
  }
}
