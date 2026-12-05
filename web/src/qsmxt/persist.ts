/**
 * /data kept in the browser between visits: the in-memory file system (vfs.ts) stays what QSMxT's
 * threads work on, and is mirrored to the Origin Private File System, write-through and debounced.
 * Each flush compares /data with what was last stored (by size and time) and writes what changed,
 * in chunks, and removes what is gone; a run writing many files becomes one flush after it. On
 * load, /data is listed back before the page looks at it: small files are read at once, larger
 * ones when first used (vfs.ts), so a large store costs little memory until its files are used.
 *
 * One tab at a time owns the store (a Web Lock); another tab works in memory only, and says so.
 * OPFS writes go through createWritable, which commits a file whole on close: a file is stored
 * complete or not at all, so an interrupted flush leaves the last good copy.
 */
import type { DirNode, FileNode, Vfs } from "./vfs.ts";

const ROOT = "/data";
const CHUNK = 8 * 1024 * 1024;
const DEBOUNCE_MS = 1500;
/** While changes keep coming (a long run, a download), stored at least this often. */
const MAX_WAIT_MS = 10000;

export interface Restored {
  files: number;
  bytes: number;
  ms: number;
}

/** Why the store is not in use, when it is not. */
export type Unavailable = "unsupported" | "other-tab" | "skipped";

/** Stored files up to this size are read back at once; larger ones when first used. */
const READ_AT_ONCE = 1 << 20;
/** The first bytes kept of a file not read yet (a DICOM file's preamble and magic). */
const HEAD = 4096;

/**
 * A file's stored copy, to read it from: its size and time as stored (the file in memory is
 * unchanged while they match).
 */
function storedSource(handle: FileSystemFileHandle, as: { size: number; lastModified: number }): NonNullable<FileNode["source"]> {
  return {
    size: as.size, mtime: as.lastModified,
    read: async () => new Uint8Array(await (await handle.getFile()).arrayBuffer()),
  };
}

function opfsSupported(): boolean {
  return typeof navigator !== "undefined" && !!navigator.storage?.getDirectory
    && typeof FileSystemFileHandle !== "undefined" && "createWritable" in FileSystemFileHandle.prototype;
}

export class DataStore {
  /** What is stored now: each file's `size:mtime`, by its path under /data. */
  private stored = new Map<string, string>();
  private storedDirs = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private flushing: Promise<void> = Promise.resolve();
  private again = false;
  private root: FileSystemDirectoryHandle | undefined;
  private paused = false;
  /** Why it does not store, if it does not. */
  unavailable: Unavailable | undefined;
  /** Called after each flush (the footer's usage). */
  onFlushed: (() => void) | undefined;
  /** Called when storing fails (the quota reached, say), with why. */
  onError: ((why: string) => void) | undefined;

  constructor(private readonly vfs: Vfs) {}

  /**
   * Takes the store (unless another tab has it) and reads /data back from it. Resolves with what
   * was restored, or undefined when nothing is stored or the store is not available.
   */
  async open(): Promise<Restored | undefined> {
    if (!opfsSupported()) {
      this.unavailable = "unsupported";
      return undefined;
    }
    if (navigator.locks) {
      const owner = await new Promise<boolean>((resolve) => {
        void navigator.locks.request("qsmxt-data-store", { ifAvailable: true }, (lock) => {
          resolve(!!lock);
          // Held for as long as the tab is open.
          return lock ? new Promise<void>(() => {}) : undefined;
        });
      });
      if (!owner) {
        this.unavailable = "other-tab";
        return undefined;
      }
    }
    const top = await navigator.storage.getDirectory();
    this.root = await top.getDirectoryHandle("data", { create: true });
    const started = performance.now();
    const restored = { files: 0, bytes: 0, ms: 0 };
    this.paused = true;
    try {
      await this.read(this.root, ROOT, restored);
    } finally {
      this.paused = false;
    }
    this.vfs.onChange((path) => { if (path === ROOT || path.startsWith(`${ROOT}/`)) this.soon(); });
    restored.ms = Math.round(performance.now() - started);
    return restored.files ? restored : undefined;
  }

  /** Reads `dir` into the VFS at `path`, noting it as stored. */
  private async read(dir: FileSystemDirectoryHandle, path: string, restored: { files: number; bytes: number }): Promise<void> {
    this.vfs.mkdirp(path);
    this.storedDirs.add(path);
    for await (const [name, handle] of (dir as unknown as AsyncIterable<[string, FileSystemHandle]>)) {
      const child = `${path}/${name}`;
      if (handle.kind === "directory") {
        await this.read(handle as FileSystemDirectoryHandle, child, restored);
      } else {
        const file = await (handle as FileSystemFileHandle).getFile();
        const source = storedSource(handle as FileSystemFileHandle, file);
        if (file.size <= READ_AT_ONCE) {
          const node = this.vfs.addStored(child, source);
          await this.vfs.ensure(node);
        } else {
          // Listed now, read when first used: its first bytes say what it is meanwhile.
          this.vfs.addStored(child, source, new Uint8Array(await file.slice(0, HEAD).arrayBuffer()));
        }
        this.stored.set(child, `${file.size}:${file.lastModified}`);
        restored.files++;
        restored.bytes += file.size;
      }
    }
  }

  private soon(): void {
    if (this.paused || !this.root) return;
    clearTimeout(this.timer);
    const now = performance.now();
    this.dirtySince ??= now;
    const wait = Math.max(0, Math.min(DEBOUNCE_MS, this.dirtySince + MAX_WAIT_MS - now));
    this.timer = setTimeout(() => {
      this.dirtySince = undefined;
      void this.flush();
    }, wait);
  }

