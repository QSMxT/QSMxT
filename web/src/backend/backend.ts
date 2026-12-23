/**
 * Where QSMxT runs for the page: in this browser (WebAssembly, `wasi.ts`) or natively on a
 * server (`qsmxt web`, `native.ts`). One interface, so nothing else asks which: the rest of the
 * page asks the back end for a process, a slice, a policy answer.
 */
import type { NativeSlice } from "../qsmxt/native.ts";
import type { Vfs } from "../qsmxt/vfs.ts";
import type { Call } from "./api.ts";

/** A running `qsmxt` (or shell): WasiProcess and NativeProcess both. */
export interface QsmxtProcess {
  readonly exited: Promise<number>;
  /** When it started (ms since the epoch). */
  readonly started: number;
  readonly running: boolean;
  /** Its peak memory so far. */
  readonly memoryBytes: number;
  /** Its terminal is resized elsewhere (the server): no size reports on its stdin. */
  readonly resizesItself?: boolean;
  writeStdin(data: Uint8Array): void;
  /** A message for a running TUI (tuilink.ts). */
  send(json: string): void;
  kill(code?: number): void;
}

export interface SpawnOptions {
  /** `qsmxt`'s arguments (without `qsmxt`). */
  args: string[];
  env: Record<string, string>;
  cwd: string;
  /** In a terminal (else with pipes). */
  pty?: boolean;
  output(fd: number, data: Uint8Array): void;
  size(): [number, number];
  /** Its run and TUI events (JSON text). */
  event?(json: string): void;
  /** Out of sight: a background check (no files opened, no events, nothing fetched) or the Mask
   * preview's server (no files opened, no events). */
  background?: "check" | "preview";
  /** WebAssembly: its memory at most, in 64 KiB pages. */
  maxPages?: number;
}

export type PolicyRefusal = "download" | "upload" | "shell";

export interface Backend {
  readonly kind: "native" | "wasi";
  /** The server's name (natively). */
  readonly host?: string;
  /** Where the page's files are, as the user knows them (the server's folder; /data in the browser). */
  readonly root: string;
  /** What the server's policy allows. */
  readonly canDownload: boolean;
  readonly canUpload: boolean;
  readonly shell: "none" | "qsmxt" | "full";
  /** Why something the policy refuses cannot be done (one wording everywhere). */
  refusal(what: PolicyRefusal): string;
  /** A `qsmxt` process on the page's files. Throws when QSMxT cannot start (still loading). */
  spawn(options: SpawnOptions): QsmxtProcess;
  /** How many background `qsmxt` checks may run at once (each natively its own process). */
  readonly parallelChecks: number;
  /** A run going on the server, found again after the page or server restarted. */
  adopt?(proc: number, output: (fd: number, data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void, pty?: boolean): QsmxtProcess;
  /** A login shell on the server (`--shell full`). */
  loginShell?(output: (fd: number, data: Uint8Array) => void, size: () => [number, number]): QsmxtProcess;
  /** A tile's slice, cut where the files are (natively): the page reads no volumes. */
  slice?(path: string, plane: string, fraction: number, mask?: string, outline?: boolean): Promise<NativeSlice>;
  /** A file's bytes as they are now (natively; in the browser the Vfs has them). */
  readFresh?(path: string): Promise<Uint8Array>;
  /** Uploads a file to the server (natively; in the browser the Vfs is written). */
  putFile?(abs: string, file: File): Promise<void>;
  /** A protocol v1 request: natively the server answers it in-process; in the browser one
   * `qsmxt serve` does (the query methods). */
  readonly call: Call;
  /** Runs are jobs of their own (natively every run is detached on the server). */
  readonly runsAsJobs: boolean;
  /** The files are the server's (natively): nothing is stored in the browser, nothing linked, and
   * QSMxT fetches the example data there. */
  readonly filesOnServer: boolean;
  /** Free space where the files are (the server's root), if known. */
  freeBytes?(): Promise<number | undefined>;
}

/** The policy's one wording. */
export function refusalText(what: PolicyRefusal, host: string | undefined): string {
  const where = host ?? "this server";
  switch (what) {
    case "download": return `Downloads are off on ${where} (its policy).`;
    case "upload": return `Uploads are off on ${where} (its policy).`;
    default: return `There is no command line on ${where} (its policy): use the TUI and the page's actions.`;
  }
}

/**
 * A file a `qsmxt` process has just written, or undefined when there is none: natively read from
 * the server, as the change notice can come after the process has ended (and none comes for the
 * page's /tmp); in the browser from the Vfs, where the process wrote it.
 */
export async function readBack(backend: Pick<Backend, "readFresh">, vfs: Pick<Vfs, "exists" | "readFile">, path: string): Promise<Uint8Array | undefined> {
  if (backend.readFresh) return backend.readFresh(path).catch(() => undefined);
  return vfs.exists(path) ? vfs.readFile(path).slice() : undefined;
}
