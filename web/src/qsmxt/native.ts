/**
 * The native back end: the page served by `qsmxt web`, with QSMxT running on the machine that
 * serves it (design: work/handovers/2026-12-03-qsmxt-web-design.md). In place of the in-browser
 * layers:
 *
 * - processes: `NativeProcess`, with `WasiProcess`'s surface (exited, kill, stdin, page
 *   messages, memory), each a native `qsmxt` on the server, in a pty or with pipes;
 * - files: the page's Vfs stays the model; it is filled from the server's tree as files not read
 *   yet (read when used, over HTTP), kept up to date from the server's change notifications, and
 *   what the page writes, creates, moves or removes is done on the server too.
 *
 * One WebSocket (`api/ws`) carries requests, process output, events and changes; file bytes go
 * over HTTP (`api/file`). URLs are relative, so the page works under a proxy's path.
 */
import type { FileNode, Vfs } from "./vfs.ts";
import { requestText, settle } from "../backend/api.ts";
import { fromPage, fromServedPage, PROTOCOL, toPage, type Spawn, type Spawned, type Entry as ProtocolEntry, type FolderStatus, type Hello as V1Hello, type Listing, type ProcessList } from "../protocol/index.ts";

export interface Hello {
  qsmxt: "web";
  version: string;
  host: string;
  root: string;
  cpus: number;
  memory_bytes: number | null;
  available_bytes: number | null;
  /** The server user's home folder (paths shown with ~). */
  home?: string | null;
  /** Where the page may move its root (qsmxt web --browse), if anywhere. */
  browse?: string | null;
  /** Roots used lately, the last first. */
  recent?: string[];
  /** What the server lets the page do (qsmxt web --policy …). */
  policy?: { name: string; download: boolean; upload: boolean; outputs_only: boolean; quantitative_only: boolean; hide_identifiers: boolean; shell: "none" | "qsmxt" | "full"; password: boolean };
}

/** Whether `qsmxt web` serves this page: its hello, else undefined (a static host). */
export async function probeNative(): Promise<Hello | undefined> {
  try {
    const r = await fetch("api/hello", { cache: "no-store" });
    if (!r.ok || !(r.headers.get("content-type") ?? "").includes("json")) return undefined;
    const hello = (await r.json()) as Hello;
    return hello.qsmxt === "web" ? hello : undefined;
  } catch {
    return undefined;
  }
}

/** An entry as the page keeps it (its path a page path). */
interface Entry {
  path: string;
  kind: "file" | "dir";
  size: number;
  mtime: number;
  /** A NIfTI's header, or an unknown file's first bytes (base64). */
  head?: string;
  /** A small text file's bytes (base64), sent with it. */
  data?: string;
  gone?: boolean;
}

/** An entry on the wire (protocol v1: a data path; `data`/`head` as `INLINE` asks). */
type WireEntry = ProtocolEntry & { data?: string | null; head?: string | null };

function pageEntry(e: WireEntry): Entry {
  return { path: toPage(e.path), kind: e.kind === "dir" ? "dir" : "file", size: e.size, mtime: e.mtime, gone: e.gone, data: e.data ?? undefined, head: e.head ?? undefined };
}

/** What listings and changes carry of each file: small text files' bytes (read synchronously,
 * as stored small files are), NIfTI headers, DICOM's preamble. */
const INLINE = { max_bytes: 65536, nifti_head: true, sniff: true };

type Listener = (message: Record<string, unknown>) => void;

const b64 = (data: string) => Uint8Array.from(atob(data), (c) => c.charCodeAt(0));
function toB64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

export class NativeLink {
  private socket: WebSocket | undefined;
  private nextId = 1;
  private readonly pending = new Map<number, { resolve: (v: Record<string, unknown>) => void; reject: (e: Error) => void }>();
  private readonly procs = new Map<number, Listener>();
  private readonly queued: string[] = [];
  /** The server's root moved (from this page or another). */
  onRoot: ((root: string) => void) | undefined;
  /** The connection changed: up, or lost (reconnecting). */
  onState: ((up: boolean) => void) | undefined;
  private vfs: Vfs | undefined;
  private applying = false;
  private retry = 500;

