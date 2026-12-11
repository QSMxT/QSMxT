/**
 * What the files at /data are: DICOM folders, BIDS datasets, QSMxT results and the roles of
 * NIfTI files. The page only recognises them; what they hold and what QSMxT can do with them
 * comes from QSMxT itself (`qsmxt validate --json`, `qsmxt dicom-convert --dry-run --json`), run
 * in the background, out of sight of the terminal.
 */
import type { Conversions } from "./wiring/convert.ts";
import { RESULTS_DIR } from "./datamodel.ts";
import type { DirNode, FileNode, Vfs } from "./vfs.ts";

/** `qsmxt validate --json`. */
export interface ValidateReport {
  bids_dir: string;
  qsm_ready: boolean;
  subjects: string[];
  sessions: string[];
  runs: {
    key: string;
    echoes: number;
    echo_times_s: number[];
    dims: number[];
    voxel_size_mm: number[] | null;
    field_strength_t: number;
    magnitude: boolean;
    capabilities: Record<string, { ok: boolean; how?: string; reason?: string } | undefined>;
    pipelines: { id: string; name: string; ok: boolean; reason?: string }[];
    /** What stops or limits this run, in words. */
    problems?: string[];
    /** Its sidecar's protocol and scanner, and its B0 direction (`dataset.inspect`). */
    protocol?: string | null;
    scanner?: string | null;
    b0_direction?: number[];
    /** Its images by echo (page paths); uncombined coils: `phase`/`magnitude` the first coil's, `coils` every coil's. */
    images?: { phase: string[]; magnitude: string[]; coils?: { coil: number; phase: string[]; magnitude: string[] }[] };
  }[];
  problems: string[];
}

/** `qsmxt dicom-convert --dry-run --json`. */
export interface DicomReport {
  series: {
    acquisition: string;
    description: string;
    type: string;
    echoes: number;
    echo_times_ms: number[];
    field_strength_t: number | null;
    manufacturer: string;
    subjects: number;
    images: number;
    bids_name: string | null;
    /** Whether `qsmxt run` reconstructs QSM from it (absent from older versions). */
    qsm?: boolean;
  }[];
  warnings: string[];
  notes?: string[];
}

/** Where a guess in `qsmxt nifti-convert --dry-run --json` came from. */
export interface Source {
  from: string;
  confidence: "high" | "medium" | "low";
}

export interface MappedFile {
  path: string;
  volume?: number;
  role: "magnitude" | "phase" | "other";
  sub: string;
  ses: string | null;
  acq: string | null;
  run: string | null;
  echo: number | null;
  echo_time_ms: number | null;
  field_strength_t: number | null;
  b0_dir: number[] | null;
  part: string | null;
  target: string | null;
  sidecar?: string;
  dims?: number[];
  value_range?: [number, number];
  phase_units?: "radians" | "radians-positive" | "scaled";
  sources: Record<string, Source>;
}

export interface Issue {
  what: string;
  message: string;
  files: number[];
}

/** `qsmxt nifti-convert … --dry-run --json`: the mapping, and what is missing or uncertain. */
export interface NiftiReport {
  bids_dir: string;
  field_strength_t: number | null;
  b0_dir: number[] | null;
  files: MappedFile[];
  sources: Record<string, Source>;
  ready: boolean;
  missing: Issue[];
  problems: Issue[];
  ambiguous: Issue[];
}

/** "5 mag + 5 phase", from a proposal. */
export function niftiCounts(report: NiftiReport | undefined): { mag: number; phase: number; text: string } {
  const mag = report?.files.filter((f) => f.role === "magnitude").length ?? 0;
  const phase = report?.files.filter((f) => f.role === "phase").length ?? 0;
  return { mag, phase, text: `${mag} mag + ${phase} phase` };
}

/** The NIfTI images directly in `dir`. */
export function looseNifti(dir: DirNode, path: string): string[] {
  return [...dir.children].filter(([name, node]) => node.kind === "file" && /\.nii(\.gz)?$/i.test(name)).map(([name]) => `${path}/${name}`).sort();
}

