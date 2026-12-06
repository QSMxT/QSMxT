/** Shared constants of the WASI host: the main thread (process.ts) and its workers (worker.ts). */

export const ERRNO = {
  SUCCESS: 0, ACCES: 2, AGAIN: 6, BADF: 8, EXIST: 20, FAULT: 21, INVAL: 28, IO: 29, ISDIR: 31,
  NAMETOOLONG: 37, NOENT: 44, NOSYS: 52, NOTDIR: 54, NOTEMPTY: 55, NOTSUP: 58, PERM: 63, SPIPE: 70,
} as const;

export const FILETYPE = { UNKNOWN: 0, CHARACTER_DEVICE: 2, DIRECTORY: 3, REGULAR_FILE: 4 } as const;

/** Control words (Int32) in the per-process control buffer. */
export const CTL = {
  /** The last thread id handed out. */
  NEXT_TID: 0,
  /** Each thread's call slot: [flag, result] at SLOTS + 2 * tid. */
  SLOTS: 16,
  MAX_THREADS: 2048,
} as const;
export const CTL_BYTES = (CTL.SLOTS + 2 * CTL.MAX_THREADS) * 4;

/** Stdin ring: Int32 [written, read] byte counters, then the bytes. */
export const STDIN_CAPACITY = 1 << 20;
export const STDIN_BYTES = 8 + STDIN_CAPACITY;

export interface ThreadInit {
  module: WebAssembly.Module;
  memory: WebAssembly.Memory;
  ctl: SharedArrayBuffer;
  stdin: SharedArrayBuffer;
  /** 0 for the process's main thread, which runs `_start`. */
  tid: number;
  startArg: number;
  args: string[];
  env: string[];
}

export type FromWorker =
  | { t: "out"; fd: number; data: Uint8Array }
  | { t: "call"; tid: number; name: string; args: (number | bigint)[] }
  | { t: "spawn"; tid: number; arg: number }
  | { t: "exit"; code: number }
  | { t: "trap"; tid: number; message: string }
  | { t: "done"; tid: number };