  constructor(readonly hello: Hello) {}

  connect(): Promise<void> {
    return new Promise((resolve) => {
      const url = new URL("api/ws", location.href);
      url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
      const ws = new WebSocket(url);
      this.socket = ws;
      ws.onopen = () => {
        this.retry = 500;
        // Protocol v1 from the first message on (PROTOCOL.md §2): its notices, the small files'
        // bytes and NIfTI headers in the `changed` ones.
        const id = this.nextId++;
        this.pending.set(id, {
          resolve: (m) => {
            this.server = (m as { result?: V1Hello }).result;
            for (const q of this.queued.splice(0)) ws.send(q);
            this.onState?.(true);
            resolve();
          },
          reject: () => resolve(),
        });
        ws.send(requestText(id, "hello", { protocol: PROTOCOL, client: "qsmxt-page", inline: INLINE }));
      };
      ws.onmessage = (e) => this.message(JSON.parse(String(e.data)) as Record<string, unknown>);
      ws.onclose = () => {
        this.onState?.(false);
        // Every request so far fails, so none of them may still go when the connection is back
        // (the caller has been told: a Run would otherwise start unseen). Requests made from now
        // wait for it.
        for (const [, p] of this.pending) p.reject(new Error("the connection to qsmxt web was lost"));
        this.pending.clear();
        this.queued.length = 0;
        setTimeout(() => void this.connect().then(() => Promise.all([this.resync(), this.reattach()])).then(() => this.findJobs())
          .catch((error) => console.warn("qsmxt web: catching up after reconnecting failed", error)), this.retry);
        this.retry = Math.min(10_000, this.retry * 2);
        resolve();
      };
    });
  }

  get up(): boolean {
    return this.socket?.readyState === WebSocket.OPEN && this.server !== undefined;
  }

  /** The server's `hello` (protocol v1), once connected. */
  server: V1Hello | undefined;

  /** A results folder's status changed (QSMxT's status files; `status` notices). */
  onStatus: ((folder: string, status: FolderStatus) => void) | undefined;

