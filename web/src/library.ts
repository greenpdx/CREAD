// The shared library of Verilog blocks: blocks kept apart from any one
// project, to place in any. Each is its Verilog as it was given, the name
// it goes by, and where its pins go.
//
// Where they are kept is a store: this browser's own storage for now. A
// folder of the machine's is the other store to come, when the page is
// served over HTTPS and may write to one; nothing here depends on which.

export interface LibraryPin {
  name: string;
  side: "left" | "right";
}

export interface LibraryBlock {
  /// The name it goes by, and is placed by: a module's name.
  name: string;
  /// Its Verilog, as it was given.
  source: string;
  /// Its pins in the order shown, each with its side; empty for as they
  /// come.
  pins: LibraryPin[];
  /// When it was last saved, in milliseconds since 1970.
  saved: number;
}

export interface LibraryStore {
  /// Where they are kept, in words.
  where: string;
  list(): Promise<LibraryBlock[]>;
  put(block: LibraryBlock): Promise<void>;
  remove(name: string): Promise<void>;
}

const DATABASE = "creda-library";
const BLOCKS = "blocks";

function open(): Promise<IDBDatabase> {
  return new Promise((done, failed) => {
    const request = indexedDB.open(DATABASE, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(BLOCKS, { keyPath: "name" });
    request.onsuccess = () => done(request.result);
    request.onerror = () => failed(request.error);
  });
}

/// Runs `act` in a transaction on the blocks; what it asks for, when done.
async function within<T>(mode: IDBTransactionMode, act: (blocks: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const database = await open();
  try {
    return await new Promise<T>((done, failed) => {
      const request = act(database.transaction(BLOCKS, mode).objectStore(BLOCKS));
      request.onsuccess = () => done(request.result);
      request.onerror = () => failed(request.error);
    });
  } finally {
    database.close();
  }
}

/// The library in this browser's storage: there for every project opened
/// in this browser, on this machine; Export and Import carry it to another.
export function browserLibrary(): LibraryStore {
  return {
    where: "this browser",
    list: async () => {
      const blocks = await within("readonly", (store) => store.getAll() as IDBRequest<LibraryBlock[]>);
      return blocks.sort((a, b) => a.name.localeCompare(b.name));
    },
    put: async (block) => {
      // A plain copy: what the page holds may be wrapped for Vue to watch,
      // which the browser's storage will not take.
      const plain: LibraryBlock = { name: block.name, source: block.source, pins: block.pins.map((pin) => ({ name: pin.name, side: pin.side })), saved: block.saved };
      await within("readwrite", (store) => store.put(plain));
    },
    remove: async (name) => {
      await within("readwrite", (store) => store.delete(name));
    },
  };
}

/// The name of the first module a Verilog text declares, if it declares
/// one: what a block of it goes by.
export function moduleName(source: string): string | null {
  const text = source.replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\//g, "");
  return /\bmodule\s+([A-Za-z_][A-Za-z0-9_$]*)/.exec(text)?.[1] ?? null;
}

/// The library as a file, to carry it elsewhere.
export function exportLibrary(blocks: LibraryBlock[]): string {
  return `${JSON.stringify({ creda: "library", version: 1, blocks }, null, 2)}\n`;
}

/// The blocks of a file `exportLibrary` wrote; what is wrong with it, said.
export function parseLibrary(text: string): LibraryBlock[] {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    throw new Error("not a library: it is not JSON");
  }
  const file = value as { creda?: string; blocks?: unknown };
  if (file?.creda !== "library" || !Array.isArray(file.blocks)) {
    throw new Error("not a library of CReda's");
  }
  return file.blocks.map((each, at) => {
    const block = each as Partial<LibraryBlock>;
    if (typeof block.name !== "string" || typeof block.source !== "string") {
      throw new Error(`block ${at + 1} has no name or no Verilog`);
    }
    const pins = Array.isArray(block.pins) ? block.pins.filter((pin) => typeof pin?.name === "string" && (pin.side === "left" || pin.side === "right")) : [];
    return { name: block.name, source: block.source, pins, saved: typeof block.saved === "number" ? block.saved : Date.now() };
  });
}
