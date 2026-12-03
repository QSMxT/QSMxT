/**
 * The page's quick checks (validate --json, dicom-convert / nifti-convert --dry-run --json,
 * pipelines list), answered by one long-lived `qsmxt serve` rather than a process each: started
 * when first needed, on one thread, stopped after five idle minutes, and started afresh once its
 * memory passes about 512 MB (a WebAssembly memory never shrinks). A request still has 60 s. When
 * the server cannot answer (an older qsmxt.wasm without `serve`, a crash), the caller runs the
 * check as a process of its own.
 */
import type { QuietResult } from "./recognise.ts";

/** A `qsmxt serve` process: lines of its output, stdin, and its memory. */
export interface ServerProcess {
  write(text: string): void;
  kill(): void;
  exited: Promise<number>;
  memoryBytes(): number;
}

export type StartServer = (line: (fd: number, text: string) => void) => ServerProcess;

const MARK = "\u001eqsmxt-serve ";
const IDLE_MS = 5 * 60_000;
const RESTART_ABOVE = 512 * 1024 * 1024;

/** The commands `qsmxt serve` answers (it refuses the rest with code 2). */
export function served(args: string[]): boolean {
  const [command, sub] = args;
  if (command === "validate") return true;
  if (command === "dicom-convert" || command === "nifti-convert") return args.includes("--dry-run");
  return command === "pipelines" && (sub === "list" || sub === "show");
}

interface Pending {
  id: number;
  out: string[];
  err: string[];
  done: Set<number>;
  code: number;
  resolve: (r: QuietResult | undefined) => void;
}

export class QuietServer {
  private process: ServerProcess | undefined;
  private pending: Pending | undefined;
  private nextId = 1;
  private idle = 0;
  /** It cannot run here (an older qsmxt.wasm): every check is a process of its own. */
  private unavailable = false;
  /** Processes started (for the timings). */
  starts = 0;

  constructor(private readonly start: StartServer, private readonly limitMs = 60_000) {}

  /** `qsmxt <args>` through the server; undefined when the server could not answer it. */
  run(args: string[]): Promise<QuietResult | undefined> {
    if (this.unavailable || !served(args)) return Promise.resolve(undefined);
    clearTimeout(this.idle);
    const process = this.ensure();
    const id = this.nextId++;
    return new Promise((resolve) => {
      const limit = setTimeout(() => {
        // A check that hangs: the server goes, the check says why.
        const p = this.pending;
        this.stop();
        p?.resolve({ code: 124, stdout: p.out.join("\n"), stderr: `${p.err.join("\n")}\nqsmxt ${args[0]} took longer than ${this.limitMs / 1000} s and was stopped` });
      }, this.limitMs);
      this.pending = {
        id, out: [], err: [], done: new Set(), code: 0,
        resolve: (r) => {
          clearTimeout(limit);
          this.pending = undefined;
          if (r && this.process && this.process.memoryBytes() > RESTART_ABOVE) this.stop();
          this.idle = window.setTimeout(() => this.stop(), IDLE_MS);
          resolve(r);
        },
      };
      process.write(`${JSON.stringify({ id, args })}\n`);
    });
  }

  private ensure(): ServerProcess {
    if (this.process) return this.process;
    this.starts++;
    const process = this.start((fd, text) => this.line(fd, text));
    this.process = process;
    void process.exited.then((code) => {
      if (this.process === process) this.process = undefined;
      // It ended under a request: the request goes to a process of its own. An exit at once with
      // a usage error (2) is a qsmxt.wasm without `serve`.
      const p = this.pending;
      if (p) {
        if (code === 2 && this.starts === 1 && !p.done.size) this.unavailable = true;
        p.resolve(undefined);
      }
    });
    return process;
  }

  private line(fd: number, text: string): void {
    const p = this.pending;
    if (!p) return;
    if (text.startsWith(MARK)) {
      try {
        const mark = JSON.parse(text.slice(MARK.length)) as { id?: number; code?: number };
        if (mark.id !== p.id) return;
        p.code = mark.code ?? 0;
      } catch {
        return;
      }
      p.done.add(fd);
      if (p.done.has(1) && p.done.has(2)) p.resolve({ code: p.code, stdout: p.out.join("\n"), stderr: p.err.join("\n") });
      return;
    }
    (fd === 1 ? p.out : p.err).push(text);
  }

  /** Stops the server (it starts again when next needed). */
  stop(): void {
    clearTimeout(this.idle);
    const process = this.process;
    this.process = undefined;
    process?.kill();
  }
}