  /** A protocol v1 request (`{id, method, params}`): its result, or an ApiFailure. */
  call(method: string, params?: unknown): Promise<unknown> {
    const id = this.nextId++;
    const text = requestText(id, method, params);
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve: (m) => settle(m, resolve, reject), reject });
      if (this.up) this.socket!.send(text);
      else this.queued.push(text);
    });
  }

  /** After a reconnect: processes still running on the server keep their tabs (their output
   * goes on from now); those that ended meanwhile end here too. */
  private async reattach(): Promise<void> {
    const r = await this.processes();
    if (!r) return;
    const alive = new Set(r.procs);
    // A run that went on while the server restarted: followed again under its new number.
    const found = r.jobs;
    for (const [proc, listener] of [...this.procs]) {
      const args = this.argsOf.get(proc);
      const again = !alive.has(proc) && args && found.find((j) => !this.procs.has(j.proc) && args.every((a, i) => j.args[i] === a));
      if (!again) continue;
      this.procs.delete(proc);
      this.procs.set(again.proc, listener);
      this.argsOf.set(again.proc, args);
      alive.add(again.proc);
      this.moved.get(proc)?.(again.proc);
    }
    for (const [proc, listener] of [...this.procs]) {
      if (!alive.has(proc)) listener({ notice: "output", proc, fd: 2, data: btoa("\r\n[it ended while the connection was down]\r\n") });
      if (!alive.has(proc)) listener({ notice: "exit", proc, code: -1 });
    }
  }

  /** Runs going on on the server that this page does not follow yet (its `onJobs`). */
  async findJobs(): Promise<void> {
    const r = await this.processes();
    const jobs = (r?.jobs ?? []).filter((j) => !this.procs.has(j.proc));
    if (jobs.length) this.onJobs?.(jobs);
  }

  /** The server's processes and detached runs (`process.list`), its runs' events as JSON text. */
  private async processes(): Promise<{ procs: number[]; jobs: ServerJob[] } | undefined> {
    const r = await this.call("process.list").catch(() => undefined) as ProcessList | undefined;
    if (!r) return undefined;
    const jobs = ((r.jobs as unknown as (Omit<ServerJob, "events"> & { events: unknown[] })[]) ?? []).map((j) => ({ ...j, events: (j.events ?? []).map((e) => (typeof e === "string" ? e : JSON.stringify(e))) }));
    return { procs: r.procs, jobs };
  }

  onJobs: ((jobs: ServerJob[]) => void) | undefined;
  /** Each process's arguments (to know a run again after a restart), and who to tell its new number. */
  readonly argsOf = new Map<number, string[]>();
  readonly moved = new Map<number, (proc: number) => void>();

  /** Messages for process `proc` (output, events, memory, exit). */
  listen(proc: number, listener: Listener): void {
    this.procs.set(proc, listener);
  }

  forget(proc: number): void {
    this.procs.delete(proc);
  }

  private message(m: Record<string, unknown>): void {
    if (typeof m.id === "number") {
      const p = this.pending.get(m.id);
      this.pending.delete(m.id);
      if (!p) return;
      // A v1 reply (`ok`) is settled by its caller.
      if ("ok" in m) p.resolve(m);
      else if (m.error) p.reject(new Error(String(m.error)));
      else p.resolve(m);
      return;
    }
    switch (m.notice) {
      case "changed": return this.changed((m.entries as WireEntry[]).map(pageEntry));
      case "root": return this.onRoot?.(String(m.root_label));
      case "status": return this.onStatus?.(toPage(String(m.folder)), m.status as FolderStatus);
      case "resync":
        // Notices were dropped: the tree and the processes again.
        void this.resync().then(() => this.reattach()).catch(() => {});
        return;
      case "run_event":
        // A detached run's (not started here): found with the others.
        if (m.proc === null || m.proc === undefined) return void this.findJobs();
    }
    if (typeof m.proc === "number") this.procs.get(m.proc)?.(m);
  }

  // ─── Files ───

  /** The server's files as the page's /data (and /tmp): read when used. */
  async attach(vfs: Vfs): Promise<void> {
    this.vfs = vfs;
    this.patch(vfs);
    await this.resync();
  }

  /**
   * The tree again (at the start, and after a reconnect), folder by folder (R4): every folder but
   * those of a run's intermediate files (`lazyDir`), which are listed when opened (`vfs.lazy`):
   * datasets, their derivatives and results folders are all there for recognition.
   */
  private async resync(): Promise<void> {
    const vfs = this.vfs;
    if (!vfs) return;
    vfs.lazy = (path, deep) => this.listLazy(path, deep);
    const seen = new Set<string>();
    this.unlisted.clear();
    const r = await this.walkListed("/data", seen);
    this.resyncing = true;
    this.applying = true;
    try {
      for (const e of r) this.apply(vfs, e);
      for (const [path, node] of vfs.walk("/data")) if (!seen.has(path) && node.source && !this.underUnlisted(path)) this.originals.remove(path);
    } finally {
      this.applying = false;
      this.resyncing = false;
    }
  }

  /** Folders listed only when opened (their paths), until they are. */
  private readonly unlisted = new Set<string>();

  /**
   * Whether folder `dir` (in a folder whose entries are `siblings`) holds a run's intermediate
   * files: the shared step store (`qsmxt-variants/steps`), or a step's folder in a run's workflow
   * folder (beside its `.pipeline_state.json`).
   */
  private lazyDir(dir: string, siblings: Entry[]): boolean {
    if (/\/derivatives\/qsmxt-variants\/steps$/.test(dir)) return true;
    const parent = dir.slice(0, dir.lastIndexOf("/"));
    return /\/workflow\//.test(dir) && siblings.some((e) => e.path === `${parent}/.pipeline_state.json`);
  }

  private underUnlisted(path: string): boolean {
    for (const u of this.unlisted) if (path === u || path.startsWith(`${u}/`)) return true;
    return false;
  }

  /** Every entry under `root`, a folder at a time (8 at once), the lazy folders left unlisted. */
  private async walkListed(root: string, seen: Set<string>): Promise<Entry[]> {
    const out: Entry[] = [];
    const queue = [root];
    const work = async (): Promise<void> => {
      for (let dir = queue.shift(); dir !== undefined; dir = queue.shift()) {
        const entries = await this.list(dir, false);
        for (const e of entries) {
          seen.add(e.path);
          out.push(e);
          if (e.kind !== "dir") continue;
          if (this.lazyDir(e.path, entries)) this.unlisted.add(e.path);
          else queue.push(e.path);
        }
      }
    };
    // Workers take folders as the listings bring them.
    let active = 0;
    await new Promise<void>((done, fail) => {
      const spawn = () => {
        while (active < 8 && queue.length) {
          active++;
          void work().then(() => {
            active--;
            if (!queue.length && !active) done();
            else spawn();
          }, fail);
        }
        if (!queue.length && !active) done();
      };
      spawn();
    });
    return out;
  }

  /** Entries listed whole (their folders need no listing of their own). */
  private applyAll(entries: Entry[]): void {
    const vfs = this.vfs;
    if (!vfs) return;
    const was = this.resyncing;
    this.applying = this.resyncing = true;
    try {
      for (const e of entries) this.apply(vfs, e);
    } finally {
      this.applying = false;
      this.resyncing = was;
    }
  }

  /** The unlisted folder holding `path`, or `path` itself (`deep`: and those under it), listed whole now. */
  private async listLazy(path: string, deep = false): Promise<void> {
    const vfs = this.vfs;
    // The folder holding `path`, and (`path` a folder) those under it.
    const todo = [...this.unlisted].filter((u) => path === u || path.startsWith(`${u}/`) || (deep && u.startsWith(`${path}/`)));
    if (!vfs || !todo.length) return;
    for (const dir of todo) {
      this.unlisted.delete(dir);
      try {
        this.applyAll(await this.list(dir, true));
      } catch {
        this.unlisted.add(dir);
      }
    }
  }

  private changed(entries: Entry[]): void {
    const vfs = this.vfs;
    if (!vfs) return;
    this.applying = true;
    try {
      for (const e of entries) {
        // In a folder not listed yet: listed whole when it is opened.
        if (this.underUnlisted(e.path) && !this.unlisted.has(e.path)) continue;
        if (e.gone) {
          if (vfs.exists(e.path) && !this.writing.has(e.path)) {
            try {
              this.originals.remove(e.path);
            } catch {}
          }
        } else this.apply(vfs, e);
      }
    } finally {
      this.applying = false;
    }
  }

  private resyncing = false;

  /** A folder's whole contents from the server (moved in whole), applied; a run's intermediate files left for later. */
  private async fillDir(path: string): Promise<void> {
    const vfs = this.vfs;
    if (!vfs) return;
    try {
      this.applyAll((await this.walkListed(path, new Set())).filter((e) => !vfs.exists(e.path) || e.kind !== "dir"));
    } catch {}
  }

  /** A folder's entries (`files.list`), with the small files' bytes and NIfTI headers. */
  private async list(path: string, deep: boolean): Promise<Entry[]> {
    const r = await this.call("files.list", { dir: fromPage(path), depth: deep ? 64 : 1, inline: INLINE }) as Listing;
    return (r.entries as WireEntry[]).map(pageEntry);
  }

  /** One entry of the server's: a folder, or a file not read yet (unless it is already as it is). */
  private apply(vfs: Vfs, e: Entry): void {
    if (e.kind === "dir") {
      if (!vfs.exists(e.path)) {
        this.originals.mkdirp(e.path);
        // A folder that arrived whole (moved or renamed in, as `qsmxt variants rename` does): its
        // contents too, which the watcher does not report one by one.
        if (!this.resyncing) void this.fillDir(e.path);
      }
      return;
    }
    // A file the page itself is writing up: the server's copy is ours.
    if (this.writing.has(e.path)) return;
    const node = vfs.lookup(e.path);
    if (node?.kind === "file" && node.size === e.size && Math.abs(node.mtime - e.mtime) < 2) return;
    if (node?.kind === "dir") return;
    const path = e.path;
    if (e.data !== undefined) {
      // Small: here at once, read synchronously as stored small files are.
      this.originals.writeFile(path, b64(e.data));
      const made = vfs.lookup(path);
      if (made?.kind === "file") made.mtime = e.mtime;
      return;
    }
    vfs.addStored(path, { read: () => this.read(path), size: e.size, mtime: e.mtime }, e.head ? b64(e.head) : undefined);
  }

  /** A file's bytes from the server. */
  async read(path: string): Promise<Uint8Array> {
    const r = await fetch(`api/file?path=${encodeURIComponent(path)}`, { cache: "no-store" });
    if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
    return new Uint8Array(await r.arrayBuffer());
  }

  private originals!: { mkdirp: Vfs["mkdirp"]; remove: Vfs["remove"]; rename: Vfs["rename"]; writeFile: Vfs["writeFile"] };
  /** Paths being written up, so their notifications are not taken for someone else's change. */
  private readonly writing = new Map<string, ReturnType<typeof setTimeout>>();

  /**
   * What the page does to its files, done on the server too: writes (sent shortly after, the
   * latest bytes), new folders, moves and removals. Files not read yet are never sent (they have
   * no bytes here).
   */
  private patch(vfs: Vfs): void {
    const o = {
      mkdirp: vfs.mkdirp.bind(vfs), remove: vfs.remove.bind(vfs), rename: vfs.rename.bind(vfs), writeFile: vfs.writeFile.bind(vfs),
    };
    this.originals = o;
    const mine = (path: string) => path === "/data" || path.startsWith("/data/") || path.startsWith("/tmp/");
    // The page's /tmp is the server's too: what its processes write there is read back from the
    // server (`readBack`), not announced, so it may not be here.
    const scratch = (path: string) => path.startsWith("/tmp/");
    vfs.mkdirp = (path: string) => {
      const existed = vfs.exists(path);
      const node = o.mkdirp(path);
      if (!this.applying && !existed && mine(path)) void this.call("files.mkdir", { path: fromServedPage(path) }).catch(() => {});
      return node;
    };
    vfs.writeFile = (path: string, bytes: Uint8Array) => {
      o.writeFile(path, bytes);
      if (!this.applying && mine(path)) this.upload(path);
    };
    vfs.remove = (path: string) => {
      if (!scratch(path) || vfs.exists(path)) o.remove(path);
      if (!this.applying && mine(path)) void this.call("files.remove", { path: fromServedPage(path) }).catch(() => {});
    };
    vfs.rename = (from: string, to: string) => {
      o.rename(from, to);
      if (!this.applying && mine(from)) void this.call("files.rename", { from: fromServedPage(from), to: fromServedPage(to) }).catch(() => {});
    };
  }

  /** Writes not sent yet (debounced), and PUTs on their way: a process starts after both. */
  private readonly due = new Set<string>();
  private readonly inflight = new Set<Promise<unknown>>();

  private upload(path: string): void {
    clearTimeout(this.writing.get(path));
    this.due.add(path);
    this.writing.set(path, setTimeout(() => {
      this.due.delete(path);
      this.track(this.put(path));
    }, 150));
  }

  /** A PUT followed until it is done (flush waits for it). */
  private track<T>(p: Promise<T>): Promise<T> {
    this.inflight.add(p);
    void p.finally(() => this.inflight.delete(p)).catch(() => {});
    return p;
  }

  private async put(path: string): Promise<void> {
    const node = this.vfs?.lookup(path) as FileNode | undefined;
    try {
      if (node?.kind !== "file" || node.loaded === false) return;
      const body = node.data.slice(0, node.size);
      await fetch(`api/file?path=${encodeURIComponent(path)}`, { method: "PUT", body });
    } finally {
      // Its own notification is let through once the write is done.
      setTimeout(() => this.writing.delete(path), 800);
    }
  }

  /** An upload: `file` streamed to the server's disk at `path` (it then appears through the
   * server's change notice, read when used). */
  async putFile(path: string, file: Blob): Promise<void> {
    const r = await this.track(fetch(`api/file?path=${encodeURIComponent(path)}`, { method: "PUT", body: file }));
    if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
  }

  /**
   * One slice of a volume, cut on the server (qsmxt web /api/slice): what a tile draws, without
   * the volume here. `mask`: crop and centre on it; `outline`: its slice too.
   */
  async slice(path: string, plane: string, fraction: number, mask?: string, outline = false): Promise<NativeSlice> {
    const q = new URLSearchParams({ path, plane, fraction: String(fraction) });
    if (mask) q.set("mask", mask);
    if (outline) q.set("outline", "1");
    const r = await fetch(`api/slice?${q}`, { cache: "no-store" });
    if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
    const j = (await r.json()) as { width: number; height: number; aspect: number; index: number; crop: [number, number, number, number]; values: string; mask?: string };
    const bytes = b64(j.values);
    const values = new Float32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 4);
    const maskSlice = j.mask ? Float32Array.from(b64(j.mask)) : undefined;
    return { slice: { width: j.width, height: j.height, values, aspect: j.aspect, place: () => [0, 0] }, index: j.index, crop: j.crop, mask: maskSlice };
  }

  /** Every write the page has queued, sent (before a process reads them). */
  async flush(): Promise<void> {
    // Those still waiting for their debounce go now; then every PUT on its way (theirs, earlier
    // ones, uploads) has finished before the caller (a spawn) goes on.
    const paths = [...this.due];
    this.due.clear();
    for (const p of paths) {
      clearTimeout(this.writing.get(p));
      this.track(this.put(p));
    }
    await Promise.allSettled([...this.inflight]);
  }
}