/**
 * A folder of one subject per subfolder: no images of its own, two or more subfolders, each with
 * NIfTI images and no folders of its own. Their images, together (nifti-convert takes the folder
 * names as the subjects), or undefined when it is not such a folder.
 */
export function subjectFolders(dir: DirNode, path: string): string[] | undefined {
  if (looseNifti(dir, path).length) return undefined;
  const subdirs = [...dir.children].filter(([, n]) => n.kind === "dir") as [string, DirNode][];
  if (subdirs.length < 2) return undefined;
  const images: string[] = [];
  for (const [name, sub] of subdirs) {
    const own = looseNifti(sub, `${path}/${name}`);
    if (!own.length || [...sub.children.values()].some((n) => n.kind === "dir")) return undefined;
    images.push(...own);
  }
  return images.sort();
}

/** The loose NIfTI images a folder stands for: its own, or its subject subfolders' ([`subjectFolders`]). */
export function niftiOf(vfs: Vfs, path: string): string[] {
  const dir = vfs.lookup(path);
  if (dir?.kind !== "dir") return [];
  return subjectFolders(dir, path) ?? looseNifti(dir, path);
}

/** `arriving`: files are still being written there; it is looked at once they settle. */
export type Status = "arriving" | "checking" | "done" | "failed";

export type Found =
  | { kind: "bids"; path: string; status: Status; report?: ValidateReport; error?: string; changed: number }
  | { kind: "dicom"; path: string; status: Status; report?: DicomReport; error?: string; changed: number; files: number }
  | { kind: "results"; path: string; changed: number }
  | { kind: "nifti"; path: string; status: Status; report?: NiftiReport; error?: string; changed: number; files: number };

/** Something writing under /data (a download, an upload, a command), until `done`. */
export interface Activity {
  /** What it is doing now, for the badges ("Downloading example data… 3/20 files"). */
  update(label: string): void;
  /** How far it has got: `done` of `total` files, `bytes` so far. */
  progress(done: number, total: number, bytes?: number): void;
  done(): void;
  /** It failed: its card says why and offers `retry`. */
  fail(error: string, retry?: () => void): void;
}

/** Where an activity writes, so it is shown as a card from the start (the Welcome tab's "Your data"). */
export interface Target {
  path: string;
  /** What the card calls it ("BIDS dataset", "Upload"). */
  kind: string;
}

/** An activity with a target, as its card shows it, until what it wrote has been looked at. */
export interface Pending {
  id: number;
  path: string;
  kind: string;
  label: string;
  done: number;
  total: number;
  bytes: number;
  /** The writing is over; QSMxT has not looked at the result yet. */
  finished: boolean;
  /** /data has been scanned since it finished (so a folder with nothing to recognise can go). */
  scanned?: boolean;
  error?: string;
  retry?: () => void;
}

/** How long /data must be free of writes before what changed is looked at. */
const QUIET_MS = 400;

export interface QuietResult {
  code: number;
  stdout: string;
  stderr: string;
}

/** Runs `qsmxt` with `args` out of sight. */
export type Quiet = (args: string[]) => Promise<QuietResult>;

function isDicom(node: FileNode): boolean {
  // A file not read yet: its first bytes, kept for this.
  const d = node.loaded === false ? node.head ?? new Uint8Array(0) : node.data;
  return node.size > 132 && d[128] === 0x44 && d[129] === 0x49 && d[130] === 0x43 && d[131] === 0x4d;
}

interface Summary {
  files: number;
  bytes: number;
  newest: number;
  dicom: number;
}

/** Everything under `dir`, except a BIDS dataset's derivatives (QSMxT's own output). */
function summarise(dir: DirNode, skipDerivatives: boolean): Summary {
  const out: Summary = { files: 0, bytes: 0, newest: dir.mtime, dicom: 0 };
  for (const [name, node] of dir.children) {
    if (node.kind === "file") {
      out.files++;
      out.bytes += node.size;
      out.newest = Math.max(out.newest, node.mtime);
      if (isDicom(node)) out.dicom++;
    } else if (!(skipDerivatives && name === "derivatives")) {
      const inner = summarise(node, false);
      out.files += inner.files;
      out.bytes += inner.bytes;
      out.newest = Math.max(out.newest, inner.newest);
      out.dicom += inner.dicom;
    }
  }
  return out;
}

