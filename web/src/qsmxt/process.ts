/**
 * A WASI (preview 1) process with wasi-threads, run in workers, on the page's file system.
 *
 * The page's main thread never blocks: each wasm thread is a worker (worker.ts) that posts its
 * file-system calls here and waits for the answer in shared memory. The answers are computed
 * on the process's shared `WebAssembly.Memory` directly, so file data is copied once, between
 * the page's `Vfs` and wasm memory.
 */
import { CTL, CTL_BYTES, ERRNO, FILETYPE, STDIN_BYTES, STDIN_CAPACITY, type FromWorker, type ThreadInit } from "./abi.ts";
import { isLoaded, newDir, newFile, reserve, resolvePath, VfsError, type VNode, type Vfs } from "./vfs.ts";

/** The calls that need a file's bytes in memory: one not read yet is read first. */
const NEEDS_BYTES = new Set(["fd_read", "fd_pread", "fd_write", "fd_pwrite", "fd_filestat_set_size"]);

export interface HostCalls {
  /**
   * GET `url` into the file at `path`; the HTTP status, or why it failed. `signal` aborts when the
   * process ends (Stop): nothing is written after that.
   */
  httpGet(url: string, path: string, signal?: AbortSignal): Promise<number | { error: string }>;
  /** Run dcm2niix with `args` (absolute paths), writing what it printed to `log`. Its exit code. */
  dcm2niix(args: string[], log: string, signal?: AbortSignal): Promise<number>;
  /** Show the file at `path` in the page. */
  openFile(path: string): void;
  /** One of `qsmxt run`'s events (a JSON object), as it happens. */
  event?(json: string): void;
}

export interface ProcessOptions {
  module: WebAssembly.Module;
  args: string[];
  env: Record<string, string>;
  /** The working directory (absolute), which relative paths are resolved against. */
  cwd: string;
  vfs: Vfs;
  host: HostCalls;
  output(fd: number, data: Uint8Array): void;
  /** The terminal's columns and rows now. */
  size(): [number, number];
  /** The most memory it may grow to, in 64 KiB pages (wasm32's 4 GiB when absent). */
  maxPages?: number;
}

interface OpenFile {
  node: VNode;
  path: string;
  pos: number;
  append: boolean;
  /** The name a preopened directory is known by. */
  preopen?: string;
  written?: boolean;
}

const OFLAGS = { CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8 } as const;
const ALL_RIGHTS = 0x1fffffffn;
const decoder = new TextDecoder();
const encoder = new TextEncoder();

function errno(error: unknown): number {
  if (error instanceof VfsError) {
    return { ENOENT: ERRNO.NOENT, EEXIST: ERRNO.EXIST, ENOTDIR: ERRNO.NOTDIR, EISDIR: ERRNO.ISDIR, ENOTEMPTY: ERRNO.NOTEMPTY, EINVAL: ERRNO.INVAL, EAGAIN: ERRNO.AGAIN }[error.code];
  }
  console.error("qsmxt host: unexpected error in a file call", error);
  return ERRNO.IO;
}

/** Memory for the wasm's imported shared memory: enough pages to start, wasm32's 4 GiB at most. */
function sharedMemory(maxPages = 65536): WebAssembly.Memory {
  return new WebAssembly.Memory({ initial: 256, maximum: maxPages, shared: true });
}

export class WasiProcess {
  readonly exited: Promise<number>;
  readonly started = Date.now();
  private resolveExit!: (code: number) => void;
  private readonly memory: WebAssembly.Memory;
  private readonly ctlBuffer = new SharedArrayBuffer(CTL_BYTES);
  private readonly ctl = new Int32Array(this.ctlBuffer);
  private readonly stdinBuffer = new SharedArrayBuffer(STDIN_BYTES);
  private readonly stdinHead = new Int32Array(this.stdinBuffer, 0, 2);
  private readonly stdinData = new Uint8Array(this.stdinBuffer, 8, STDIN_CAPACITY);
  private readonly workers = new Map<number, Worker>();
  private readonly fds = new Map<number, OpenFile>();
  private nextFd = 4;
  /** Messages for a running TUI, oldest first (tuilink.ts). */
  private readonly commands: Uint8Array[] = [];
  private done = false;
  /** Aborted when the process ends: its host calls still under way stop, and write nothing. */
  private readonly ended = new AbortController();
  private readonly vfs: Vfs;
  private readonly options: ProcessOptions;