/** A tile's slice from the server (the shape qcgrid.ts `tileSlice` gives, plus the mask's). */
export interface NativeSlice {
  slice: { width: number; height: number; values: Float32Array; aspect: number; place: (c: number[]) => [number, number] };
  index: number;
  crop: [number, number, number, number];
  mask?: Float32Array;
}

export interface NativeProcessOptions {
  args: string[];
  env: Record<string, string>;
  cwd: string;
  pty: boolean;
  output(fd: number, data: Uint8Array): void;
  size(): [number, number];
  event?(json: string): void;
  /** A real login shell (qsmxt web --shell full) rather than `qsmxt args`. */
  shell?: boolean;
  /** A process already running on the server (a run found again): followed, not started. */
  adopt?: number;
}

/** A run going on on the server that this page did not start (or started before a reload). */
export interface ServerJob {
  proc: number;
  args: string[];
  started: number;
  /** Its events so far, as JSON lines. */
  events: string[];
  /** The end of its log so far. */
  log: string;
}

/** A native `qsmxt` on the server, with `WasiProcess`'s surface. */
export class NativeProcess {
  /** Its terminal is resized on the server: no size reports on its stdin (shell.ts). */
  readonly resizesItself = true;
  readonly exited: Promise<number>;
  readonly started = Date.now();
  private resolveExit!: (code: number) => void;
  private proc: number | undefined;
  /** Its number on the server, once known (undefined: it never started). */
  readonly procReady: Promise<number | undefined>;
  private resolveProc!: (proc: number | undefined) => void;
  private done = false;
  private memory = 0;
  private readonly early: (() => void)[] = [];
  private lastSize = "";
  private sizer: ReturnType<typeof setInterval> | undefined;

