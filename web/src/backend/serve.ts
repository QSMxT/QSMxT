/**
 * The browser's query server: one long-lived `qsmxt serve` (WebAssembly) answering the protocol's
 * query methods, a JSON line each way (PROTOCOL.md §1). Started when first asked, stopped when idle
 * for five minutes or grown large.
 */
import { requestText, settle } from "./api.ts";
import type { QsmxtProcess, SpawnOptions } from "./backend.ts";

const IDLE_MS = 5 * 60_000;
const RESTART_ABOVE = 512 * 1024 * 1024;
const LIMIT_MS = 60_000;

export class ServeV1 {
  private process: QsmxtProcess | undefined;
  private nextId = 1;
  private idle: ReturnType<typeof setTimeout> | undefined;
  private readonly pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> }>();
  private buffer = "";
  private readonly decoder = new TextDecoder();

  constructor(private readonly spawn: (o: SpawnOptions) => QsmxtProcess, private readonly env: () => Record<string, string>) {}

  call(method: string, params: unknown): Promise<unknown> {
    clearTimeout(this.idle);
    let process: QsmxtProcess;
    try {
      process = this.ensure();
    } catch (error) {
      return Promise.reject(error);
    }
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`${method} took longer than ${LIMIT_MS / 1000} s`));
        this.stop();
      }, LIMIT_MS);
      this.pending.set(id, { resolve, reject, timer });
      process.writeStdin(new TextEncoder().encode(`${requestText(id, method, params)}\n`));
    });
  }

  private ensure(): QsmxtProcess {
    if (this.process) return this.process;
    this.buffer = "";
    const process = this.spawn({
      args: ["serve"], env: { ...this.env(), TERM: "dumb", NO_COLOR: "1", RAYON_NUM_THREADS: "1", PWD: "/data" },
      cwd: "/data", background: "check", maxPages: 16384, size: () => [120, 40],
      output: (fd, data) => {
        if (fd !== 1) return;
        const lines = (this.buffer + this.decoder.decode(data, { stream: true })).split("\n");
        this.buffer = lines.pop()!;
        for (const line of lines) this.line(line);
      },
    });
    this.process = process;
    void process.exited.then(() => {
      if (this.process === process) this.process = undefined;
      for (const [, p] of this.pending) {
        clearTimeout(p.timer);
        p.reject(new Error("qsmxt serve stopped"));
      }
      this.pending.clear();
    });
    return process;
  }

  private line(text: string): void {
    let reply: { id?: number; ok?: boolean };
    try {
      reply = JSON.parse(text);
    } catch {
      return;
    }
    const p = typeof reply.id === "number" ? this.pending.get(reply.id) : undefined;
    if (!p) return;
    this.pending.delete(reply.id!);
    clearTimeout(p.timer);
    settle(reply, p.resolve, p.reject);
    if (!this.pending.size) {
      if (this.process && this.process.memoryBytes > RESTART_ABOVE) this.stop();
      else this.idle = setTimeout(() => this.stop(), IDLE_MS);
    }
  }

  private stop(): void {
    this.process?.kill();
    this.process = undefined;
  }
}
