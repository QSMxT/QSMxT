/**
 * The file system QSMxT runs on: a tree on the page's main thread. The WASI host (process.ts)
 * serves the wasm threads' file calls from it, and the page's explorer, viewers, uploads and
 * downloads use it directly, so both always see the same files.
 *
 * A file can be stored elsewhere and not yet in memory (`source`, `loaded: false`): the files
 * kept in the browser and those of a folder on this computer are listed at once and read when
 * first used ([`Vfs.load`]; a synchronous `readFile` of one not read yet is an error). Files read
 * that way, and unchanged since, are dropped from memory again, least recently used first, to
 * keep about [`Vfs.limitBytes`] in memory.
 */

export interface FileNode {
  kind: "file";
  ino: number;
  /** Bytes `0..size` are the file; the rest is room to grow. */
  data: Uint8Array;
  size: number;
  mtime: number;
  /** Where the file's bytes can be read again (its stored copy), with the size and time it had. */
  source?: { read(): Promise<Uint8Array>; size: number; mtime: number };
  /** False while its bytes are only in `source`. */
  loaded?: boolean;
  /** Its first bytes, while it is not loaded (what recognises a DICOM file). */
  head?: Uint8Array;
}

export interface DirNode {
  kind: "dir";
  ino: number;
  children: Map<string, VNode>;
  mtime: number;
}

export type VNode = FileNode | DirNode;

export class VfsError extends Error {
  constructor(readonly code: "ENOENT" | "EEXIST" | "ENOTDIR" | "EISDIR" | "ENOTEMPTY" | "EINVAL" | "EAGAIN", message: string) {
    super(message);
  }
}

let nextIno = 1;

export function newFile(bytes: Uint8Array = new Uint8Array(0)): FileNode {
  return { kind: "file", ino: nextIno++, data: bytes, size: bytes.length, mtime: Date.now() };
}

export function newDir(): DirNode {
  return { kind: "dir", ino: nextIno++, children: new Map(), mtime: Date.now() };
}

/** `path`'s components, with `.` dropped and `..` applied. */
export function splitPath(path: string): string[] {
  const parts: string[] = [];
  for (const part of path.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") parts.pop();
    else parts.push(part);
  }
  return parts;
}

/** `path` made absolute against `cwd`, normalised. */
export function resolvePath(cwd: string, path: string): string {
  return `/${splitPath(path.startsWith("/") ? path : `${cwd}/${path}`).join("/")}`;
}

/** Whether `file`'s bytes are in memory. */
export function isLoaded(file: FileNode): boolean {
  return file.loaded !== false;
}

/** Whether `file` is as its stored copy is (so its bytes can be dropped and read again). */
function clean(file: FileNode): boolean {
  return !!file.source && file.source.size === file.size && file.source.mtime === file.mtime;
}

const EMPTY = new Uint8Array(0);
/** Files smaller than this are never dropped from memory. */
const KEEP_SMALL = 1 << 20;

/** Makes room for `size` bytes in `file`, keeping its contents. */
export function reserve(file: FileNode, size: number): void {
  if (size <= file.data.length) return;
  const grown = new Uint8Array(Math.max(size, Math.min(file.data.length * 2, file.data.length + 256 * 1024 * 1024), 4096));
  grown.set(file.data.subarray(0, file.size));
  file.data = grown;
}

export class Vfs {
  readonly root: DirNode = newDir();
  private listeners = new Set<(path: string) => void>();
  /** About how many bytes of files read from their stored copies stay in memory. */
  limitBytes = 1.5e9;
  /** Files read from a stored copy, least recently used first, with their sizes. */
  private resident = new Map<FileNode, number>();
  private residentBytes = 0;
  private loading = new WeakMap<FileNode, Promise<FileNode>>();
  /** Loads from stored copies so far, and their bytes and time; `again`: files read a second time
   * (dropped meanwhile), for measuring. */
  readonly loads = { files: 0, bytes: 0, ms: 0, again: 0 };
  private everLoaded = new WeakSet<FileNode>();
  /** Runs going now ([`hold`]): what they read stays in memory until they end. */
  private holds = 0;