  constructor(private readonly link: NativeLink, private readonly options: NativeProcessOptions) {
    this.exited = new Promise((resolve) => { this.resolveExit = resolve; });
    this.procReady = new Promise((resolve) => { this.resolveProc = resolve; });
    const [cols, rows] = options.size();
    this.lastSize = `${cols}x${rows}`;
    if (options.adopt !== undefined) {
      this.proc = options.adopt;
      this.resolveProc(this.proc);
      link.listen(this.proc, (m) => this.message(m));
      if (options.pty) {
        // A terminal found again (a TUI after a reload): sized as here, and drawn again by a resize
        // (its screen so far is not replayed).
        this.lastSize = "";
        void link.call("process.resize", { proc: this.proc, size: { cols: Math.max(2, cols - 1), rows } }).catch(() => {})
          .then(() => this.resize());
        this.sizer = setInterval(() => this.resize(), 400);
      }
      return;
    }
    void link.flush().then(() => link.call("process.spawn", { spawn: spawnOf(options), terminal: options.pty ? { cols, rows } : null, link: false }) as Promise<Spawned>)
      .then((r) => {
        this.proc = Number(r.proc);
        this.resolveProc(this.proc);
        link.listen(this.proc, (m) => this.message(m));
        link.argsOf.set(this.proc, options.args);
        link.moved.set(this.proc, (proc) => { this.proc = proc; });
        for (const f of this.early.splice(0)) f();
        if (options.pty) this.sizer = setInterval(() => this.resize(), 400);
      })
      .catch((error: Error) => {
        this.resolveProc(undefined);
        options.output(2, new TextEncoder().encode(`\r\nqsmxt web: ${error.message}\r\n`));
        this.finish(127);
      });
  }