/** Plain words for a DICOM folder's main acquisition: "5-echo GRE at 3 T". */
export function dicomSummary(report: DicomReport | undefined): string | undefined {
  if (!report?.series.length) return undefined;
  // The series QSM is made from, else any gradient-echo part (a version that does not mark them).
  const parts = report.series.filter((s) => /phase|magnitude/i.test(s.type));
  const forQsm = parts.filter((s) => s.qsm);
  const gre = (forQsm.length ? forQsm : parts).sort((a, b) => b.echoes - a.echoes)[0];
  const main = gre ?? report.series[0];
  const field = main.field_strength_t ? ` at ${+main.field_strength_t.toFixed(1)} T` : "";
  const what = gre ? `${main.echoes > 1 ? `${main.echoes}-echo ` : "single-echo "}GRE` : main.type.toLowerCase();
  return `${what}${field}`;
}

/** Plain words for a BIDS dataset: "1 subject · 5-echo GRE at 3 T". */
export function bidsSummary(report: ValidateReport | undefined): string | undefined {
  if (!report?.runs.length) return undefined;
  const n = report.subjects.length;
  const sessions = report.sessions.length ? ` · ${report.sessions.length} session${report.sessions.length === 1 ? "" : "s"}` : "";
  const runs = report.runs.length > n ? ` · ${report.runs.length} runs` : "";
  // Every run's echoes and field strength: one value, or the range when they differ.
  const range = (values: number[], unit: (v: number) => string) => {
    const [lo, hi] = [Math.min(...values), Math.max(...values)];
    return lo === hi ? unit(lo) : `${unit(lo)}–${unit(hi)}`;
  };
  const echoes = range(report.runs.map((r) => r.echoes), (v) => String(v));
  const field = range(report.runs.map((r) => +r.field_strength_t.toFixed(1)), (v) => String(v));
  return `${n} subject${n === 1 ? "" : "s"}${sessions}${runs} · ${echoes}-echo GRE at ${field} T`;
}


/** Where a folder of loose NIfTI images becomes a dataset: beside it, `<folder>-bids`. */
export function niftiTarget(vfs: Vfs, dir: string): string {
  let target = dir === "/data" ? "/data/bids" : `${dir}-bids`;
  for (let i = 2; vfs.exists(target) && !vfs.exists(`${target}/dataset_description.json`); i++) target = `${dir === "/data" ? "/data/bids" : `${dir}-bids`}-${i}`;
  return target;
}

/**
 * Watches /data and keeps what each folder was recognised as. QSMxT is asked about a folder only
 * once nothing is writing there: no activity under way (a download, an upload, a command) and no
 * write for a moment ([`QUIET_MS`]). Until then a folder that changed is `arriving`, so the
 * badges hold steady instead of flipping between states as files appear.
 */
export class Recogniser {
  readonly found = new Map<string, Found>();
  private signatures = new Map<string, string>();
  private queue: string[] = [];
  private working = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private listeners: (() => void)[] = [];
  private activities = new Map<number, string>();
  private words = new Map<number, string>();
  private nextActivity = 1;
  private lastWrite = 0;
  /** An activity ended and its files have not been looked at yet. */
  private afterActivity = false;

  constructor(private readonly vfs: Vfs, private readonly ask?: Conversions) {
    vfs.onChange((path) => {
      if (!path.startsWith("/data")) return;
      this.lastWrite = performance.now();
      this.writes.set(path, this.lastWrite);
      this.soon(QUIET_MS);
    });
  }

