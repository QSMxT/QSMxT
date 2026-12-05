/**
 * The DICOM files under a conversion's source folders, read only as far as dicompare needs: their
 * headers (dicompare reads with `stop_before_pixels`). Each file is cut before its Pixel Data.
 * Natively (`qsmxt web`) the headers come from the server with ranged reads, so a session's
 * pixels never cross the network; in the browser the bytes are the Vfs's.
 */
import type { FileNode, Vfs } from "../vfs.ts";

/** How much of a file is read first natively: a classic DICOM's header fits, with room. */
const HEAD_BYTES = 256 * 1024;
/** Native reads going at once. */
const PARALLEL = 8;
/** Files never taken for DICOM (by extension), and DICOMDIR (an index, not an image). */
const NOT_DICOM = /\.(json|txt|md|nii|gz|zip|tar|xml|pdf|jpe?g|png|csv|tsv|bval|bvec|html?)$/i;

export interface HeaderFile {
  /** Its path under the source folder (dicompare's file name). */
  name: string;
  bytes: Uint8Array;
}

/** Whether these bytes start like a DICOM file (Part 10: the preamble and "DICM"). */
function isDicom(bytes: Uint8Array | undefined): boolean | undefined {
  if (!bytes || bytes.length < 132) return undefined;
  return bytes[128] === 0x44 && bytes[129] === 0x49 && bytes[130] === 0x43 && bytes[131] === 0x4d;
}

/**
 * Where the top-level Pixel Data element (7FE0,0010) starts in `head` (the first bytes of a file of
 * `size` bytes), or undefined when it is not there. An occurrence counts only when its length runs
 * to the end of the file (or is undefined: encapsulated), so bytes that merely look like the tag
 * inside a private header are passed over. Explicit and implicit little-endian VR both.
 */
export function pixelDataAt(head: Uint8Array, size: number): number | undefined {
  const view = new DataView(head.buffer, head.byteOffset, head.byteLength);
  for (let o = 132; o + 12 <= head.length; o++) {
    if (head[o] !== 0xe0 || head[o + 1] !== 0x7f || head[o + 2] !== 0x10 || head[o + 3] !== 0x00) continue;
    const vr = String.fromCharCode(head[o + 4], head[o + 5]);
    const explicit = /^(OB|OW|OD|OF|OL|OV|UN)$/.test(vr);
    const length = explicit ? view.getUint32(o + 8, true) : view.getUint32(o + 4, true);
    const end = o + (explicit ? 12 : 8) + length;
    if (length === 0xffffffff || (end <= size && end >= size - 4096)) return o;
  }
  return undefined;
}

/** The header of a file's bytes: up to its Pixel Data (all of it when that is not found). */
function cut(bytes: Uint8Array, size: number): Uint8Array | undefined {
  const at = pixelDataAt(bytes, size);
  if (at !== undefined) return bytes.slice(0, at);
  return bytes.length >= size ? bytes.slice() : undefined;
}

/** A file's first `HEAD_BYTES` from the server, and its size (ranged GET /api/file). */
async function readHead(path: string): Promise<{ bytes: Uint8Array; size: number }> {
  const r = await fetch(`api/file?path=${encodeURIComponent(path)}`, { cache: "no-store", headers: { Range: `bytes=0-${HEAD_BYTES - 1}` } });
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  const bytes = new Uint8Array(await r.arrayBuffer());
  const total = /\/(\d+)$/.exec(r.headers.get("Content-Range") ?? "")?.[1];
  return { bytes, size: total ? Number(total) : bytes.length };
}

async function readAll(path: string): Promise<Uint8Array> {
  const r = await fetch(`api/file?path=${encodeURIComponent(path)}`, { cache: "no-store" });
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return new Uint8Array(await r.arrayBuffer());
}

/** The candidate DICOM files under `dirs` (page paths), each with the folder it is under. */
export function dicomFilesUnder(vfs: Vfs, dirs: string[]): { path: string; name: string; node: FileNode }[] {
  const out: { path: string; name: string; node: FileNode }[] = [];
  for (const dir of dirs) {
    const parent = dir.replace(/\/[^/]+$/, "");
    for (const [path, node] of vfs.walk(dir)) {
      const base = path.split("/").pop() ?? "";
      if (base.startsWith(".") || base.toUpperCase() === "DICOMDIR" || NOT_DICOM.test(base)) continue;
      const known = isDicom(node.loaded === false ? node.head : node.data.subarray(0, Math.min(node.size, 132)));
      if (known === false) continue;
      out.push({ path, name: path.slice(parent.length + 1), node });
    }
  }
  return out.sort((a, b) => a.path.localeCompare(b.path));
}

/**
 * The headers of the DICOM files under `dirs`. `native`: read from the server, ranged. Files that
 * turn out not to be DICOM are left out.
 */
export async function readHeaders(vfs: Vfs, dirs: string[], native: boolean, progress: (done: number, total: number) => void): Promise<HeaderFile[]> {
  // Natively a folder may not be listed yet (folders are listed lazily).
  for (const dir of dirs) await vfs.lazy?.(dir, true);
  const files = dicomFilesUnder(vfs, dirs);
  const out: (HeaderFile | undefined)[] = new Array(files.length);
  let next = 0;
  let done = 0;
  const one = async (i: number) => {
    const { path, name, node } = files[i];
    let bytes: Uint8Array | undefined;
    if (native && node.loaded === false) {
      const head = await readHead(path);
      bytes = isDicom(head.bytes) ? cut(head.bytes, head.size) ?? cut(await readAll(path), head.size) : undefined;
    } else {
      const all = await vfs.load(path);
      bytes = isDicom(all) ? cut(all, all.length) : undefined;
    }
    if (bytes) out[i] = { name, bytes };
    progress(++done, files.length);
  };
  const worker = async () => {
    while (next < files.length) await one(next++);
  };
  await Promise.all(Array.from({ length: native ? PARALLEL : 1 }, worker));
  return out.filter((f): f is HeaderFile => !!f);
}
