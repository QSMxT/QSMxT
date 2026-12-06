/// <reference lib="webworker" />
/**
 * One wasm thread of a WASI process. The process's main thread runs `_start`; every thread that
 * `wasi.thread-spawn` starts runs `wasi_thread_start` in its own worker, all sharing one memory.
 *
 * Stdio, clocks, randomness, arguments and `poll_oneoff` are answered here. Everything that
 * touches the file system, and the `qsmxt` host imports, is a call to the page's main thread
 * (process.ts), which works on the shared memory directly: this thread posts the call and blocks
 * in `Atomics.wait` until the page stores the result.
 */
import { CTL, ERRNO, FILETYPE, STDIN_CAPACITY, type FromWorker, type ThreadInit } from "./abi.ts";

declare const self: DedicatedWorkerGlobalScope;

class Exit extends Error {}

function post(message: FromWorker, transfer: Transferable[] = []): void {
  self.postMessage(message, transfer);
}

self.onmessage = (event: MessageEvent<ThreadInit>) => {
  const init = event.data;
  try {
    run(init);
  } catch (error) {
    if (error instanceof Exit) return;
    post({ t: "trap", tid: init.tid, message: error instanceof Error ? `${error.message}` : String(error) });
  }
};

function run(init: ThreadInit): void {
  const { memory, tid } = init;
  const ctl = new Int32Array(init.ctl);
  const stdinHead = new Int32Array(init.stdin, 0, 2);
  const stdinData = new Uint8Array(init.stdin, 8, STDIN_CAPACITY);
  const encoder = new TextEncoder();
  const args = init.args.map((a) => encoder.encode(`${a}\0`));
  const env = init.env.map((e) => encoder.encode(`${e}\0`));
  const slot = CTL.SLOTS + 2 * tid;

  const view = () => new DataView(memory.buffer);
  const bytes = () => new Uint8Array(memory.buffer);
  const now = () => BigInt(Math.round((performance.timeOrigin + performance.now()) * 1e6));

  /** A call answered by the page's main thread. */
  const call = (name: string, callArgs: (number | bigint)[]): number => {
    Atomics.store(ctl, slot, 0);
    post({ t: "call", tid, name, args: callArgs });
    while (Atomics.load(ctl, slot) === 0) Atomics.wait(ctl, slot, 0);
    return Atomics.load(ctl, slot + 1);
  };

  const writeStrings = (list: Uint8Array[], ptrs: number, buf: number) => {
    const v = view();
    const b = bytes();
    for (const item of list) {
      v.setUint32(ptrs, buf, true);
      ptrs += 4;
      b.set(item, buf);
      buf += item.length;
    }
    return ERRNO.SUCCESS;
  };
  const sizes = (list: Uint8Array[], count: number, size: number) => {
    const v = view();
    v.setUint32(count, list.length, true);
    v.setUint32(size, list.reduce((n, item) => n + item.length, 0), true);
    return ERRNO.SUCCESS;
  };

  const stdinAvailable = () => Atomics.load(stdinHead, 0) - Atomics.load(stdinHead, 1);
  /** Waits up to `timeoutMs` (forever when undefined) for stdin bytes. */
  const waitStdin = (timeoutMs?: number) => {
    const written = Atomics.load(stdinHead, 0);
    if (written - Atomics.load(stdinHead, 1) > 0) return true;
    Atomics.wait(stdinHead, 0, written, timeoutMs);
    return stdinAvailable() > 0;
  };

  const iovecs = (iovs: number, count: number): [number, number][] => {
    const v = view();
    const list: [number, number][] = [];
    for (let i = 0; i < count; i++) list.push([v.getUint32(iovs + 8 * i, true), v.getUint32(iovs + 8 * i + 4, true)]);
    return list;
  };

  const stdio = (fd: number) => fd >= 0 && fd <= 2;

  const local: Record<string, (...a: any[]) => number> = {
    args_sizes_get: (count: number, size: number) => sizes(args, count, size),
    args_get: (ptrs: number, buf: number) => writeStrings(args, ptrs, buf),
    environ_sizes_get: (count: number, size: number) => sizes(env, count, size),
    environ_get: (ptrs: number, buf: number) => writeStrings(env, ptrs, buf),
    clock_res_get: (_id: number, out: number) => {
      view().setBigUint64(out, 1000n, true);
      return ERRNO.SUCCESS;
    },
    clock_time_get: (_id: number, _precision: bigint, out: number) => {
      view().setBigUint64(out, now(), true);
      return ERRNO.SUCCESS;
    },
    random_get: (buf: number, len: number) => {
      const chunk = new Uint8Array(Math.min(len, 65536));
      for (let done = 0; done < len; done += chunk.length) {
        const part = chunk.subarray(0, Math.min(chunk.length, len - done));
        crypto.getRandomValues(part);
        bytes().set(part, buf + done);
      }
      return ERRNO.SUCCESS;
    },
    sched_yield: () => ERRNO.SUCCESS,
    proc_exit: (code: number) => {
      post({ t: "exit", code });
      throw new Exit();
    },
    proc_raise: () => ERRNO.NOSYS,
    poll_oneoff: (inPtr: number, outPtr: number, count: number, neventsPtr: number) => {
      const v = view();
      let deadline = Infinity;
      const clocks: bigint[] = [];
      const reads: [bigint, number][] = [];
      const ready: [bigint, number, number][] = [];
      for (let i = 0; i < count; i++) {
        const sub = inPtr + 48 * i;
        const userdata = v.getBigUint64(sub, true);
        const tag = v.getUint8(sub + 8);
        if (tag === 0) {
          const timeout = Number(v.getBigUint64(sub + 24, true)) / 1e6;
          const absolute = (v.getUint16(sub + 40, true) & 1) !== 0;
          const nowMs = performance.timeOrigin + performance.now();
          deadline = Math.min(deadline, absolute ? timeout : nowMs + timeout);
          clocks.push(userdata);
        } else {
          const fd = v.getUint32(sub + 16, true);
          if (tag === 1 && fd === 0) reads.push([userdata, fd]);
          else ready.push([userdata, tag, fd]);
        }
      }
      const events: [bigint, number, number][] = [...ready];
      if (!events.length) {
        for (;;) {
          if (reads.length && stdinAvailable() > 0) {
            for (const [userdata] of reads) events.push([userdata, 1, stdinAvailable()]);
            break;
          }
          const left = deadline - (performance.timeOrigin + performance.now());
          if (left <= 0) {
            for (const userdata of clocks) events.push([userdata, 0, 0]);
            break;
          }
          if (reads.length) waitStdin(left === Infinity ? undefined : left);
          else Atomics.wait(ctl, CTL.SLOTS - 1, 0, left);
        }
      }
      const out = view();
      events.forEach(([userdata, type, nbytes], i) => {
        const ev = outPtr + 32 * i;
        out.setBigUint64(ev, userdata, true);
        out.setUint16(ev + 8, 0, true);
        out.setUint8(ev + 10, type);
        out.setBigUint64(ev + 16, BigInt(nbytes), true);
        out.setUint16(ev + 24, 0, true);
      });
      out.setUint32(neventsPtr, events.length, true);
      return ERRNO.SUCCESS;
    },
  };

  const stdioCalls: Record<string, (...a: any[]) => number> = {
    fd_write: (fd: number, iovs: number, count: number, nwritten: number) => {
      if (fd === 0) return ERRNO.BADF;
      let total = 0;
      const parts: Uint8Array[] = [];
      for (const [buf, len] of iovecs(iovs, count)) {
        if (len) parts.push(bytes().slice(buf, buf + len));
        total += len;
      }
      const data = new Uint8Array(total);
      let at = 0;
      for (const part of parts) {
        data.set(part, at);
        at += part.length;
      }
      if (total) post({ t: "out", fd, data }, [data.buffer]);
      view().setUint32(nwritten, total, true);
      return ERRNO.SUCCESS;
    },
    fd_read: (fd: number, iovs: number, count: number, nread: number) => {
      if (fd !== 0) return ERRNO.BADF;
      while (!waitStdin());
      let total = 0;
      for (const [buf, len] of iovecs(iovs, count)) {
        const read = Atomics.load(stdinHead, 1);
        const n = Math.min(len, Atomics.load(stdinHead, 0) - read);
        const b = bytes();
        for (let i = 0; i < n; i++) b[buf + i] = stdinData[(read + i) % STDIN_CAPACITY];
        Atomics.add(stdinHead, 1, n);
        total += n;
        if (n < len) break;
      }
      view().setUint32(nread, total, true);
      return ERRNO.SUCCESS;
    },
    fd_fdstat_get: (_fd: number, out: number) => {
      const v = view();
      v.setUint8(out, FILETYPE.CHARACTER_DEVICE);
      v.setUint16(out + 2, 0, true);
      // Read and write, no seek or tell: a terminal.
      v.setBigUint64(out + 8, (1n << 1n) | (1n << 6n) | (1n << 27n), true);
      v.setBigUint64(out + 16, 0n, true);
      return ERRNO.SUCCESS;
    },
    fd_filestat_get: (_fd: number, out: number) => {
      bytes().fill(0, out, out + 64);
      view().setUint8(out + 16, FILETYPE.CHARACTER_DEVICE);
      return ERRNO.SUCCESS;
    },
    fd_fdstat_set_flags: () => ERRNO.SUCCESS,
    fd_close: () => ERRNO.SUCCESS,
    fd_sync: () => ERRNO.SUCCESS,
    fd_seek: () => ERRNO.SPIPE,
    fd_tell: () => ERRNO.SPIPE,
  };

  const wasi: Record<string, (...a: any[]) => number> = {};
  const host: Record<string, (...a: any[]) => number> = {};
  for (const item of WebAssembly.Module.imports(init.module)) {
    if (item.kind !== "function") continue;
    const name = item.name;
    if (item.module === "wasi_snapshot_preview1") {
      const std = name in stdioCalls ? stdioCalls[name] : undefined;
      wasi[name] = name in local ? local[name] : std ? (...a: any[]) => (stdio(a[0]) ? std(...a) : call(name, a)) : (...a: any[]) => call(name, a);
    } else if (item.module === "qsmxt") {
      host[name] = (...a: any[]) => call(`qsmxt.${name}`, a);
    }
  }

  const imports: WebAssembly.Imports = {
    env: { memory },
    wasi_snapshot_preview1: wasi,
    qsmxt: host,
    wasi: {
      "thread-spawn": (startArg: number) => {
        const child = Atomics.add(ctl, CTL.NEXT_TID, 1) + 1;
        if (child >= CTL.MAX_THREADS) return -ERRNO.AGAIN;
        post({ t: "spawn", tid: child, arg: startArg });
        return child;
      },
    },
  };

  const instance = new WebAssembly.Instance(init.module, imports);
  const exports = instance.exports as { _start?: () => void; wasi_thread_start?: (tid: number, arg: number) => void };
  if (tid === 0) {
    exports._start!();
    post({ t: "exit", code: 0 });
  } else {
    exports.wasi_thread_start!(tid, init.startArg);
    post({ t: "done", tid });
  }
}