  private message(m: Record<string, unknown>): void {
    switch (m.notice) {
      case "output":
        this.options.output(Number(m.fd ?? 1), b64(String(m.data)));
        break;
      case "run_event":
        this.options.event?.(JSON.stringify(m.event));
        break;
      case "tui_event":
        // The TUI's events with the page's paths (the TUI link and its panels use them).
        this.options.event?.(JSON.stringify(tuiPaths(m.event as Record<string, unknown>)));
        break;
      case "memory":
        this.memory = Math.max(this.memory, Number(m.bytes));
        break;
      case "exit":
        this.finish(Number(m.code));
        break;
    }
  }

  private finish(code: number): void {
    if (this.done) return;
    this.done = true;
    clearInterval(this.sizer);
    if (this.proc !== undefined) this.link.forget(this.proc);
    this.resolveExit(code);
  }

  private resize(): void {
    const [cols, rows] = this.options.size();
    const size = `${cols}x${rows}`;
    if (size === this.lastSize || this.proc === undefined) return;
    this.lastSize = size;
    void this.link.call("process.resize", { proc: this.proc, size: { cols, rows } }).catch(() => {});
  }

  private when(f: () => void): void {
    if (this.proc === undefined) this.early.push(f);
    else f();
  }

  get running(): boolean {
    return !this.done;
  }