  constructor(options: ProcessOptions) {
    this.options = options;
    this.memory = sharedMemory(options.maxPages);
    this.vfs = options.vfs;
    this.exited = new Promise((resolve) => { this.resolveExit = resolve; });
    // One preopen, the root: wasi-libc strips "/" and "." alike from preopen names, so a second
    // one for the working directory would also catch absolute paths. qsmxt changes to $PWD
    // itself (chdir), after which wasi-libc makes relative paths absolute.
    this.fds.set(3, { node: this.vfs.root, path: "/", pos: 0, append: false, preopen: "/" });
    this.spawn(0, 0);
  }

  get running(): boolean {
    return !this.done;
  }

  /** How much memory it has taken (a WebAssembly memory only grows, so its peak). */
  get memoryBytes(): number {
    return this.memory.buffer.byteLength;
  }

  /** Bytes typed into the terminal. */
  writeStdin(data: Uint8Array): void {
    const written = Atomics.load(this.stdinHead, 0);
    const free = STDIN_CAPACITY - (written - Atomics.load(this.stdinHead, 1));
    const n = Math.min(free, data.length);
    for (let i = 0; i < n; i++) this.stdinData[(written + i) % STDIN_CAPACITY] = data[i];
    Atomics.add(this.stdinHead, 0, n);
    Atomics.notify(this.stdinHead, 0);
  }

  /** Queues a message (a JSON object) for the TUI, which takes it on its next pass (tuilink.ts). */
  send(json: string): void {
    this.commands.push(encoder.encode(json));
  }

  kill(code = 130): void {
    this.finish(code);
  }

  private finish(code: number): void {
    if (this.done) return;
    this.done = true;
    this.ended.abort();
    for (const worker of this.workers.values()) worker.terminate();
    this.workers.clear();
    for (const file of this.fds.values()) if (file.written) this.vfs.changed(file.path);
    this.resolveExit(code);
  }

  private spawn(tid: number, startArg: number): void {
    if (this.done) return;
    const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module", name: `qsmxt thread ${tid}` });
    worker.onmessage = (event: MessageEvent<FromWorker>) => this.message(event.data);
    worker.onerror = (event) => {
      event.preventDefault();
      this.options.output(2, encoder.encode(`\r\nqsmxt: thread ${tid} failed to start: ${event.message}\r\n`));
      this.finish(134);
    };
    const env = Object.entries(this.options.env).map(([k, v]) => `${k}=${v}`);
    const init: ThreadInit = {
      module: this.options.module, memory: this.memory, ctl: this.ctlBuffer, stdin: this.stdinBuffer,
      tid, startArg, args: this.options.args, env,
    };
    worker.postMessage(init);
    this.workers.set(tid, worker);
  }

  private message(message: FromWorker): void {
    if (this.done) return;
    switch (message.t) {
      case "out":
        this.options.output(message.fd, message.data);
        break;
      case "spawn":
        this.spawn(message.tid, message.arg);
        break;
      case "done":
        this.workers.get(message.tid)?.terminate();
        this.workers.delete(message.tid);
        break;
      case "exit":
        this.finish(message.code);
        break;
      case "trap":
        this.options.output(2, encoder.encode(`\r\nqsmxt crashed (thread ${message.tid}): ${message.message}\r\n`));
        this.finish(134);
        break;
      case "call":
        this.call(message.tid, message.name, message.args);
        break;
    }
  }

  private reply(tid: number, result: number): void {
    const slot = CTL.SLOTS + 2 * tid;
    Atomics.store(this.ctl, slot + 1, result);
    Atomics.store(this.ctl, slot, 1);
    Atomics.notify(this.ctl, slot);
  }

  private call(tid: number, name: string, args: (number | bigint)[]): void {
    if (NEEDS_BYTES.has(name)) {
      const file = this.fds.get(Number(args[0]));
      if (file?.node.kind === "file" && !isLoaded(file.node)) {
        // Its bytes come from its stored copy first; the thread waits as for any other call.
        void this.vfs.ensure(file.node).then(() => this.call(tid, name, args), () => this.reply(tid, ERRNO.IO));
        return;
      }
    }
    const handler = (this.calls as Record<string, (...a: any[]) => number | Promise<number>>)[name];
    let result: number | Promise<number>;
    try {
      result = handler ? handler(...args) : ERRNO.NOSYS;
    } catch (error) {
      result = errno(error);
    }
    if (typeof result === "number") this.reply(tid, result);
    else result.then((r) => this.reply(tid, r), (error) => {
      console.error(`qsmxt host: ${name} failed`, error);
      this.reply(tid, -1);
    });
  }

  // Memory access.

  private view(): DataView {
    return new DataView(this.memory.buffer);
  }

  private bytes(): Uint8Array {
    return new Uint8Array(this.memory.buffer);
  }

