/**
 * Downloading results as a zip, one path for all of them (a run's, a dataset's): where the browser
 * can write a file it saves (Chrome, Edge: showSaveFilePicker), the zip is streamed to it a piece
 * at a time and never held whole in memory; elsewhere it is made in memory, and a large one
 * (over about 1 GB) is offered as one zip per subject instead.
 */
import { askChoice } from "../app/ui.ts";
import { formatSize } from "../app/files.ts";
import { zip, Zip, ZipDeflate, ZipPassThrough, type Zippable } from "fflate";
import type { Vfs } from "./vfs.ts";

export interface DownloadHost {
  vfs: Vfs;
  note(text: string, kind?: "info" | "error"): void;
}

/** A file to put in the zip: where it is, and its name in the zip. */
export interface ZipItem {
  path: string;
  name: string;
}

/** Above this, without a file to stream to, one zip per subject is offered. */
const SPLIT_ABOVE = 1e9;
/** Pieces pushed to the zip, so a large image is never copied whole. */
const PIECE = 4 << 20;

const stored = (path: string, size: number) => /\.(gz|png|zip|nii)$/i.test(path) || size > 8 << 20;

/** A file's bytes, read first where it is kept in the browser and not read yet. */
async function bytesOf(vfs: Vfs, path: string): Promise<Uint8Array | undefined> {
  const node = vfs.lookup(path);
  if (node?.kind !== "file") return undefined;
  await vfs.ensure(node);
  return node.data.subarray(0, node.size);
}

/** A file's size, without reading it. */
function sizeOf(vfs: Vfs, path: string): number | undefined {
  const node = vfs.lookup(path);
  return node?.kind === "file" ? node.size : undefined;
}

/** Downloads `items` as `<name>.zip`. */
export async function downloadZip(host: DownloadHost, items: ZipItem[], name: string, note = ""): Promise<void> {
  const present = items.filter((i) => sizeOf(host.vfs, i.path) !== undefined);
  if (!present.length) return host.note("Nothing to download there yet.", "info");
  const total = present.reduce((n, i) => n + sizeOf(host.vfs, i.path)!, 0);
  const picker = (window as unknown as { showSaveFilePicker?: (o: object) => Promise<FileSystemFileHandle> }).showSaveFilePicker;
  if (picker) {
    let handle: FileSystemFileHandle;
    try {
      handle = await picker({ suggestedName: `${name}.zip`, types: [{ description: "Zip archive", accept: { "application/zip": [".zip"] } }] });
    } catch {
      return; // Cancelled.
    }
    host.note(`Saving ${name}.zip: ${present.length} files, ${formatSize(total)}${note}…`, "info");
    try {
      await streamZip(host.vfs, present, await handle.createWritable());
      host.note(`Saved ${name}.zip (${present.length} files).`, "info");
    } catch (error) {
      host.note(`Could not save the zip: ${error instanceof Error ? error.message : String(error)}`, "error");
    }
    return;
  }
  if (total > SPLIT_ABOVE) {
    const bySubject = new Map<string, ZipItem[]>();
    for (const i of present) {
      const sub = i.path.match(/\/(sub-[^/_]+)/)?.[1] ?? "other";
      bySubject.set(sub, [...(bySubject.get(sub) ?? []), i]);
    }
    if (bySubject.size > 1) {
      const choice = await askChoice(`These results are ${formatSize(total)}: this browser makes a zip in memory. Download one zip per subject (${bySubject.size} zips) instead?`,
        [{ label: "One zip", value: "one" as const }, { label: `${bySubject.size} zips`, value: "split" as const }]);
      if (!choice) return;
      if (choice === "split") {
        for (const [sub, list] of bySubject) await memoryZip(host, list, `${name}-${sub}`);
        return;
      }
    }
  }
  host.note(`Preparing ${present.length} files${note}…`, "info");
  await memoryZip(host, present, name);
}

/** The zip streamed to `out`, file by file, piece by piece. */
async function streamZip(vfs: Vfs, items: ZipItem[], out: FileSystemWritableFileStream): Promise<void> {
  let writing: Promise<void> = Promise.resolve();
  let failed: unknown;
  let finished!: () => void;
  const done = new Promise<void>((resolve) => { finished = resolve; });
  const zipper = new Zip((error, chunk, final) => {
    if (error) failed = error;
    writing = writing.then(() => out.write(chunk as Uint8Array<ArrayBuffer>)).catch((e) => { failed = e; });
    if (final) void writing.then(finished);
  });
  for (const item of items) {
    const data = await bytesOf(vfs, item.path);
    if (!data) continue;
    const entry = stored(item.path, data.length) ? new ZipPassThrough(item.name) : new ZipDeflate(item.name, { level: 6 });
    zipper.add(entry);
    if (!data.length) entry.push(new Uint8Array(0), true);
    for (let at = 0; at < data.length; at += PIECE) {
      entry.push(data.subarray(at, at + PIECE), at + PIECE >= data.length);
      // Let the writes drain between pieces (the zip never queues much of a file).
      await writing;
      if (failed) throw failed;
    }
  }
  zipper.end();
  await done;
  if (failed) throw failed;
  await out.close();
}

/** The zip made in memory (fflate's workers) and handed to the browser as a download. */
async function memoryZip(host: DownloadHost, items: ZipItem[], name: string): Promise<void> {
  const files: Zippable = {};
  for (const i of items) {
    const data = await bytesOf(host.vfs, i.path);
    if (data) files[i.name] = [data, { level: stored(i.path, data.length) ? 0 : 6 }];
  }
  return new Promise((resolve) => {
    zip(files, (error, data) => {
      if (error) {
        host.note(`Could not make the zip: ${error.message}`, "error");
        return resolve();
      }
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([data as Uint8Array<ArrayBuffer>], { type: "application/zip" }));
      link.download = `${name}.zip`;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30_000);
      host.note(`Downloading ${name}.zip (${Object.keys(files).length} files, ${formatSize(data.length)})`, "info");
      resolve();
    });
  });
}