  /** When the first change not yet stored was made. */
  private dirtySince: number | undefined;

  /** Writes what changed in /data since the last flush, and removes what is gone. */
  flush(): Promise<void> {
    if (!this.root) return Promise.resolve();
    // One flush at a time; a change during one is picked up by one more after it.
    this.again = true;
    this.flushing = this.flushing.then(async () => {
      while (this.again) {
        this.again = false;
        await this.sync().catch((error) => {
          console.warn("qsmxt: storing /data failed", error);
          const quota = error instanceof DOMException && error.name === "QuotaExceededError";
          this.onError?.(quota ? "the browser's storage for this page is full" : error instanceof Error ? error.message : String(error));
        });
      }
      this.onFlushed?.();
    });
    return this.flushing;
  }

  private async sync(): Promise<void> {
    const files = new Map<string, string>();
    const dirs = new Set<string>();
    const walk = (node: DirNode, path: string) => {
      dirs.add(path);
      for (const [name, child] of node.children) {
        const p = `${path}/${name}`;
        if (child.kind === "dir") walk(child, p);
        else files.set(p, `${child.size}:${child.mtime}`);
      }
    };
    const top = this.vfs.lookup(ROOT);
    if (top?.kind === "dir") walk(top, ROOT);
    // What is about to be written is read first (a file moved is still read from where it was
    // stored, which is removed below).
    for (const [path, signature] of files) {
      if (this.stored.get(path) === signature) continue;
      const node = this.vfs.lookup(path);
      if (node?.kind === "file") await this.vfs.ensure(node);
    }
    // Gone: files first, then folders, deepest first.
    for (const path of [...this.stored.keys()]) {
      if (files.has(path)) continue;
      await this.removeEntry(path);
      this.stored.delete(path);
    }
    for (const path of [...this.storedDirs].sort((a, b) => b.length - a.length)) {
      if (dirs.has(path) || path === ROOT) continue;
      await this.removeEntry(path);
      this.storedDirs.delete(path);
    }
    for (const path of dirs) if (!this.storedDirs.has(path)) {
      await this.dirHandle(path, true);
      this.storedDirs.add(path);
    }
    for (const [path, signature] of files) {
      if (this.stored.get(path) === signature) continue;
      const node = this.vfs.lookup(path);
      if (node?.kind !== "file") continue;
      const handle = await this.writeFile(path, node.data, node.size);
      this.stored.set(path, signature);
      // What was written is its stored copy now: unchanged, it can be dropped and read again.
      if (handle) {
        node.source = storedSource(handle, { size: node.size, lastModified: node.mtime });
        this.vfs.touch(node);
      }
    }
    // Over the memory kept for stored files: the least recently used are dropped (read again
    // when next used).
    this.vfs.trim();
  }

  private async dirHandle(path: string, create: boolean): Promise<FileSystemDirectoryHandle | undefined> {
    let dir = this.root!;
    for (const part of path.slice(ROOT.length).split("/").filter(Boolean)) {
      try {
        dir = await dir.getDirectoryHandle(part, { create });
      } catch {
        return undefined;
      }
    }
    return dir;
  }

  /** A file's first `size` bytes, written in chunks (copied out of shared memory). */
  private async writeFile(path: string, data: Uint8Array, size: number): Promise<FileSystemFileHandle | undefined> {
    const cut = path.lastIndexOf("/");
    const dir = await this.dirHandle(path.slice(0, cut), true);
    if (!dir) return undefined;
    const handle = await dir.getFileHandle(path.slice(cut + 1), { create: true });
    const writable = await handle.createWritable();
    try {
      for (let at = 0; at < size; at += CHUNK) await writable.write(data.slice(at, Math.min(size, at + CHUNK)));
      await writable.close();
    } catch (error) {
      await writable.abort().catch(() => {});
      throw error;
    }
    return handle;
  }

  private async removeEntry(path: string): Promise<void> {
    const cut = path.lastIndexOf("/");
    const dir = await this.dirHandle(path.slice(0, cut), false);
    await dir?.removeEntry(path.slice(cut + 1), { recursive: true }).catch(() => {});
  }

  /** Forgets every stored file (the page's /data is left as it is, to be stored again or not). */
  /**
   * Forgets every stored file. Nothing is stored meanwhile (a pending flush is cancelled and the
   * one under way finishes first), and what is stored is listed before any of it is removed.
   */
  async clear(): Promise<void> {
    if (!this.root) return;
    clearTimeout(this.timer);
    this.dirtySince = undefined;
    this.paused = true;
    try {
      await this.flushing;
      const names: string[] = [];
      for await (const [name] of (this.root as unknown as AsyncIterable<[string, FileSystemHandle]>)) names.push(name);
      for (const name of names) await this.root.removeEntry(name, { recursive: true }).catch(() => {});
      this.stored.clear();
      this.storedDirs.clear();
    } finally {
      this.paused = false;
    }
  }
}

/** The browser's storage use and quota, in words ("142 MB of 60 GB"), or undefined. */
export async function storageUse(): Promise<string | undefined> {
  try {
    const { usage, quota } = await navigator.storage.estimate();
    if (usage === undefined || quota === undefined) return undefined;
    const size = (n: number) => n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`;
    return `${size(usage)} of ${size(quota)} used`;
  } catch {
    return undefined;
  }
}