  /**
   * While a run goes, the files it has read stay in memory (up to twice the usual amount), so a
   * file it reads again is not read from storage again; `release` when it ends.
   */
  hold(): () => void {
    this.holds++;
    let released = false;
    return () => {
      if (released) return;
      released = true;
      this.holds--;
      this.trim();
    };
  }

  /** `file`'s bytes in memory: read from its stored copy if they are not. */
  ensure(file: FileNode): Promise<FileNode> {
    if (isLoaded(file)) {
      this.touch(file);
      return Promise.resolve(file);
    }
    const pending = this.loading.get(file);
    if (pending) return pending;
    const started = performance.now();
    const load = file.source!.read().then((bytes) => {
      this.loading.delete(file);
      if (isLoaded(file)) return file;
      file.data = bytes;
      file.loaded = true;
      file.head = undefined;
      this.loads.files++;
      if (this.everLoaded.has(file)) this.loads.again++;
      this.everLoaded.add(file);
      this.loads.bytes += bytes.length;
      this.loads.ms += performance.now() - started;
      this.touch(file);
      this.trim();
      return file;
    }, (error) => {
      this.loading.delete(file);
      throw error;
    });
    this.loading.set(file, load);
    return load;
  }

  /** The file at `path`, its bytes read first if they are not in memory (a view, as `readFile`'s). */
  /**
   * Lists folder `path` (`deep`: and the folders under it) when it has not been yet (natively, folders of
   * a run's intermediate files are listed only when opened: native.ts). Undefined here: every
   * folder is whole.
   */
  lazy: ((path: string, deep?: boolean) => Promise<void>) | undefined;

  async load(path: string): Promise<Uint8Array> {
    // A file in a folder not listed yet: listed first.
    if (this.lazy && !this.exists(path)) await this.lazy(path);
    const node = this.stat(path);
    if (node.kind !== "file") throw new VfsError("EISDIR", `${path}: is a directory`);
    await this.ensure(node);
    return node.data.subarray(0, node.size);
  }

  /** Every file under `path`, read into memory (before handing them all to something whole). */
  async loadAll(path: string): Promise<void> {
    for (const [, node] of this.walk(path)) if (!isLoaded(node)) await this.ensure(node);
  }

  /** `file` was used: it is the last to be dropped. */
  touch(file: FileNode): void {
    if (!file.source) return;
    const before = this.resident.get(file);
    if (before !== undefined) {
      this.resident.delete(file);
      this.residentBytes -= before;
    }
    this.resident.set(file, file.data.length);
    this.residentBytes += file.data.length;
  }

  /** Drops the least recently used unchanged files' bytes until about `limitBytes` are kept. */
  trim(): void {
    const limit = this.holds ? 2 * this.limitBytes : this.limitBytes;
    for (const [file, bytes] of this.resident) {
      if (this.residentBytes <= limit) break;
      this.resident.delete(file);
      this.residentBytes -= bytes;
      // Small files stay: they are read at once on restore, and read synchronously (sidecars,
      // records) by the page.
      if (!clean(file) || !isLoaded(file) || file.size < KEEP_SMALL) continue;
      file.data = EMPTY;
      file.loaded = false;
    }
  }

  /** A file stored elsewhere, listed now and read when first used. */
  addStored(path: string, source: NonNullable<FileNode["source"]>, head?: Uint8Array): FileNode {
    const parts = splitPath(path);
    const name = parts.pop()!;
    const dir = this.mkdirp(parts.join("/"));
    const node: FileNode = { ...newFile(), size: source.size, mtime: source.mtime, source, loaded: false, head };
    dir.children.set(name, node);
    dir.mtime = Date.now();
    this.changed(path);
    return node;
  }

