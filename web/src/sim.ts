// The page's end of the simulator's worker: a request goes out, a
// promise comes back.

import type { Answer, Request } from "./sim.worker";

type Body = Request extends infer Each ? (Each extends { id: number } ? Omit<Each, "id"> : never) : never;

export class Simulator {
  private worker = new Worker(new URL("./sim.worker.ts", import.meta.url), { type: "module" });
  private waiting = new Map<number, { resolve: (answer: Answer) => void; reject: (error: Error) => void }>();
  private next = 1;

  constructor() {
    this.worker.onmessage = (event: MessageEvent<Answer>) => {
      const waiter = this.waiting.get(event.data.id);
      this.waiting.delete(event.data.id);
      if ("error" in event.data) {
        waiter?.reject(new Error(event.data.error));
      } else {
        waiter?.resolve(event.data);
      }
    };
    this.worker.onerror = (event) => {
      for (const waiter of this.waiting.values()) {
        waiter.reject(new Error(event.message || "the simulator's worker failed to start"));
      }
      this.waiting.clear();
    };
  }

  private ask(body: Body, transfer: Transferable[] = []): Promise<Answer> {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.worker.postMessage({ id, ...body }, transfer);
    });
  }

  /// Sends bytes to the worker and gets them back. Returns how long the
  /// trip took, in milliseconds.
  async echo(size: number): Promise<number> {
    const bytes = new ArrayBuffer(size);
    const start = performance.now();
    await this.ask({ kind: "echo", bytes }, [bytes]);
    return performance.now() - start;
  }

  /// Runs a project's top module: see `trial.rs`. Gives the outcome and
  /// how long the worker took over it, in milliseconds.
  async trial(paths: string[], texts: string[], clock: string, script: string, watch: string): Promise<{ outcome: { time: number; cycles: number; value: string }; ms: number }> {
    const answer = await this.ask({ kind: "trial", paths, texts, clock, script, watch });
    if (!("result" in answer)) {
      throw new Error("the worker answered something else");
    }
    return { outcome: JSON.parse(answer.result), ms: answer.ms };
  }

  stop() {
    this.worker.terminate();
  }
}