  /** Its peak resident memory so far. */
  get memoryBytes(): number {
    return this.memory;
  }

  writeStdin(data: Uint8Array): void {
    const copy = data.slice();
    this.when(() => void this.link.call("process.stdin", { proc: this.proc, data: toB64(copy) }).catch(() => {}));
  }

  /** A message for the TUI (tuilink.ts), through its page link. */
  send(json: string): void {
    this.when(() => void this.link.call("process.page", { proc: this.proc, message: JSON.parse(json) }).catch(() => {}));
  }

  kill(code = 130): void {
    if (this.proc === undefined) {
      this.early.push(() => void this.link.call("process.kill", { proc: this.proc }).catch(() => {}));
      return;
    }
    void this.link.call("process.kill", { proc: this.proc }).catch(() => {});
    // The server says when it has ended; a lost connection ends it here.
    setTimeout(() => { if (!this.link.up) this.finish(code); }, 4000);
  }
}

/**
 * What a process is, for `process.spawn` (PROTOCOL.md §8): the TUI, the Mask preview, a login
 * shell, else a qsmxt command line (the terminal's, the page's jobs).
 */
function spawnOf(o: NativeProcessOptions): Spawn {
  if (o.shell) return { command: "shell" };
  const [first, second] = o.args;
  if (first === "tui" && o.args.length <= 2) return { command: "tui", dataset: second ? fromPage(second) : null };
  if (first === "mask" && second === "preview" && o.args.length === 2) return { command: "mask_preview" };
  return { command: "cli", argv: o.args };
}

/** A TUI event's paths (data paths on the wire) as the page's (`/data/…`). */
function tuiPaths(e: Record<string, unknown>): Record<string, unknown> {
  const out = { ...e };
  for (const k of ["bids_dir", "output_dir", "config_file", "magnitude", "phase"]) {
    const v = out[k];
    if (typeof v === "string" && v && !v.startsWith("/")) out[k] = toPage(v);
  }
  return out;
}