  /**
   * Starts an activity that writes under /data: nothing changed is assessed until it is done.
   * `word` is what a folder's badge says meanwhile ("Downloading…"); with a `target`, it is a
   * card from the start ([`pending`]) until QSMxT has looked at what it wrote.
   */
  activity(label: string, word = "Files arriving…", target?: Target, scope_?: string): Activity {
    const id = this.nextActivity++;
    this.activities.set(id, label);
    this.words.set(id, word);
    // What it holds back: its target's folder, the folder a command writes, or (unknown) all.
    this.scopes.set(id, target?.path ?? scope_);
    if (target) {
      for (const [other, p] of this.pendings) if (p.path === target.path) this.pendings.delete(other);
      this.pendings.set(id, { id, path: target.path, kind: target.kind, label, done: 0, total: 0, bytes: 0, finished: false });
    }
    this.updated();
    const scope = target?.path ?? scope_;
    const end = () => {
      this.words.delete(id);
      this.scopes.delete(id);
      if (!this.activities.delete(id)) return false;
      // The badges say the files are being looked at, unless the activity's own card does.
      if (!this.pendings.has(id)) this.afterActivity = true;
      // It says it has finished writing its folder: no need to wait for a quiet moment there.
      if (scope !== undefined) {
        for (const written of [...this.writes.keys()]) if (written === scope || written.startsWith(`${scope}/`)) this.writes.delete(written);
      } else {
        // A command that may write anywhere has ended: what it wrote is all there.
        this.writes.clear();
        this.lastWrite = 0;
      }
      return true;
    };
    return {
      update: (text) => {
        if (!this.activities.has(id)) return;
        this.activities.set(id, text);
        const p = this.pendings.get(id);
        if (p) p.label = text;
        this.updated();
      },
      progress: (done, total, bytes) => {
        const p = this.pendings.get(id);
        if (!p) return;
        Object.assign(p, { done, total, bytes: bytes ?? p.bytes });
        this.updated();
      },
      done: () => {
        if (!end()) return;
        const p = this.pendings.get(id);
        if (p) Object.assign(p, { finished: true, label: "Looking at the files…" });
        this.updated();
        // Ours has finished writing: look at once.
        this.soon(30);
      },
      fail: (error, retry) => {
        end();
        const p = this.pendings.get(id);
        if (p) Object.assign(p, { error, retry, finished: true });
        this.updated();
        this.soon(QUIET_MS);
      },
    };
  }

  private pendings = new Map<number, Pending>();
  /** Each activity's folder (undefined: it may write anywhere). */
  private scopes = new Map<number, string | undefined>();
  /** When each path under /data was last written. */
  private writes = new Map<string, number>();

