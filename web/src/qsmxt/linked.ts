/**
 * A real folder on the computer to work in (Chromium's File System Access API): picked once, its
 * files are read into /data/<folder>, and what changes there (a run's results, an edited file)
 * is written back to the folder, a few seconds after it changes. The folder's handle is kept in
 * IndexedDB, so after a reload it is one click ("Reconnect <folder>") to write to it again: the
 * browser asks for permission again on each visit, and only a click may ask.
 *
 * The smallest version that works: files are read into memory (like an upload), so a folder must
 * fit; deletions are not passed on either way (nothing on the computer is removed); a file
 * changed both on the computer and in the page is written from the page. On reconnect, files new
 * on the computer are read in.
 */
import type { DirNode, FileNode, Vfs } from "./vfs.ts";

const DB = "qsmxt-linked";
const STORE = "folders";
const DEBOUNCE_MS = 3000;
const MAX_WAIT_MS = 30000;

/** What was last written to (or read from) the folder: each file's size and contents hash. */
type Snapshot = Record<string, { size: number; hash: number; mtime?: number }>;

interface Saved {
  name: string;
  handle: FileSystemDirectoryHandle;
  snapshot: Snapshot;
}

export interface LinkedFolder {
  name: string;
  /** Whether the page may write to it now. */
  connected: boolean;
}

type PermissionHandle = FileSystemDirectoryHandle & {
  queryPermission(options: { mode: "readwrite" }): Promise<PermissionState>;
  requestPermission(options: { mode: "readwrite" }): Promise<PermissionState>;
};

export function linkingSupported(): boolean {
  return typeof window !== "undefined" && "showDirectoryPicker" in window;
}

/** A quick hash of a file's bytes (to tell a changed file from an unchanged one after a reload). */
export function hashBytes(bytes: Uint8Array): number {
  let h = 0x811c9dc5 ^ bytes.length;
  const words = Math.floor(bytes.length / 4);
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  for (let i = 0; i < words; i++) h = Math.imul(h ^ view.getUint32(i * 4, true), 0x01000193);
  for (let i = words * 4; i < bytes.length; i++) h = Math.imul(h ^ bytes[i], 0x01000193);
  return h >>> 0;
}

/** Each file's hash while it is unchanged (by its size and time), so a write-back hashes only what changed. */
const hashes = new WeakMap<FileNode, { size: number; mtime: number; hash: number }>();
function hashOf(node: FileNode): number {
  const known = hashes.get(node);
  if (known && known.size === node.size && known.mtime === node.mtime) return known.hash;
  const hash = hashBytes(node.data.subarray(0, node.size));
  hashes.set(node, { size: node.size, mtime: node.mtime, hash });
  return hash;
}