  private string(ptr: number, len: number): string {
    return decoder.decode(this.bytes().slice(ptr, ptr + len));
  }

  private iovecs(iovs: number, count: number): [number, number][] {
    const v = this.view();
    const list: [number, number][] = [];
    for (let i = 0; i < count; i++) list.push([v.getUint32(iovs + 8 * i, true), v.getUint32(iovs + 8 * i + 4, true)]);
    return list;
  }

  /** The absolute path of `path` (in wasm memory) under the directory open as `dirfd`. */
  private path(dirfd: number, ptr: number, len: number): string {
    const dir = this.fds.get(dirfd);
    if (!dir || dir.node.kind !== "dir") throw new VfsError("ENOTDIR", "not a directory");
    return resolvePath(dir.path, this.string(ptr, len));
  }

  private writeStat(out: number, node: VNode): void {
    const v = this.view();
    const time = BigInt(node.mtime) * 1_000_000n;
    v.setBigUint64(out, 1n, true);
    v.setBigUint64(out + 8, BigInt(node.ino), true);
    v.setUint8(out + 16, node.kind === "dir" ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
    v.setBigUint64(out + 24, 1n, true);
    v.setBigUint64(out + 32, BigInt(node.kind === "file" ? node.size : 4096), true);
    v.setBigUint64(out + 40, time, true);
    v.setBigUint64(out + 48, time, true);
    v.setBigUint64(out + 56, time, true);
  }

  private readonly calls = {
    fd_prestat_get: (fd: number, out: number) => {
      const file = this.fds.get(fd);
      if (!file?.preopen) return ERRNO.BADF;
      const v = this.view();
      v.setUint8(out, 0);
      v.setUint32(out + 4, encoder.encode(file.preopen).length, true);
      return ERRNO.SUCCESS;
    },
    fd_prestat_dir_name: (fd: number, ptr: number, len: number) => {
      const file = this.fds.get(fd);
      if (!file?.preopen) return ERRNO.BADF;
      this.bytes().set(encoder.encode(file.preopen).subarray(0, len), ptr);
      return ERRNO.SUCCESS;
    },
    fd_fdstat_get: (fd: number, out: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      const v = this.view();
      v.setUint8(out, file.node.kind === "dir" ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
      v.setUint16(out + 2, file.append ? 1 : 0, true);
      v.setBigUint64(out + 8, ALL_RIGHTS, true);
      v.setBigUint64(out + 16, ALL_RIGHTS, true);
      return ERRNO.SUCCESS;
    },
    fd_fdstat_set_flags: (fd: number, flags: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      file.append = (flags & 1) !== 0;
      return ERRNO.SUCCESS;
    },
    fd_filestat_get: (fd: number, out: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      this.writeStat(out, file.node);
      return ERRNO.SUCCESS;
    },
    fd_filestat_set_size: (fd: number, size: bigint) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      if (file.node.kind !== "file") return ERRNO.ISDIR;
      const n = Number(size);
      reserve(file.node, n);
      if (n > file.node.size) file.node.data.fill(0, file.node.size, n);
      file.node.size = n;
      file.node.mtime = Date.now();
      file.written = true;
      return ERRNO.SUCCESS;
    },
    fd_filestat_set_times: () => ERRNO.SUCCESS,
    path_filestat_set_times: () => ERRNO.SUCCESS,
    fd_advise: () => ERRNO.SUCCESS,
    fd_allocate: () => ERRNO.SUCCESS,
    fd_sync: () => ERRNO.SUCCESS,
    fd_datasync: () => ERRNO.SUCCESS,
    fd_close: (fd: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      if (file.preopen) return ERRNO.SUCCESS;
      this.fds.delete(fd);
      if (file.written) this.vfs.changed(file.path);
      return ERRNO.SUCCESS;
    },
    fd_renumber: (from: number, to: number) => {
      const file = this.fds.get(from);
      if (!file) return ERRNO.BADF;
      this.fds.set(to, file);
      this.fds.delete(from);
      return ERRNO.SUCCESS;
    },
    fd_read: (fd: number, iovs: number, count: number, nread: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      if (file.node.kind !== "file") return ERRNO.ISDIR;
      const node = file.node;
      this.vfs.touch(node);
      const memory = this.bytes();
      let total = 0;
      for (const [buf, len] of this.iovecs(iovs, count)) {
        const n = Math.max(0, Math.min(len, node.size - file.pos));
        memory.set(node.data.subarray(file.pos, file.pos + n), buf);
        file.pos += n;
        total += n;
        if (n < len) break;
      }
      this.view().setUint32(nread, total, true);
      return ERRNO.SUCCESS;
    },
    fd_pread: (fd: number, iovs: number, count: number, offset: bigint, nread: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      const pos = file.pos;
      file.pos = Number(offset);
      const result = this.calls.fd_read(fd, iovs, count, nread);
      file.pos = pos;
      return result;
    },
    fd_write: (fd: number, iovs: number, count: number, nwritten: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      if (file.node.kind !== "file") return ERRNO.ISDIR;
      const node = file.node;
      const list = this.iovecs(iovs, count);
      const total = list.reduce((n, [, len]) => n + len, 0);
      if (file.append) file.pos = node.size;
      reserve(node, file.pos + total);
      if (file.pos > node.size) node.data.fill(0, node.size, file.pos);
      const memory = this.bytes();
      for (const [buf, len] of list) {
        node.data.set(memory.subarray(buf, buf + len), file.pos);
        file.pos += len;
      }
      node.size = Math.max(node.size, file.pos);
      node.mtime = Date.now();
      file.written = true;
      this.view().setUint32(nwritten, total, true);
      return ERRNO.SUCCESS;
    },
    fd_pwrite: (fd: number, iovs: number, count: number, offset: bigint, nwritten: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      const [pos, append] = [file.pos, file.append];
      file.pos = Number(offset);
      file.append = false;
      const result = this.calls.fd_write(fd, iovs, count, nwritten);
      [file.pos, file.append] = [pos, append];
      return result;
    },
    fd_seek: (fd: number, offset: bigint, whence: number, out: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      const size = file.node.kind === "file" ? file.node.size : 0;
      const base = whence === 0 ? 0 : whence === 1 ? file.pos : size;
      const pos = base + Number(offset);
      if (pos < 0) return ERRNO.INVAL;
      file.pos = pos;
      this.view().setBigUint64(out, BigInt(pos), true);
      return ERRNO.SUCCESS;
    },
    fd_tell: (fd: number, out: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      this.view().setBigUint64(out, BigInt(file.pos), true);
      return ERRNO.SUCCESS;
    },
    fd_readdir: (fd: number, buf: number, len: number, cookie: bigint, bufused: number) => {
      const file = this.fds.get(fd);
      if (!file) return ERRNO.BADF;
      if (file.node.kind !== "dir") return ERRNO.NOTDIR;
      const entries: [string, VNode][] = [[".", file.node], ["..", file.node], ...file.node.children];
      const v = this.view();
      const memory = this.bytes();
      let at = 0;
      for (let i = Number(cookie); i < entries.length && at < len; i++) {
        const [name, node] = entries[i];
        const encoded = encoder.encode(name);
        const entry = new Uint8Array(24 + encoded.length);
        const ev = new DataView(entry.buffer);
        ev.setBigUint64(0, BigInt(i + 1), true);
        ev.setBigUint64(8, BigInt(node.ino), true);
        ev.setUint32(16, encoded.length, true);
        ev.setUint8(20, node.kind === "dir" ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
        entry.set(encoded, 24);
        const n = Math.min(entry.length, len - at);
        memory.set(entry.subarray(0, n), buf + at);
        at += n;
      }
      v.setUint32(bufused, at, true);
      return ERRNO.SUCCESS;
    },
    path_filestat_get: (fd: number, _flags: number, ptr: number, len: number, out: number) => {
      const node = this.vfs.lookup(this.path(fd, ptr, len));
      if (!node) return ERRNO.NOENT;
      this.writeStat(out, node);
      return ERRNO.SUCCESS;
    },
    path_open: (fd: number, _dirflags: number, ptr: number, len: number, oflags: number, _base: bigint, _inheriting: bigint, fdflags: number, out: number) => {
      const path = this.path(fd, ptr, len);
      let node = this.vfs.lookup(path);
      let created = false;
      if (oflags & OFLAGS.CREAT) {
        if (node && oflags & OFLAGS.EXCL) return ERRNO.EXIST;
        if (!node) {
          const [parent, name] = this.vfs.parentOf(path);
          node = oflags & OFLAGS.DIRECTORY ? newDir() : newFile();
          parent.children.set(name, node);
          parent.mtime = Date.now();
          created = true;
        }
      }
      if (!node) return ERRNO.NOENT;
      if (oflags & OFLAGS.DIRECTORY && node.kind !== "dir") return ERRNO.NOTDIR;
      if (oflags & OFLAGS.TRUNC) {
        if (node.kind === "dir") return ERRNO.ISDIR;
        node.size = 0;
        node.mtime = Date.now();
        node.loaded = true;
        node.head = undefined;
      }
      const handle = this.nextFd++;
      this.fds.set(handle, { node, path, pos: 0, append: (fdflags & 1) !== 0, written: created || (oflags & OFLAGS.TRUNC) !== 0 });
      this.view().setUint32(out, handle, true);
      return ERRNO.SUCCESS;
    },
    path_create_directory: (fd: number, ptr: number, len: number) => {
      const path = this.path(fd, ptr, len);
      if (this.vfs.lookup(path)) return ERRNO.EXIST;
      const [parent, name] = this.vfs.parentOf(path);
      parent.children.set(name, newDir());
      parent.mtime = Date.now();
      this.vfs.changed(path);
      return ERRNO.SUCCESS;
    },
    path_remove_directory: (fd: number, ptr: number, len: number) => {
      const path = this.path(fd, ptr, len);
      const node = this.vfs.lookup(path);
      if (!node) return ERRNO.NOENT;
      if (node.kind !== "dir") return ERRNO.NOTDIR;
      if (node.children.size) return ERRNO.NOTEMPTY;
      if (path === "/") return ERRNO.PERM;
      this.vfs.remove(path);
      return ERRNO.SUCCESS;
    },
    path_unlink_file: (fd: number, ptr: number, len: number) => {
      const path = this.path(fd, ptr, len);
      const node = this.vfs.lookup(path);
      if (!node) return ERRNO.NOENT;
      if (node.kind === "dir") return ERRNO.ISDIR;
      this.vfs.remove(path);
      return ERRNO.SUCCESS;
    },
    path_rename: (fd: number, ptr: number, len: number, fd2: number, ptr2: number, len2: number) => {
      const from = this.path(fd, ptr, len);
      const to = this.path(fd2, ptr2, len2);
      const node = this.vfs.lookup(from);
      if (!node) return ERRNO.NOENT;
      const existing = this.vfs.lookup(to);
      if (existing && existing.kind !== node.kind) return existing.kind === "dir" ? ERRNO.ISDIR : ERRNO.NOTDIR;
      this.vfs.rename(from, to);
      // Open handles follow the file.
      for (const file of this.fds.values()) if (file.path === from) file.path = to;
      return ERRNO.SUCCESS;
    },
    path_link: () => ERRNO.NOTSUP,
    path_symlink: () => ERRNO.NOTSUP,
    path_readlink: (fd: number, ptr: number, len: number) => (this.vfs.lookup(this.path(fd, ptr, len)) ? ERRNO.INVAL : ERRNO.NOENT),
    sock_accept: () => ERRNO.NOTSUP,
    sock_recv: () => ERRNO.NOTSUP,
    sock_send: () => ERRNO.NOTSUP,
    sock_shutdown: () => ERRNO.NOTSUP,

    // The page's own imports (`qsmxt-browser-host`).
    "qsmxt.http_get": async (url: number, urlLen: number, path: number, pathLen: number, err: number, errCap: number) => {
      const target = resolvePath(this.options.cwd, this.string(path, pathLen));
      const result = await this.options.host.httpGet(this.string(url, urlLen), target, this.ended.signal);
      if (typeof result === "number") return result;
      const message = encoder.encode(result.error).subarray(0, errCap);
      this.bytes().set(message, err);
      return -Math.max(1, message.length);
    },
    "qsmxt.dcm2niix": async (args: number, argsLen: number, log: number, logLen: number) => {
      const words = JSON.parse(this.string(args, argsLen)) as string[];
      // Paths become absolute; options stay as they are.
      const resolved = words.map((w, i) => (i === words.length - 1 || words[i - 1] === "-o" ? resolvePath(this.options.cwd, w) : w));
      return await this.options.host.dcm2niix(resolved, resolvePath(this.options.cwd, this.string(log, logLen)), this.ended.signal);
    },
    "qsmxt.terminal_size": () => {
      const [cols, rows] = this.options.size();
      return ((cols & 0xffff) << 16) | (rows & 0xffff);
    },
    "qsmxt.event": (json: number, len: number) => {
      this.options.host.event?.(this.string(json, len));
      return 0;
    },
    // The next queued message: its length once written, 0 for none, minus its length when the
    // buffer is too small (it stays queued for a call with a buffer that fits).
    "qsmxt.page_command": (buf: number, cap: number) => {
      const next = this.commands[0];
      if (!next) return 0;
      if (next.length > cap) return -next.length;
      this.bytes().set(next, buf);
      this.commands.shift();
      return next.length;
    },
    "qsmxt.open_file": (path: number, len: number) => {
      this.options.host.openFile(resolvePath(this.options.cwd, this.string(path, len)));
      return 0;
    },
  };
}