  /**
   * Whether files at `path` may still be arriving: an activity writing there (or anywhere), or a
   * write in or above it in the last moments. Writes elsewhere do not hold it back.
   */
  private settlingFor(path: string): boolean {
    const overlaps = (a: string, b: string) => a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`);
    for (const scope of this.scopes.values()) if (scope === undefined || overlaps(scope, path)) return true;
    const now = performance.now();
    for (const [written, at] of this.writes) {
      if (now - at >= QUIET_MS) this.writes.delete(written);
      else if (overlaps(written, path)) return true;
    }
    return false;
  }

  /** Files put back all at once (the stored /data, at load): they need no quiet period. */
  settledNow(): void {
    this.writes.clear();
    this.lastWrite = 0;
  }

  /**
   * The activities' cards: each until QSMxT has looked at what it wrote (its folder is done or
   * failed), or, when nothing there is recognised, until the writes have settled; a failed one
   * until it is tried again.
   */
  /** Lets go of the cards whose results have been looked at (called as things change, not by readers). */
  private prunePending(): void {
    for (const [id, p] of this.pendings) {
      if (!p.finished || p.error) continue;
      const f = this.found.get(p.path);
      const assessed = f && (f.kind === "results" || f.status === "done" || f.status === "failed");
      if (assessed || (!f && p.scanned && !this.settlingFor(p.path) && !this.working && !this.queue.length)) this.pendings.delete(id);
    }
  }

  /** The activities' cards, newest first. */
  get pending(): Pending[] {
    return [...this.pendings.values()].reverse();
  }

  /** The card of what is being written at `path`, if any. */
  pendingAt(path: string): Pending | undefined {
    return this.pending.find((p) => p.path === path && !p.finished);
  }

  /**
   * What is writing under /data now: a command's activity (a download's or an
   * upload's is its own card, on the Welcome tab and in the header), or while files settle, a word.
   */
  get busy(): string | undefined {
    const labels = [...this.activities.entries()].filter(([id]) => !this.pendings.has(id)).map(([, label]) => label);
    if (labels.length) return labels[labels.length - 1];
    if (this.pending.length) return undefined;
    if (this.afterActivity) return "Looking at the new files…";
    if ([...this.found.values()].some((f) => f.kind !== "results" && f.status === "arriving")) return "Waiting for the files to settle…";
    return undefined;
  }

  /** A folder's badge while its files arrive. */
  get busyWord(): string {
    return [...this.words.values()].pop() ?? "Files arriving…";
  }


  onUpdate(listener: () => void): void {
    this.listeners.push(listener);
  }

  private updated(): void {
    this.prunePending();
    for (const listener of this.listeners) listener();
  }

  soon(delay = 800): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.scan(), delay);
  }

  /** Looks at /data again, and asks QSMxT about what is new or changed. */
  scan(): void {
    const root = this.vfs.lookup("/data");
    if (root?.kind !== "dir") return;
    const seen = new Set<string>();
    // A folder being downloaded or uploaded is its activity's card until it is complete: nothing
    // inside it is recognised on its own meanwhile (a dataset's half-written anat folder is not
    // loose NIfTI). Files arriving at /data itself hold back only /data's own loose images.
    const writing = [...this.pendings.values()].filter((p) => !p.finished).map((p) => p.path);
    const inside = (path: string) => writing.some((w) => path === w || (w !== "/data" && path.startsWith(`${w}/`)));
    const keepUnder = (path: string) => { for (const f of this.found.keys()) if (f === path || f.startsWith(`${path}/`)) seen.add(f); };
    // Loose NIfTI: images in a folder outside any BIDS dataset, DICOM folder or results.
    const loose = (dir: DirNode, path: string, images = looseNifti(dir, path)) => {
      if (inside(path)) return keepUnder(path);
      if (!images.length) return;
      seen.add(path);
      let newest = dir.mtime;
      let bytes = 0;
      for (const p of images) {
        const n = this.vfs.lookup(p);
        if (n?.kind === "file") { newest = Math.max(newest, n.mtime); bytes += n.size; }
      }
      this.track(path, "nifti", { files: images.length, bytes, newest, dicom: 0 });
    };
    const visit = (dir: DirNode, path: string, parentDicom: boolean, inBids = false) => {
      // One subject per subfolder: the folder is the candidate, not each subfolder.
      const subjects = !inBids && !parentDicom && path !== "/data" ? subjectFolders(dir, path) : undefined;
      if (subjects) return loose(dir, path, subjects);
      if (!inBids && !parentDicom) loose(dir, path);
      for (const [name, node] of dir.children) {
        if (node.kind !== "dir") continue;
        const child = `${path}/${name}`;
        if (inside(child)) {
          keepUnder(child);
          continue;
        }
        const description = node.children.get("dataset_description.json");
        if (RESULTS_DIR.test(child)) {
          seen.add(child);
          const s = summarise(node, false);
          this.found.set(child, { kind: "results", path: child, changed: s.newest });
          continue;
        }
        if (description?.kind === "file" && !child.includes("/derivatives/")) {
          seen.add(child);
          this.track(child, "bids", summarise(node, true));
          visit(node, child, false, true);
          continue;
        }
        if (!parentDicom) {
          const s = summarise(node, true);
          if (s.dicom > 0) {
            seen.add(child);
            this.track(child, "dicom", s);
            continue;
          }
        }
        visit(node, child, parentDicom, inBids);
      }
    };
    visit(root, "/data", false);
    for (const path of [...this.found.keys()]) if (!seen.has(path)) {
      this.found.delete(path);
      this.signatures.delete(path);
    }
    for (const p of this.pendings.values()) if (p.finished) p.scanned = true;
    const waiting = [...this.found.values()].some((f) => f.kind !== "results" && f.status === "arriving");
    if (!waiting) this.afterActivity = false;
    this.updated();
    // What still waits is looked at again when its writes stop (an activity's end schedules it too).
    if (waiting) this.soon(Math.max(100, QUIET_MS - (performance.now() - this.lastWrite)));
    void this.work();
  }

  private track(path: string, kind: "bids" | "dicom" | "nifti", s: Summary): void {
    const signature = `${kind}:${s.files}:${s.bytes}:${s.newest}`;
    const before = this.found.get(path);
    if (this.signatures.get(path) === signature && before?.kind === kind) return;
    if (this.settlingFor(path)) {
      // Not assessed yet (no signature kept): files are still arriving.
      if (before?.kind !== kind || before.status !== "arriving") {
        this.found.set(path, kind === "bids"
          ? { kind, path, status: "arriving", changed: s.newest }
          : { kind, path, status: "arriving", changed: s.newest, files: kind === "dicom" ? s.dicom : s.files });
      }
      return;
    }
    this.signatures.set(path, signature);
    this.found.set(path, kind === "bids"
      ? { kind, path, status: "checking", changed: s.newest }
      : { kind, path, status: "checking", changed: s.newest, files: kind === "dicom" ? s.dicom : s.files });
    if (!this.queue.includes(path)) this.queue.push(path);
  }

  /** Asks QSMxT again about `path` (after a run changed it, say). */
  recheck(path: string): void {
    this.signatures.delete(path);
    this.soon(100);
  }

  private async work(): Promise<void> {
    if (this.working) return;
    this.working = true;
    try {
      for (let path = this.queue.shift(); path; path = this.queue.shift()) {
        // Writes started there again: it waits for them to settle (the next scan queues it).
        if (this.settlingFor(path)) {
          this.signatures.delete(path);
          continue;
        }
        const found = this.found.get(path);
        if (!found || found.kind === "results") continue;
        const signature = this.signatures.get(path);
        const t0 = performance.now();
        let result: QuietResult;
        try {
          // QSMxT's answer (protocol v1); its error's sentence when it refuses.
          const asked = (p: Promise<unknown>) => p.then((r) => ({ code: 0, stdout: JSON.stringify(r), stderr: "" }), (e: Error) => ({ code: 1, stdout: "", stderr: e.message }));
          result = !this.ask
            ? { code: -1, stdout: "", stderr: "QSMxT cannot be asked here" }
            : found.kind === "bids"
            ? await asked(this.ask.inspect(path))
            : found.kind === "nifti"
              ? await asked(this.ask.nifti(niftiOf(this.vfs, path), niftiTarget(this.vfs, path)))
              : await asked(this.ask.dicom(path, `${path}-bids`));
        } catch (error) {
          // The check itself failed (QSMxT could not start): the folder says so, and the rest go on.
          result = { code: -1, stdout: "", stderr: error instanceof Error ? error.message : String(error) };
        }
        // Changed again while QSMxT looked: it is queued again.
        if (this.signatures.get(path) !== signature || this.found.get(path) !== found) continue;
        try {
          const report = JSON.parse(result.stdout);
          if (found.kind === "nifti") {
            const r = report as NiftiReport;
            const c = niftiCounts(r);
            this.found.set(path, { ...found, status: c.phase ? "done" : "failed", report: r, error: c.phase ? undefined : "no phase images" });
          } else if (found.kind === "bids") {
            const r = report as ValidateReport;
            this.found.set(path, { ...found, status: r.qsm_ready ? "done" : "failed", report: r, error: r.qsm_ready ? undefined : r.problems[0] });
          } else {
            const r = report as DicomReport;
            this.found.set(path, { ...found, status: r.series.length ? "done" : "failed", report: r, error: r.series.length ? undefined : r.warnings[0] });
          }
        } catch {
          const why = result.stderr.trim().split("\n").pop() || `qsmxt exited with ${result.code}`;
          this.found.set(path, { ...found, status: "failed", error: why.replace(/\x1b\[[0-9;]*m/g, "") });
        }
        const t1 = performance.now();
        this.updated();
        const timing = { path, kind: found.kind, after_last_write_ms: Math.round(t0 - this.lastWrite), check_ms: Math.round(t1 - t0), ui_ms: Math.round(performance.now() - t1) };
        console.debug("qsmxt recognised", timing);
        ((globalThis as { qsmxtTimings?: unknown[] }).qsmxtTimings ??= []).push(timing);
      }
    } finally {
      this.working = false;
    }
  }
}