  /** Called (with the changed path) after anything changes. */
  onChange(listener: (path: string) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  changed(path: string): void {
    for (const listener of this.listeners) listener(path);
  }

  lookup(path: string, from: DirNode = this.root): VNode | undefined {
    let node: VNode = from;
    for (const part of splitPath(path)) {
      if (node.kind !== "dir") return undefined;
      const child = node.children.get(part);
      if (!child) return undefined;
      node = child;
    }
    return node;
  }

  /** The directory that holds `path` and the last component's name. */
  parentOf(path: string, from: DirNode = this.root): [DirNode, string] {
    const parts = splitPath(path);
    const name = parts.pop();
    if (name === undefined) throw new VfsError("EINVAL", `${path}: no name`);
    const parent = this.lookup(parts.join("/"), from);
    if (!parent) throw new VfsError("ENOENT", `${path}: no such directory`);
    if (parent.kind !== "dir") throw new VfsError("ENOTDIR", `${path}: not a directory`);
    return [parent, name];
  }

  exists(path: string): boolean {
    return this.lookup(path) !== undefined;
  }

  stat(path: string): VNode {
    const node = this.lookup(path);
    if (!node) throw new VfsError("ENOENT", `${path}: no such file or directory`);
    return node;
  }

  mkdirp(path: string): DirNode {
    let node: DirNode = this.root;
    for (const part of splitPath(path)) {
      let child = node.children.get(part);
      if (!child) {
        child = newDir();
        node.children.set(part, child);
        node.mtime = Date.now();
      }
      if (child.kind !== "dir") throw new VfsError("ENOTDIR", `${path}: not a directory`);
      node = child;
    }
    this.changed(path);
    return node;
  }

  /** Creates or replaces a file, and the folders it is in. Keeps `bytes` without copying. */
  writeFile(path: string, bytes: Uint8Array): void {
    const parts = splitPath(path);
    const name = parts.pop()!;
    const dir = this.mkdirp(parts.join("/"));
    const existing = dir.children.get(name);
    if (existing?.kind === "dir") throw new VfsError("EISDIR", `${path}: is a directory`);
    if (existing) {
      existing.data = bytes;
      existing.size = bytes.length;
      existing.mtime = Date.now();
      existing.loaded = true;
      existing.head = undefined;
    } else {
      dir.children.set(name, newFile(bytes));
      dir.mtime = Date.now();
    }
    this.changed(path);
  }

  /**
   * A file's bytes (a view: copy it before keeping it past the next write). One not read from its
   * stored copy yet is an error: [`load`] it first.
   */
  readFile(path: string): Uint8Array {
    const node = this.stat(path);
    if (node.kind !== "file") throw new VfsError("EISDIR", `${path}: is a directory`);
    if (!isLoaded(node)) throw new VfsError("EAGAIN", `${path}: not read yet (load it first)`);
    this.touch(node);
    return node.data.subarray(0, node.size);
  }

  list(path: string): [string, VNode][] {
    const node = this.stat(path);
    if (node.kind !== "dir") throw new VfsError("ENOTDIR", `${path}: not a directory`);
    return [...node.children];
  }

  remove(path: string): void {
    const [parent, name] = this.parentOf(path);
    if (!parent.children.delete(name)) throw new VfsError("ENOENT", `${path}: no such file or directory`);
    parent.mtime = Date.now();
    this.changed(path);
  }

  rename(from: string, to: string): void {
    // Into itself (`mv a a/b`) the folder would be cut off from the tree and lost.
    const [a, b] = [resolvePath("/", from), resolvePath("/", to)];
    if (b === a || b.startsWith(`${a}/`)) throw new VfsError("EINVAL", `${to}: cannot move ${from} into itself`);
    const [source, name] = this.parentOf(from);
    const node = source.children.get(name);
    if (!node) throw new VfsError("ENOENT", `${from}: no such file or directory`);
    const [target, newName] = this.parentOf(to);
    const existing = target.children.get(newName);
    if (existing?.kind === "dir" && existing.children.size) throw new VfsError("ENOTEMPTY", `${to}: directory not empty`);
    source.children.delete(name);
    target.children.set(newName, node);
    source.mtime = target.mtime = Date.now();
    this.changed(to);
  }

  /** Every file under `path` (absolute paths), depth first. */
  *walk(path = "/"): Generator<[string, FileNode]> {
    const node = this.lookup(path);
    if (!node) return;
    if (node.kind === "file") {
      yield [path, node];
      return;
    }
    for (const name of node.children.keys()) yield* this.walk(`${path === "/" ? "" : path}/${name}`);
  }
}
