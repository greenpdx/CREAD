// The simulator, off the main thread. The page sends a request and gets
// one answer to it; nothing here is ever waited for by a frame.
//
// At P0 of phase 3 there are two requests: an echo, to time the trip,
// and a trial run of a project. The session of P1 takes the run's place.

import init, { trial_run } from "../pkg/creda_web.js";

export type Request = { id: number; kind: "echo"; bytes: ArrayBuffer } | { id: number; kind: "trial"; paths: string[]; texts: string[]; clock: string; script: string; watch: string };

export type Answer = { id: number; bytes: ArrayBuffer } | { id: number; result: string; ms: number } | { id: number; error: string };

const ready = init();

self.onmessage = async (event: MessageEvent<Request>) => {
  const request = event.data;
  const post = (answer: Answer, transfer: Transferable[] = []) => (self as unknown as Worker).postMessage(answer, transfer);
  try {
    await ready;
    if (request.kind === "echo") {
      // Handed back, not copied, as history will be.
      post({ id: request.id, bytes: request.bytes }, [request.bytes]);
    } else {
      const start = performance.now();
      const result = trial_run(request.paths, request.texts, request.clock, request.script, request.watch);
      post({ id: request.id, result, ms: performance.now() - start });
    }
  } catch (error) {
    post({ id: request.id, error: error instanceof Error ? error.message : String(error) });
  }
};
