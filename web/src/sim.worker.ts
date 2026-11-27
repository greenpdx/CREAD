// The simulator, off the main thread. The page sends a request and gets
// one answer to it; nothing here is ever waited for by a frame.
//
// The worker holds one simulation at a time: of the project last opened.
// Every answer that is not an error carries its state, as JSON: the time
// and what every port and net of the top module carries.

import init, { Live } from "../pkg/creda_web.js";

export type Request =
  | { id: number; kind: "open"; paths: string[]; texts: string[]; zero: boolean; keepNames: string[]; keepTexts: string[] }
  | { id: number; kind: "set"; input: string; value: string }
  | { id: number; kind: "close" };

export type Answer = { id: number; state: string | null } | { id: number; error: string };

const ready = init();
let live: Live | null = null;

self.onmessage = async (event: MessageEvent<Request>) => {
  const request = event.data;
  const post = (answer: Answer) => (self as unknown as Worker).postMessage(answer);
  try {
    await ready;
    if (request.kind === "open") {
      live?.free();
      live = null;
      live = new Live(request.paths, request.texts, request.zero, request.keepNames, request.keepTexts);
    } else if (request.kind === "close") {
      live?.free();
      live = null;
    } else if (!live) {
      throw new Error("nothing is being simulated");
    } else {
      live.set_input(request.input, request.value);
    }
    post({ id: request.id, state: live ? live.state() : null });
  } catch (error) {
    post({ id: request.id, error: error instanceof Error ? error.message : String(error) });
  }
};