function db(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE, { keyPath: "name" });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function idb<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const database = await db();
  try {
    return await new Promise<T>((resolve, reject) => {
      const request = work(database.transaction(STORE, mode).objectStore(STORE));
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
  } finally {
    database.close();
  }
}

export class LinkedFolders {
  private readonly folders = new Map<string, Saved & { connected: boolean }>();
  private readonly dirty = new Set<string>();
  private timer: ReturnType<typeof setTimeout> | undefined;
  private dirtySince: number | undefined;
  private writing: Promise<void> = Promise.resolve();
  /** The folders changed (connected, linked, unlinked). */
  onChange: (() => void) | undefined;
  /** Progress and problems, for the user. */
  onNote: ((text: string, kind: "info" | "error") => void) | undefined;

  constructor(private readonly vfs: Vfs) {
    vfs.onChange((path) => {
      const name = path.match(/^\/data\/([^/]+)/)?.[1];
      if (!name || !this.folders.get(name)?.connected) return;
      this.dirty.add(name);
      this.soon();
    });
  }

  /** The folders linked before (from IndexedDB), each connected if the browser still allows it. */
  async load(): Promise<void> {
    if (!linkingSupported()) return;
    let saved: Saved[] = [];
    try {
      saved = await idb("readonly", (store) => store.getAll() as IDBRequest<Saved[]>);
    } catch {
      return;
    }
    for (const s of saved) {
      const state = await (s.handle as PermissionHandle).queryPermission({ mode: "readwrite" }).catch(() => "denied" as PermissionState);
      this.folders.set(s.name, { ...s, connected: state === "granted" && this.vfs.exists(`/data/${s.name}`) });
    }
    this.onChange?.();
  }

  list(): LinkedFolder[] {
    return [...this.folders.values()].map(({ name, connected }) => ({ name, connected }));
  }

  /** Picks a folder (a click must call this; `given`: one already picked) and reads it into /data/<folder>. */
  async pick(given?: FileSystemDirectoryHandle): Promise<string | undefined> {
    let handle: FileSystemDirectoryHandle;
    if (given) handle = given;
    else try {
      handle = await (window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> })
        .showDirectoryPicker({ id: "qsmxt-data", mode: "readwrite" });
    } catch {
      return undefined; // Cancelled.
    }
    const name = handle.name.replace(/[^\w.@+-]/g, "_") || "folder";
    if (this.vfs.exists(`/data/${name}`) && !this.folders.has(name)) {
      this.onNote?.(`/data/${name} already exists: rename it first, or pick another folder.`, "error");
      return undefined;
    }
    const saved = { name, handle, snapshot: {} as Snapshot, connected: true };
    this.folders.set(name, saved);
    await this.readIn(saved, false);
    await this.save(saved);
    this.onChange?.();
    return name;
  }

  /** Asks again for permission to write (a click must call this), then brings both sides up to date. */
  async reconnect(name: string): Promise<boolean> {
    const saved = this.folders.get(name);
    if (!saved) return false;
    const state = await (saved.handle as PermissionHandle).requestPermission({ mode: "readwrite" }).catch(() => "denied" as PermissionState);
    if (state !== "granted") {
      this.onNote?.(`The browser did not allow writing to ${name}.`, "error");
      return false;
    }
    saved.connected = true;
    // New files on the computer come in; what changed in the page goes out.
    await this.readIn(saved, true);
    this.dirty.add(name);
    await this.writeBack();
    this.onChange?.();
    return true;
  }

  /** Stops writing to every folder (/data was cleared): reconnecting reads them in again. */
  disconnectAll(): void {
    for (const saved of this.folders.values()) saved.connected = false;
    this.dirty.clear();
    this.onChange?.();
  }

  /** Forgets a folder (its files stay in /data and on the computer). */
  async unlink(name: string): Promise<void> {
    this.folders.delete(name);
    await idb("readwrite", (store) => store.delete(name)).catch(() => undefined);
    this.onChange?.();
  }

  /** Writes changes now (the end of a run), not after the usual wait. */
  flush(): Promise<void> {
    clearTimeout(this.timer);
    this.dirtySince = undefined;
    return this.writeBack();
  }

  private soon(): void {
    clearTimeout(this.timer);
    const now = performance.now();
    this.dirtySince ??= now;
    const wait = Math.max(0, Math.min(DEBOUNCE_MS, this.dirtySince + MAX_WAIT_MS - now));
    this.timer = setTimeout(() => void this.flush(), wait);
  }

  /** Reads the folder into /data/<name>: everything, or (`onlyNew`) the files the page does not have. */
  private async readIn(saved: Saved, onlyNew: boolean): Promise<void> {
    const root = `/data/${saved.name}`;
    let files = 0;
    let bytes = 0;
    const walk = async (dir: FileSystemDirectoryHandle, path: string) => {
      this.vfs.mkdirp(path);
      for await (const [name, handle] of (dir as unknown as AsyncIterable<[string, FileSystemHandle]>)) {
        const child = `${path}/${name}`;
        if (handle.kind === "directory") {
          await walk(handle as FileSystemDirectoryHandle, child);
          continue;
        }
        if (onlyNew && this.vfs.exists(child)) continue;
        const fileHandle = handle as FileSystemFileHandle;
        const file = await fileHandle.getFile();
        // Listed now, read when first used (small files at once): the folder's own copy is where
        // its bytes come from.
        const source = { size: file.size, mtime: file.lastModified, read: async () => new Uint8Array(await (await fileHandle.getFile()).arrayBuffer()) };
        if (file.size <= 1 << 20) {
          await this.vfs.ensure(this.vfs.addStored(child, source));
        } else {
          this.vfs.addStored(child, source, new Uint8Array(await file.slice(0, 4096).arrayBuffer()));
        }
        // As read in: its size and time (its hash is taken only if it is written back).
        saved.snapshot[child.slice(root.length + 1)] = { size: file.size, hash: -1, mtime: file.lastModified };
        files++;
        bytes += file.size;
        if (files % 50 === 0) this.onNote?.(`Reading ${saved.name}… ${files} files`, "info");
      }
    };
    try {
      await walk(saved.handle, root);
    } catch (error) {
      this.onNote?.(`Reading ${saved.name} stopped: ${error instanceof Error ? error.message : String(error)}`, "error");
    }
    // What was read is not a change to write back.
    this.dirty.delete(saved.name);
    if (files || !onlyNew) this.onNote?.(`Read ${files} file${files === 1 ? "" : "s"} (${(bytes / 1e6).toFixed(1)} MB) from ${saved.name}${onlyNew ? " (new on the computer)" : ""}.`, "info");
  }

  /** Writes each dirty folder's changed files to the computer. */
  private writeBack(): Promise<void> {
    this.writing = this.writing.then(async () => {
      for (const name of [...this.dirty]) {
        this.dirty.delete(name);
        const saved = this.folders.get(name);
        if (!saved?.connected) continue;
        try {
          const written = await this.writeFolder(saved);
          if (written) await this.save(saved);
        } catch (error) {
          saved.connected = false;
          this.onChange?.();
          this.onNote?.(`Could not write to ${name} on this computer (${error instanceof Error ? error.message : String(error)}): reconnect it to try again.`, "error");
        }
      }
    });
    return this.writing;
  }

  private async writeFolder(saved: Saved): Promise<number> {
    const root = `/data/${saved.name}`;
    const top = this.vfs.lookup(root);
    if (top?.kind !== "dir") return 0;
    let written = 0;
    const walk = async (node: DirNode, dir: FileSystemDirectoryHandle, relative: string) => {
      for (const [name, child] of node.children) {
        const rel = relative ? `${relative}/${name}` : name;
        if (child.kind === "dir") {
          await walk(child, await dir.getDirectoryHandle(name, { create: true }), rel);
          continue;
        }
        // As it came from the folder (read or not since): nothing to write.
        const before = saved.snapshot[rel];
        if (before?.mtime !== undefined && before.mtime === child.mtime && before.size === child.size) continue;
        // Not in memory: not changed here since it was stored (a change reads it first).
        if (child.loaded === false) continue;
        const data = child.data.subarray(0, child.size);
        const known = saved.snapshot[rel];
        const hash = hashOf(child);
        if (known && known.size === child.size && known.hash === hash) continue;
        const writable = await (await dir.getFileHandle(name, { create: true })).createWritable();
        await writable.write(data as Uint8Array<ArrayBuffer>);
        await writable.close();
        saved.snapshot[rel] = { size: child.size, hash };
        written++;
      }
    };
    await walk(top, saved.handle, "");
    return written;
  }

  private async save(saved: Saved): Promise<void> {
    const { name, handle, snapshot } = saved;
    await idb("readwrite", (store) => store.put({ name, handle, snapshot })).catch(() => undefined);
  }
}
