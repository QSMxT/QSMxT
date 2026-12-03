/**
 * View dataset: a BIDS dataset's inputs, the counterpart of the results view. Tabs:
 *
 * - Grid: a tile per run, grouped by subject, showing the input magnitude (or the last echo, the
 *   phase, or the echoes combined), with the results grid's plane and slice, cropped to the brain
 *   (the run's mask when there is one, else where the image is bright).
 * - Table: a row per run with its acquisition (echoes, TEs, field strength, B0 direction, matrix,
 *   voxel size, protocol, scanner), whether it has results, a custom mask and validation problems,
 *   sortable and filterable; values that differ from most runs stand out.
 *
 * A tile or row opens the run: its echoes as chips, its magnitude and phase in the viewer, and its
 * sidecar, with "← All runs" and "Results for this run".
 */
import { Gunzip } from "fflate";
import type { View } from "../app/viewers.ts";
import { customMasks, keyParts, runResults } from "./datamodel.ts";
import { headerSlice, niftiHeader, readNifti, type NiftiHeader, type Plane, type Volume } from "./nifti.ts";
import type { NativeSlice } from "./native.ts";
import { paintTile, percentileWindow, saveSharedPlace, sharedPlace, tileSlice, tileSliceOf } from "./qcgrid.ts";
import type { ValidateReport } from "./recognise.ts";
import { popupMenu } from "./runhead.ts";
import { abilities, abilitiesText, datasetProblems, runProblems } from "./capabilities.ts";
import { Selection } from "./selection.ts";
import { revealIn } from "../app/scroll.ts";
import { layeredView, layerStyle } from "./volumes.ts";
import type { FileNode, Vfs } from "./vfs.ts";

type Run = ValidateReport["runs"][number];
type Content = "first" | "last" | "phase" | "combined";

/** A runs table's state kept across tables (its host's): see DatasetView.ui. */
export interface TableUi {
  picked: Selection;
  ticked: Set<string>;
  columnFilters: Map<string, string>;
  shownColumns: Map<string, boolean>;
  sort: { column: string; up: boolean };
  filter: string;
}

export function tableUi(): TableUi {
  return { picked: new Selection(), ticked: new Set(), columnFilters: new Map(), shownColumns: new Map(), sort: { column: "Subject", up: true }, filter: "" };
}

export interface DatasetViewHost {
  /** The table's state, kept by the host across tables (else its own). */
  ui?: TableUi;
  vfs: Vfs;
  /** Opens run `run`'s results (`deriv`: its results folder). */
  viewResults(deriv: string, run?: string): void;
  /** Opens a file (a sidecar) in the editor. */
  openFile(path: string): void;
  /** A tile's slice cut elsewhere (qsmxt web): no volume read here. */
  slice?(path: string, plane: Plane, fraction: number, mask?: string, outline?: boolean): Promise<NativeSlice>;
  /** The Results ▾ choices (the inputs only, each results set); none without results. */
  sources?(): { label: string; deriv: string }[];
  /** Shows results set `deriv` ("" the inputs) in this tab's place, on run `run`. */
  switchTo?(deriv: string, run?: string): void;
  /** More columns (a results set's): their names, each run's values, and how they sort. */
  extra?: { columns: string[]; values(run: string): Record<string, string>; sortKey?(run: string, column: string): number | undefined };
  /** A row's double-click or Enter (default: the run's inputs here). */
  openRow?(run: string): void;
  /** The rows shown (filtered, in the table's order), after each change. */
  onRows?(runs: string[]): void;
  /** The rows selected (click, Ctrl/Shift-click, ↑ ↓), after each change. */
  onSelect?(runs: string[]): void;
  /** A row hovered (undefined: none). */
  hover?(run: string | undefined): void;
  /** A row's right-click: that run's menu at the row. */
  context?(run: string, anchor: HTMLElement): void;
  /** Run pipeline… on the ticked runs (the tick column shows only with this). */
  runOn?(runs: string[], anchor: HTMLElement): void;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

const NIFTI = /\.nii(\.gz)?$/i;
const KEY = "qsmxt-dataset-grid-v3";
/** Volumes kept read for the tiles (in this page; natively the server cuts the slices). */
const KEEP = 4;

/** A run's input files: its magnitude and phase images, by echo. */
interface RunFiles {
  magnitude: string[];
  phase: string[];
}

function echoOf(path: string): number {
  return Number(path.match(/_echo-(\d+)/)?.[1] ?? 1);
}

/** Run `key`'s images in `bids` (its anat folder's files with every entity of the key). */
export function runFiles(vfs: Vfs, bids: string, key: string): RunFiles {
  const parts = keyParts(key);
  const dir = `${bids}/sub-${parts.subject}${parts.session ? `/ses-${parts.session}` : ""}/anat`;
  const tokens = key.split("_").slice(0, -1);
  const suffix = key.split("_").pop() ?? "";
  let files: string[] = [];
  try {
    files = vfs.list(dir).map(([name]) => `${dir}/${name}`).filter((p) => NIFTI.test(p));
  } catch {}
  const name = (p: string) => p.split("/").pop()!;
  const mine = files.filter((p) => tokens.every((t) => name(p).split("_").includes(t)) && name(p).includes(`_${suffix}.`))
    .filter((p) => {
      // No other run's entities (acq-, run-) that the key does not have.
      const extra = name(p).split("_").filter((t) => /^(acq|run|rec|inv)-/.test(t) && !tokens.includes(t));
      return !extra.length;
    });
  const byEcho = (a: string, b: string) => echoOf(a) - echoOf(b);
  return {
    magnitude: mine.filter((p) => /_part-mag_/.test(name(p))).sort(byEcho),
    phase: mine.filter((p) => /_part-phase_/.test(name(p))).sort(byEcho),
  };
}

/** A NIfTI's sidecar (its `.json`), if readable. */
function sidecar(vfs: Vfs, path: string): Record<string, unknown> | undefined {
  const json = path.replace(NIFTI, ".json");
  try {
    return JSON.parse(new TextDecoder().decode(vfs.readFile(json))) as Record<string, unknown>;
  } catch {
    return undefined;
  }
}

/** A NIfTI file's first bytes (its header), decompressed: without reading the whole file. */
async function headerBytes(vfs: Vfs, path: string): Promise<Uint8Array | undefined> {
  const node = vfs.lookup(path) as FileNode | undefined;
  if (node?.kind !== "file") return undefined;
  let raw: Uint8Array | undefined = node.loaded === false ? node.head : node.data.subarray(0, Math.min(node.size, 1 << 16));
  if (!raw || raw.length < 64) raw = (await vfs.load(path)).subarray(0, 1 << 16);
  if (raw[0] !== 0x1f || raw[1] !== 0x8b) return raw;
  const out: Uint8Array[] = [];
  let have = 0;
  try {
    const gunzip = new Gunzip((chunk) => {
      out.push(chunk);
      have += chunk.length;
    });
    gunzip.push(raw, false);
  } catch {}
  if (have < 348) return undefined;
  const bytes = new Uint8Array(have);
  let at = 0;
  for (const c of out) {
    bytes.set(c, at);
    at += c.length;
  }
  return bytes;
}

/**
 * The main field's direction in the image's voxel axes (from the qform, else the sform): the
 * scanner's z axis, (0, 0, 1) for an axial acquisition.
 */
function b0Direction(h: Uint8Array): number[] | undefined {
  const v = new DataView(h.buffer, h.byteOffset, h.byteLength);
  let le = v.getInt32(0, true) === 348 || v.getInt32(0, true) === 540;
  if (!le && v.getInt32(0, false) !== 348 && v.getInt32(0, false) !== 540) return undefined;
  le = v.getInt32(0, true) === 348 || v.getInt32(0, true) === 540;
  const two = v.getInt32(0, le) === 540;
  if (two && h.length < 540) return undefined;
  const qcode = two ? v.getInt32(344, le) : v.getInt16(252, le);
  const scode = two ? v.getInt32(348, le) : v.getInt16(254, le);
  let r: number[][] | undefined;
  if (qcode > 0) {
    const q = (i: number) => (two ? v.getFloat64(352 + 8 * i, le) : v.getFloat32(256 + 4 * i, le));
    const [b, c, d] = [q(0), q(1), q(2)];
    const a = Math.sqrt(Math.max(0, 1 - b * b - c * c - d * d));
    const qfac = (two ? v.getFloat64(104, le) : v.getFloat32(76, le)) < 0 ? -1 : 1;
    r = [
      [a * a + b * b - c * c - d * d, 2 * (b * c - a * d), qfac * 2 * (b * d + a * c)],
      [2 * (b * c + a * d), a * a + c * c - b * b - d * d, qfac * 2 * (c * d - a * b)],
      [2 * (b * d - a * c), 2 * (c * d + a * b), qfac * (a * a + d * d - b * b - c * c)],
    ];
  } else if (scode > 0) {
    const s = (row: number, col: number) => (two ? v.getFloat64(400 + 32 * row + 8 * col, le) : v.getFloat32(280 + 16 * row + 4 * col, le));
    r = [0, 1, 2].map((row) => [0, 1, 2].map((col) => s(row, col)));
    for (let col = 0; col < 3; col++) {
      const n = Math.hypot(r[0][col], r[1][col], r[2][col]) || 1;
      for (let row = 0; row < 3; row++) r[row][col] /= n;
    }
  }
  return r ? [r[2][0], r[2][1], r[2][2]] : undefined;
}

const fmt = (n: number, digits = 2) => String(+n.toFixed(digits));

/** An input image's acquisition, as lines: TE, field strength, B0 direction, voxel size,
 * protocol (from its sidecar and header). */
export async function acquisitionFacts(vfs: Vfs, path: string): Promise<[string, string][]> {
  const side = sidecar(vfs, path) ?? {};
  const num = (k: string) => (typeof side[k] === "number" ? (side[k] as number) : undefined);
  const text = (k: string) => (typeof side[k] === "string" ? (side[k] as string) : "");
  const facts: [string, string][] = [];
  const te = num("EchoTime");
  if (te !== undefined) facts.push(["TE", `${fmt(te * 1000)} ms`]);
  const field = num("MagneticFieldStrength");
  if (field !== undefined) facts.push(["Field", `${fmt(field, 1)} T`]);
  try {
    const h = await headerBytes(vfs, path);
    const b0 = h && b0Direction(h);
    if (b0) facts.push(["B0 direction", `(${b0.map((x) => fmt(Math.abs(x) < 0.005 ? 0 : x)).join(", ")})`]);
    if (h) {
      const v = new DataView(h.buffer, h.byteOffset, h.byteLength);
      const le = v.getInt32(0, true) === 348 || v.getInt32(0, true) === 540;
      const two = v.getInt32(0, le) === 540;
      const pix = [1, 2, 3].map((i) => Math.abs(two ? v.getFloat64(104 + 8 * i, le) : v.getFloat32(76 + 4 * i, le)));
      const dims = [1, 2, 3].map((i) => (two ? Number(v.getBigInt64(16 + 8 * i, le)) : v.getInt16(40 + 2 * i, le)));
      facts.push(["Matrix", dims.join(" × ")], ["Voxel", `${pix.map((x) => fmt(x)).join(" × ")} mm`]);
    }
  } catch {}
  const protocol = text("ProtocolName") || text("SeriesDescription");
  if (protocol) facts.push(["Protocol", protocol]);
  return facts;
}

/** One run's row: what was acquired, as the table shows it (text per column). */
interface Row {
  run: Run;
  subject: string;
  session: string;
  acq: string;
  runNumber: string;
  cells: Record<string, string>;
  results?: "done" | "failed";
  mask: boolean;
  problems: string[];
}

/** The columns compared with the other runs (a value unlike most runs' stands out). */
const COMPARED = ["Echoes", "TE (ms)", "Field (T)", "B0 direction", "Matrix", "Voxel (mm)", "Protocol", "Scanner"];
const COLUMNS = ["Subject", "Session", "Acq", "Run", ...COMPARED, "Results", "Mask", "Can run", "Problems"];

export class DatasetView implements View {
  readonly element = el("div", "run-view dataset-view");
  private readonly head = el("div", "run-head");
  private readonly tabs = el("div", "run-tabs");
  private readonly body = el("div", "dataset-body");
  private tab: "grid" | "table" = "grid";
  private selected: string | undefined;
  private rows: Row[] = [];
  /** What the table remembers (the rows chosen and ticked, filters, sort, columns): its host's,
   * so a table made again (its results changed) keeps them. */
  private readonly ui: TableUi;
  private get sort(): { column: string; up: boolean } {
    return this.ui.sort;
  }
  private set sort(v: { column: string; up: boolean }) {
    this.ui.sort = v;
  }
  private get filter(): string {
    return this.ui.filter;
  }
  private set filter(v: string) {
    this.ui.filter = v;
  }
  private readonly volumes = new Map<string, Volume | null>();
  private observer: IntersectionObserver | undefined;
  private queue: Promise<void> = Promise.resolve();
  private content: Content = "last";
  private window: [number, number] | undefined;
  private place = sharedPlace();
  private viewer: ReturnType<typeof layeredView> | undefined;

  constructor(private readonly host: DatasetViewHost, readonly bids: string, private readonly report: ValidateReport, run?: string) {
    this.ui = host.ui ?? tableUi();
    try {
      const saved = JSON.parse(localStorage.getItem(KEY) ?? "null") as { content?: Content } | null;
      if (saved?.content) this.content = saved.content;
    } catch {}
    for (const [id, label] of [["grid", "Grid"], ["table", "Table"]] as const) {
      const b = el("button", "run-tab", label);
      b.type = "button";
      b.dataset.tab = id;
      b.addEventListener("click", () => {
        this.tab = id;
        this.selected = undefined;
        this.render();
      });
      this.tabs.append(b);
    }
    this.element.append(this.head, this.tabs, this.body);
    this.element.tabIndex = -1;
    this.element.addEventListener("keydown", (event) => {
      if (this.selected && (event.key === "Escape" || event.key === "Backspace" || event.key === "g") && !(event.target instanceof HTMLInputElement)) {
        event.preventDefault();
        this.selected = undefined;
        this.render();
      }
    });
    this.rows = this.buildRows();
    this.selected = run;
    this.render();
    void this.addHeaders();
  }

  /** The results folder, when there is one. */
  private get deriv(): string | undefined {
    const d = `${this.bids}/derivatives/qsmxt`;
    return this.host.vfs.exists(d) ? d : undefined;
  }

  /** The Table alone (the results view's Table tab). */
  tableOnly(): HTMLElement {
    this.tab = "table";
    this.render();
    return this.body;
  }

  /** Opens run `run`'s detail. */
  selectRun(run: string): void {
    this.selected = run;
    this.render();
  }

  private buildRows(): Row[] {
    const results = this.deriv ? runResults(this.host.vfs, this.deriv) : new Map();
    const masks = customMasks(this.host.vfs, this.bids);
    return this.report.runs.map((run) => {
      const tokens = run.key.split("_");
      const entity = (p: string) => tokens.find((t) => t.startsWith(`${p}-`))?.slice(p.length + 1) ?? "";
      const files = runFiles(this.host.vfs, this.bids, run.key);
      const side = sidecar(this.host.vfs, files.magnitude[0] ?? files.phase[0] ?? "") ?? {};
      const text = (k: string) => (typeof side[k] === "string" ? (side[k] as string) : "");
      const scanner = [text("Manufacturer"), text("ManufacturersModelName")].filter(Boolean).join(" ");
      const cells: Record<string, string> = {
        Echoes: String(run.echoes),
        "TE (ms)": run.echo_times_s.map((t) => fmt(t * 1000)).join(", "),
        "Field (T)": run.field_strength_t ? fmt(run.field_strength_t, 1) : "",
        "B0 direction": "…",
        Matrix: run.dims.slice(0, 3).join(" × "),
        "Voxel (mm)": run.voxel_size_mm ? run.voxel_size_mm.map((x) => fmt(x)).join(" × ") : "",
        Protocol: text("ProtocolName") || text("SeriesDescription"),
        Scanner: scanner,
      };
      return {
        run, subject: entity("sub"), session: entity("ses"), acq: entity("acq"), runNumber: entity("run"), cells,
        results: results.get(run.key), mask: masks.has(run.key),
        problems: runProblems(this.report, run).map((p) => p.replace(`${run.key}: `, "")),
      };
    });
  }

  /** The B0 directions, from the headers (a moment: compressed headers are unpacked). */
  private async addHeaders(): Promise<void> {
    for (const row of this.rows) {
      const files = runFiles(this.host.vfs, this.bids, row.run.key);
      const path = files.magnitude[0] ?? files.phase[0];
      let text = "";
      try {
        const h = path ? await headerBytes(this.host.vfs, path) : undefined;
        const b0 = h && b0Direction(h);
        if (b0) text = `(${b0.map((x) => fmt(Math.abs(x) < 0.005 ? 0 : x)).join(", ")})`;
      } catch {}
      row.cells["B0 direction"] = text;
    }
    if (this.tab === "table" && !this.selected) this.render();
  }

  private render(): void {
    this.observer?.disconnect();
    this.viewer?.dispose?.();
    this.viewer = undefined;
    for (const b of this.tabs.querySelectorAll<HTMLButtonElement>(".run-tab")) b.classList.toggle("on", !this.selected && b.dataset.tab === this.tab);
    this.tabs.hidden = !!this.selected;
    this.renderHead();
    if (this.selected) this.body.replaceChildren(this.detail(this.selected));
    else this.body.replaceChildren(this.tab === "grid" ? this.grid() : this.table());
  }

  private renderHead(): void {
    const parts: HTMLElement[] = [];
    if (this.selected) {
      const back = el("button", "run-head-button run-back", "← All runs");
      back.type = "button";
      back.title = "Every run (Esc)";
      back.addEventListener("click", () => {
        this.selected = undefined;
        this.render();
      });
      parts.push(back);
    }
    const name = this.bids.replace(/^\/data\/?/, "");
    parts.push(el("strong", "run-title", this.selected ? `${name} · ${this.selected.replace(/_/g, " · ")}` : name));
    // Results ▾: the inputs only (here), or a results set (the same tab shows it).
    const sources = this.host.sources?.() ?? [];
    if (sources.length && this.host.switchTo) {
      const pick = el("select", "run-variant");
      pick.setAttribute("aria-label", "Results");
      pick.title = "The inputs only, or a set of QSMxT's results";
      for (const s of sources) {
        const o = el("option", "", s.label);
        o.value = s.deriv;
        pick.append(o);
      }
      pick.value = "";
      pick.addEventListener("change", () => this.host.switchTo?.(pick.value, this.selected));
      parts.push(pick);
    }
    const subjects = new Set(this.rows.map((r) => r.subject)).size;
    if (!this.selected) parts.push(el("span", "run-verdict", `${subjects} subject${subjects === 1 ? "" : "s"} · ${this.rows.length} run${this.rows.length === 1 ? "" : "s"}${this.report.problems.length ? ` · ⚠ ${this.report.problems.length} problem${this.report.problems.length === 1 ? "" : "s"}` : ""}`));
    parts.push(el("span", "run-head-gap"));
    const deriv = this.deriv;
    if (deriv && this.selected && this.rows.find((r) => r.run.key === this.selected)?.results) {
      const results = el("button", "run-head-button", "Results for this run");
      results.type = "button";
      results.addEventListener("click", () => this.host.viewResults(deriv, this.selected));
      parts.push(results);
    }
    this.head.replaceChildren(...parts);
  }

  // The grid.

  private grid(): HTMLElement {
    const box = el("div", "qc-grid");
    const bar = el("div", "qc-bar");
    bar.append(el("span", "qc-count", `${this.rows.length} runs`));
    const content = el("select", "qc-output");
    content.setAttribute("aria-label", "What the tiles show");
    for (const [value, label] of [["first", "Magnitude, echo 1"], ["last", "Magnitude, last echo"], ["phase", "Phase, echo 1"], ["combined", "Magnitude, echoes combined"]] as const) {
      const o = el("option", "", label);
      o.value = value;
      content.append(o);
    }
    content.value = this.content;
    content.addEventListener("change", () => {
      this.content = content.value as Content;
      this.window = undefined;
      try {
        localStorage.setItem(KEY, JSON.stringify({ content: this.content }));
      } catch {}
      this.render();
    });
    const planes = el("span", "viewer-look-group");
    for (const [plane, label] of [["axial", "Axial"], ["coronal", "Coronal"], ["sagittal", "Sagittal"]] as const) {
      const b = el("button", `viewer-look-button${this.place.plane === plane ? " on" : ""}`, label);
      b.type = "button";
      b.addEventListener("click", () => {
        this.place.plane = plane;
        saveSharedPlace(this.place.plane, this.place.fraction);
        this.render();
      });
      planes.append(b);
    }
    const sliceBox = el("label", "qc-field");
    const range = el("input", "qc-range");
    range.type = "range";
    range.min = "0";
    range.max = "100";
    range.value = String(Math.round(this.place.fraction * 100));
    range.setAttribute("aria-label", "Slice");
    range.addEventListener("input", () => {
      this.place.fraction = Number(range.value) / 100;
      saveSharedPlace(this.place.plane, this.place.fraction);
      this.redraw(tiles);
    });
    sliceBox.append(el("span", "", "Slice"), range);
    bar.append(content, planes, sliceBox);
    const tiles = el("div", "qc-tiles");
    this.observer = new IntersectionObserver((entries) => {
      for (const e of entries) if (e.isIntersecting) this.drawTile(e.target as HTMLElement);
    }, { root: tiles, rootMargin: "200px" });
    let subject: string | undefined;
    for (const row of this.sorted(this.rows, { column: "Subject", up: true })) {
      if (row.subject !== subject) {
        subject = row.subject;
        tiles.append(el("div", "qc-group", `sub-${subject}`));
      }
      const tile = el("button", "qc-tile");
      tile.type = "button";
      tile.dataset.run = row.run.key;
      const rest = keyParts(row.run.key);
      const label = [rest.session ? `ses-${rest.session}` : "", rest.rest].filter(Boolean).join(" · ");
      tile.title = `${row.run.key.replace(/_/g, " · ")}\nClick: this run's images and sidecar`;
      const frame = el("div", "qc-frame");
      frame.append(el("canvas", "qc-canvas"));
      const text = el("span", "qc-label", label);
      if (row.mask) text.prepend(el("span", "qc-mark", "● "));
      if (row.problems.length) text.prepend(el("span", "qc-fail", "⚠ "));
      tile.append(frame, text);
      tile.addEventListener("click", () => this.selectRun(row.run.key));
      tiles.append(tile);
      this.observer.observe(tile);
    }
    box.append(bar, tiles);
    return box;
  }

  private redraw(tiles: HTMLElement): void {
    for (const tile of tiles.querySelectorAll<HTMLElement>(".qc-tile")) {
      const box = tile.getBoundingClientRect();
      const area = tiles.getBoundingClientRect();
      if (box.bottom > area.top - 200 && box.top < area.bottom + 200) this.drawTile(tile);
    }
  }

  private async volume(path: string | undefined): Promise<Volume | undefined> {
    if (!path) return undefined;
    if (this.volumes.has(path)) {
      const v = this.volumes.get(path)!;
      this.volumes.delete(path);
      this.volumes.set(path, v);
      return v ?? undefined;
    }
    let v: Volume | null = null;
    try {
      v = readNifti(await this.host.vfs.load(path));
    } catch {}
    this.volumes.set(path, v);
    while (this.volumes.size > KEEP) this.volumes.delete(this.volumes.keys().next().value!);
    return v ?? undefined;
  }

  /** At most KEEP volumes kept (the least recently used go). */
  private trim(): void {
    while (this.volumes.size > KEEP) this.volumes.delete(this.volumes.keys().next().value!);
  }

  /** The image a tile shows, as the content picker says. */
  private async image(key: string): Promise<Volume | undefined> {
    const files = runFiles(this.host.vfs, this.bids, key);
    if (this.content === "phase") return this.volume(files.phase[0]);
    if (this.content === "last") return this.volume(files.magnitude[files.magnitude.length - 1]);
    if (this.content === "first" || files.magnitude.length < 2) return this.volume(files.magnitude[0]);
    // The echoes combined (root sum of squares), for display.
    const id = `combined:${key}`;
    if (this.volumes.has(id)) return this.volumes.get(id) ?? undefined;
    const echoes = (await Promise.all(files.magnitude.map((p) => this.volume(p)))).filter((v): v is Volume => !!v);
    if (!echoes.length) return undefined;
    const out = new Float32Array(echoes[0].data.length);
    for (const e of echoes) if (e.data.length === out.length) for (let i = 0; i < out.length; i++) out[i] += e.data[i] * e.data[i];
    for (let i = 0; i < out.length; i++) out[i] = Math.sqrt(out[i]);
    const v: Volume = { ...echoes[0], data: out };
    this.volumes.set(id, v);
    this.trim();
    return v;
  }

  /** The run's mask's path: its custom mask, else its results' brain mask. */
  private maskPath(key: string): string | undefined {
    const custom = customMasks(this.host.vfs, this.bids).get(key);
    if (custom || !this.deriv) return custom;
    const tokens = key.split("_").slice(0, -1);
    try {
      for (const [p] of this.host.vfs.walk(this.deriv)) {
        const name = p.split("/").pop()!;
        if (/mask\.nii(\.gz)?$/.test(name) && !/workflow/.test(p) && tokens.every((t) => name.includes(t))) return p;
      }
    } catch {}
    return undefined;
  }

  /** The run's brain mask: its custom mask, else its results' brain mask. */
  private async mask(key: string, like: Volume): Promise<Volume | undefined> {
    let path = customMasks(this.host.vfs, this.bids).get(key);
    if (!path && this.deriv) {
      const tokens = key.split("_").slice(0, -1);
      try {
        for (const [p] of this.host.vfs.walk(this.deriv)) {
          const name = p.split("/").pop()!;
          if (/mask\.nii(\.gz)?$/.test(name) && !/workflow/.test(p) && tokens.every((t) => name.includes(t))) {
            path = p;
            break;
          }
        }
      } catch {}
    }
    const m = path ? await this.volume(path) : undefined;
    if (m && m.dims.join() === like.dims.join()) return m;
    // No mask: where the image is bright (above a fifth of its 99th percentile).
    const id = `bright:${key}:${this.content}`;
    if (this.volumes.has(id)) return this.volumes.get(id) ?? undefined;
    const sample: number[] = [];
    const step = Math.max(1, Math.floor(like.data.length / 20000));
    for (let i = 0; i < like.data.length; i += step) sample.push(Math.abs(like.data[i]));
    sample.sort((a, b) => a - b);
    const cut = (sample[Math.floor(sample.length * 0.99)] ?? 0) * 0.2;
    const data = new Float32Array(like.data.length);
    for (let i = 0; i < data.length; i++) data[i] = Math.abs(like.data[i]) > cut ? 1 : 0;
    const bright: Volume = { ...like, data };
    this.volumes.set(id, bright);
    this.trim();
    return bright;
  }

  private drawTile(tile: HTMLElement): void {
    this.queue = this.queue.then(async () => {
      await new Promise((r) => requestAnimationFrame(r));
      if (!tile.isConnected) return;
      const key = tile.dataset.run!;
      const canvas = tile.querySelector("canvas");
      const files = runFiles(this.host.vfs, this.bids, key);
      // Natively (not the echoes combined): the server cuts the slice; nothing is read here.
      if (this.host.slice && this.content !== "combined" && canvas) {
        const path = this.content === "phase" ? files.phase[0] : this.content === "last" ? files.magnitude[files.magnitude.length - 1] : files.magnitude[0];
        if (!path) return void tile.querySelector(".qc-frame")?.replaceChildren(el("span", "qc-missing", "no image"));
        tile.classList.add("loading");
        try {
          const t = await this.host.slice(path, this.place.plane, this.place.fraction, this.maskPath(key));
          this.window ??= this.content === "phase" ? [-Math.PI, Math.PI] : [0, percentileWindow(t.slice.values)?.[1] || 1];
          const [min, max] = this.window ?? [0, 1];
          paintTile(canvas, t, min, max);
        } finally {
          tile.classList.remove("loading");
        }
        return;
      }
      // A run with a mask file: the image's slice straight from its bytes (no whole volume).
      const maskFile = this.maskPath(key);
      if (this.content !== "combined" && maskFile && canvas) {
        const path = this.content === "phase" ? files.phase[0] : this.content === "last" ? files.magnitude[files.magnitude.length - 1] : files.magnitude[0];
        let h: NiftiHeader | undefined;
        try {
          h = path ? niftiHeader(await this.host.vfs.load(path)) : undefined;
        } catch {}
        if (!h) return void tile.querySelector(".qc-frame")?.replaceChildren(el("span", "qc-missing", "no image"));
        const header = h;
        const m = await this.volume(maskFile);
        const t = tileSliceOf({ dims: header.dims, slice: (p, i) => headerSlice(header, p, i) }, m && m.dims.join() === header.dims.join() ? m : undefined, this.place.plane, this.place.fraction);
        this.window ??= this.content === "phase" ? [-Math.PI, Math.PI] : [0, percentileWindow(t.slice.values)?.[1] || 1];
        const [min, max] = this.window ?? [0, 1];
        paintTile(canvas, t, min, max);
        return;
      }
      const image = await this.image(key);
      if (!canvas || !image) {
        tile.querySelector(".qc-frame")?.replaceChildren(el("span", "qc-missing", "no image"));
        return;
      }
      const mask = this.content === "phase" ? await this.mask(key, (await this.volume(runFiles(this.host.vfs, this.bids, key).magnitude[0])) ?? image) : await this.mask(key, image);
      const t = tileSlice(image, mask && mask.dims.join() === image.dims.join() ? mask : undefined, this.place.plane, this.place.fraction);
      // One window for every tile: phase's is ±π, the magnitude's 0 to the first tile's 98th percentile.
      this.window ??= this.content === "phase" ? [-Math.PI, Math.PI] : [0, percentileWindow(t.slice.values)?.[1] || 1];
      const [min, max] = this.window ?? [0, 1];
      paintTile(canvas, t, min, max);
    }).catch(() => undefined);
  }

  // The table.

  private sorted(rows: Row[], sort = this.sort): Row[] {
    const value = (r: Row, c: string): string => {
      switch (c) {
        case "Subject": return r.subject;
        case "Session": return r.session;
        case "Acq": return r.acq;
        case "Run": return r.runNumber;
        case "Results": return r.results ?? "";
        case "Mask": return r.mask ? "●" : "";
        case "Problems": return String(r.problems.length).padStart(4, "0");
        case "Can run": return String(abilities(r.run).filter((a) => a.ok).length).padStart(4, "0");
        default: {
          const key = this.host.extra?.sortKey?.(r.run.key, c);
          if (key !== undefined && Number.isFinite(key)) return String(key);
          return r.cells[c] ?? this.host.extra?.values(r.run.key)[c] ?? "";
        }
      }
    };
    const out = [...rows].sort((a, b) => {
      const x = value(a, sort.column);
      const y = value(b, sort.column);
      const n = Number(x) - Number(y);
      const c = Number.isFinite(n) && x !== "" && y !== "" ? n : x.localeCompare(y, undefined, { numeric: true });
      return (sort.up ? c : -c) || a.run.key.localeCompare(b.run.key, undefined, { numeric: true });
    });
    return out;
  }

  /** Each compared column's most common value. */
  private majority(): Record<string, string> {
    const out: Record<string, string> = {};
    for (const c of COMPARED) {
      const counts = new Map<string, number>();
      for (const r of this.rows) counts.set(r.cells[c], (counts.get(r.cells[c]) ?? 0) + 1);
      out[c] = [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? "";
    }
    return out;
  }

  /** The rows chosen (selection.ts): the one list the results view's tiles and viewers follow. */
  private get picked(): Selection {
    return this.ui.picked;
  }
  /** Each column's filter ("> 0.1", "< 3", or text). */
  private get columnFilters(): Map<string, string> {
    return this.ui.columnFilters;
  }
  /** Columns shown or hidden by hand (else: hidden when empty for every run). */
  private get shownColumns(): Map<string, boolean> {
    return this.ui.shownColumns;
  }
  private tbody: HTMLTableSectionElement | undefined;
  private shownKeys: string[] = [];

  /** The rows selected. */
  get selection(): string[] {
    return this.picked.list;
  }

  /** Selects run `run` (a tile's click): alone, or added/removed (Ctrl), or a range (Shift). */
  choose(run: string, mode: "only" | "toggle" | "range" = "only", quiet = false): void {
    if (quiet) this.picked.set(run);
    else this.picked.choose(run, mode);
    this.marks();
    if (quiet) {
      revealIn(this.tbody?.closest<HTMLElement>(".dataset-table-wrap"), this.tbody?.querySelector<HTMLElement>(`tr[data-run="${CSS.escape(run)}"]`));
      return;
    }
    this.host.onSelect?.(this.selection);
  }

  /** The rows again (their extra columns changed). */
  refresh(): void {
    clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => this.refill?.(), 150);
  }

  private refreshTimer: ReturnType<typeof setTimeout> | undefined;
  private refill: (() => void) | undefined;

  /** No row selected. */
  clearSelection(): void {
    this.picked.clear();
    this.marks();
    this.host.onSelect?.([]);
  }

  /** Row `run` marked as hovered (its tile is), or none. */
  highlight(run: string | undefined): void {
    for (const tr of this.tbody?.querySelectorAll<HTMLElement>("tr") ?? []) tr.classList.toggle("linked", tr.dataset.run === run);
  }

  private marks(): void {
    for (const tr of this.tbody?.querySelectorAll<HTMLElement>("tr") ?? []) {
      const on = this.picked.has(tr.dataset.run ?? "");
      tr.classList.toggle("chosen", on);
      tr.setAttribute("aria-selected", String(on));
    }
  }

  /** Whether row `r` passes column `c`'s filter: a number compared ("> 0.1"), else text found. */
  private passes(r: Row, c: string, filter: string): boolean {
    const f = filter.trim();
    if (!f) return true;
    const text = this.cellText(r, c);
    const m = f.match(/^(>=|<=|>|<|=)\s*(-?[\d.]+(?:e-?\d+)?)$/i);
    if (m) {
      const key = this.host.extra?.sortKey?.(r.run.key, c);
      const v = key !== undefined && Number.isFinite(key) ? key : Number.parseFloat(text);
      const x = Number(m[2]);
      if (!Number.isFinite(v)) return false;
      return m[1] === ">" ? v > x : m[1] === "<" ? v < x : m[1] === ">=" ? v >= x : m[1] === "<=" ? v <= x : v === x;
    }
    return text.toLowerCase().includes(f.toLowerCase());
  }

  private cellText(r: Row, c: string): string {
    switch (c) {
      case "Subject": return r.subject;
      case "Session": return r.session;
      case "Acq": return r.acq;
      case "Run": return r.runNumber;
      case "Results": return r.results ?? "";
      case "Mask": return r.mask ? "●" : "";
      case "Problems": return r.problems.join(" ");
      case "Can run": return abilitiesText(r.run);
      default: return r.cells[c] ?? this.host.extra?.values(r.run.key)[c] ?? "";
    }
  }

  /** The runs ticked (to run a pipeline on): apart from the selection that drives the viewer. */
  private get ticked(): Set<string> {
    return this.ui.ticked;
  }

  /** The ticked runs the filters show. */
  get tickedRuns(): string[] {
    return this.shownKeys.filter((k) => this.ticked.has(k));
  }

  /** Only these runs (a run going on some of them), with a chip saying so and Show all. */
  private only: { runs: Set<string>; label: string } | undefined;

  restrictTo(runs: string[] | undefined, label = ""): void {
    this.only = runs ? { runs: new Set(runs), label } : undefined;
    this.render();
  }

  /** Only the runs with problems (Details on a dataset's problems), their Problems column shown. */
  private problemsOnly = false;

  showProblems(): void {
    this.problemsOnly = true;
    this.shownColumns.set("Problems", true);
    this.render();
  }

  private table(): HTMLElement {
    const box = el("div", "dataset-table-box");
    // Problems of the dataset as a whole (no run's): a small banner over the table.
    const wide = datasetProblems(this.report);
    if (wide.length) {
      const banner = el("div", "dataset-banner");
      banner.append(el("strong", "", "⚠ "), el("span", "", wide.join(" · ")));
      box.append(banner);
    }
    const bar = el("div", "qc-bar dataset-table-bar");
    // Runs ticked: Run pipeline… on them (the same menu as elsewhere), or Clear.
    const tickBar = el("div", "dataset-tickbar");
    const ticks = !!this.host.runOn;
    const headTick = el("input", "dataset-tick");
    headTick.type = "checkbox";
    headTick.title = "Tick every run shown (the filters' rows)";
    headTick.setAttribute("aria-label", "Tick every run shown");
    const tickedShown = () => this.shownKeys.filter((k) => this.ticked.has(k));
    const syncTicks = () => {
      const n = tickedShown().length;
      headTick.checked = n > 0 && n === this.shownKeys.length;
      headTick.indeterminate = n > 0 && n < this.shownKeys.length;
      for (const box of tbody.querySelectorAll<HTMLInputElement>("input.dataset-tick")) box.checked = this.ticked.has(box.dataset.run ?? "");
      tickBar.hidden = n === 0;
      if (!n) return tickBar.replaceChildren();
      const go = el("button", "run-head-button primary", `Run pipeline… on ${n} run${n === 1 ? "" : "s"}`);
      go.type = "button";
      go.title = `Choose a pipeline to run on the ${n} ticked run${n === 1 ? "" : "s"} (--include)`;
      go.addEventListener("click", () => this.host.runOn?.(tickedShown(), go));
      const clear = el("button", "run-copy", "Clear");
      clear.type = "button";
      clear.addEventListener("click", () => {
        this.ticked.clear();
        syncTicks();
      });
      tickBar.replaceChildren(el("span", "", `${n} ticked · `), go, clear);
    };
    headTick.addEventListener("change", () => {
      for (const k of this.shownKeys) {
        if (headTick.checked) this.ticked.add(k);
        else this.ticked.delete(k);
      }
      syncTicks();
    });
    tickBar.hidden = true;
    const search = el("input", "dataset-filter");
    search.type = "search";
    search.placeholder = "Search runs (any column)";
    search.value = this.filter;
    bar.append(search);
    if (this.only) {
      const chip = el("button", "dataset-filter-chip", `${this.only.label} · Show all ✕`);
      chip.type = "button";
      chip.title = "Show every run of the dataset";
      chip.addEventListener("click", () => this.restrictTo(undefined));
      bar.append(chip);
    }
    if (this.problemsOnly) {
      const chip = el("button", "dataset-filter-chip", "Runs with problems ✕");
      chip.type = "button";
      chip.title = "Show every run again";
      chip.addEventListener("click", () => {
        this.problemsOnly = false;
        this.render();
      });
      bar.append(chip);
    }
    const differing = el("span", "qc-count");
    // Columns empty for every run are left out unless asked for (Columns ▾).
    const all = [...COLUMNS, ...(this.host.extra?.columns ?? [])];
    const blank = (t: string) => !t.trim() || t.trim() === "—";
    const empty = new Set(all.filter((c) => this.rows.every((r) => blank(this.cellText(r, c)))));
    // What the runs can make: shown when they differ (each run alike says nothing per row).
    const abilitySig = (r: Row) => abilities(r.run).map((a) => `${a.label}${a.ok ? "+" : "-"}`).join();
    const same = new Set(this.rows.length > 0 && this.rows.every((r) => abilitySig(r) === abilitySig(this.rows[0])) ? ["Can run"] : []);
    const visible = all.filter((c) => this.shownColumns.get(c) ?? !(empty.has(c) || same.has(c)));
    const chooser = el("button", "run-head-button dataset-columns", "Columns ▾");
    chooser.type = "button";
    chooser.title = "Which columns show (those empty, or the same, for every run are hidden at first)";
    chooser.addEventListener("click", () => popupMenu(chooser, all.map((c) => [`${visible.includes(c) ? "✓ " : "\u2003"}${c}${empty.has(c) ? " (empty)" : same.has(c) ? " (same for every run)" : ""}`, () => {
      this.shownColumns.set(c, !visible.includes(c));
      this.render();
    }])));
    bar.append(differing, el("span", "run-head-gap"), chooser);
    const wrap = el("div", "dataset-table-wrap");
    const table = el("table", "dataset-table");
    table.setAttribute("aria-multiselectable", "true");
    const headRow = el("tr");
    const filterRow = el("tr", "dataset-filters");
    if (ticks) {
      const th = el("th", "dataset-tick-cell");
      th.append(headTick);
      headRow.append(th);
      filterRow.append(el("th", "dataset-tick-cell"));
    }
    for (const c of visible) {
      const th = el("th", "", c);
      th.tabIndex = 0;
      th.title = `Sort by ${c}`;
      if (this.sort.column === c) th.append(el("span", "dataset-sort", this.sort.up ? " ▲" : " ▼"));
      const sortBy = () => {
        this.sort = { column: c, up: this.sort.column === c ? !this.sort.up : true };
        this.render();
      };
      th.addEventListener("click", sortBy);
      th.addEventListener("keydown", (e) => { if (e.key === "Enter") sortBy(); });
      headRow.append(th);
      const cell = el("th");
      const input = el("input", "dataset-column-filter");
      input.type = "search";
      input.size = 4;
      input.placeholder = "";
      input.title = `Filter ${c}: text, or a number compared ("> 0.1", "< 3")`;
      input.setAttribute("aria-label", `Filter ${c}`);
      input.value = this.columnFilters.get(c) ?? "";
      input.addEventListener("input", () => {
        this.columnFilters.set(c, input.value);
        fill();
      });
      cell.append(input);
      filterRow.append(cell);
    }
    const thead = el("thead");
    thead.append(headRow, filterRow);
    const tbody = el("tbody");
    this.tbody = tbody;
    const most = this.majority();
    const open = (key: string) => (this.host.openRow ? this.host.openRow(key) : this.selectRun(key));
    const fill = () => {
      const words = this.filter.toLowerCase().split(/\s+/).filter(Boolean);
      let odd = 0;
      const rows = this.sorted(this.rows).filter((r) => {
        if (this.problemsOnly && !r.problems.length) return false;
        if (this.only && !this.only.runs.has(r.run.key)) return false;
        for (const [c, f] of this.columnFilters) if (!this.passes(r, c, f)) return false;
        const text = [r.run.key, r.subject, r.session, r.acq, r.runNumber, ...Object.values(r.cells), r.results ?? "", ...r.problems, ...Object.values(this.host.extra?.values(r.run.key) ?? {})].join(" ").toLowerCase();
        return words.every((w) => text.includes(w));
      });
      tbody.replaceChildren(...rows.map((r) => {
        const tr = el("tr");
        tr.dataset.run = r.run.key;
        const differs = this.rows.length > 2 && COMPARED.some((c) => r.cells[c] !== most[c] && r.cells[c] !== "…");
        if (differs) {
          tr.className = "differs";
          odd++;
        }
        tr.title = `${r.run.key.replace(/_/g, " · ")}\nClick: its images above (again: every run's) · Ctrl/Shift-click: several runs' tiles · ↑ ↓: the next run`;
        tr.tabIndex = 0;
        const more = this.host.extra?.values(r.run.key) ?? {};
        if (ticks) {
          const td = el("td", "dataset-tick-cell");
          const box = el("input", "dataset-tick");
          box.type = "checkbox";
          box.dataset.run = r.run.key;
          box.checked = this.ticked.has(r.run.key);
          box.title = "Tick to run a pipeline on it (apart from the rows chosen for the viewer)";
          box.setAttribute("aria-label", `Tick ${r.run.key}`);
          // Ticking never chooses the row.
          td.addEventListener("click", (e) => {
            e.stopPropagation();
            if (e.target !== box) box.click();
          });
          box.addEventListener("change", () => {
            if (box.checked) this.ticked.add(r.run.key);
            else this.ticked.delete(r.run.key);
            syncTicks();
          });
          td.append(box);
          tr.append(td);
        }
        for (const c of visible) {
          let td: HTMLElement;
          if (COMPARED.includes(c)) td = el("td", this.rows.length > 2 && r.cells[c] !== most[c] && r.cells[c] !== "…" ? "odd" : "", r.cells[c]);
          else if (c === "Results") td = el("td", r.results === "failed" ? "bad" : "", r.results === "done" ? "✓" : r.results === "failed" ? "✗" : "");
          else if (c === "Mask") td = el("td", "mark", r.mask ? "●" : "");
          else if (c === "Problems") {
            td = el("td", r.problems.length ? "bad dataset-problems" : "", r.problems.length ? `⚠ ${r.problems.length === 1 ? r.problems[0] : `${r.problems.length} problems`}` : "");
            if (r.problems.length) td.title = r.problems.map((p) => `⚠ ${p}`).join("\n");
          } else if (c === "Can run") {
            td = el("td", "dataset-abilities");
            for (const a of abilities(r.run)) {
              const chip = el("span", `dataset-ability${a.ok ? " ok" : ""}`, a.ok ? `✓ ${a.label}` : a.label);
              chip.title = a.note;
              td.append(chip);
            }
          } else if (c in more) td = el("td", c === "Status" && /failed|interrupted/.test(more[c]) ? "bad" : "", more[c]);
          else td = el("td", "", this.cellText(r, c));
          // Long text (the scanner, the protocol): cut, in full on hover.
          if (c !== "Can run" && (td.textContent ?? "").length > 24) {
            td.classList.add("long");
            td.title ||= td.textContent ?? "";
          }
          tr.append(td);
        }
        const key = r.run.key;
        if (this.host.onSelect) tr.addEventListener("click", (e) => this.choose(key, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "only"));
        else tr.addEventListener("click", () => open(key));
        tr.addEventListener("contextmenu", (e) => {
          if (!this.host.context) return;
          e.preventDefault();
          this.host.context(key, tr);
        });
        tr.addEventListener("mouseenter", () => this.host.hover?.(key));
        tr.addEventListener("mouseleave", () => this.host.hover?.(undefined));
        tr.addEventListener("keydown", (e) => {
          if (e.key === "Enter") return this.host.onSelect ? this.choose(key, "only", false) : open(key);
          if (e.key === "Escape" && this.host.onSelect) return this.clearSelection();
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          const next = (e.key === "ArrowDown" ? tr.nextElementSibling : tr.previousElementSibling) as HTMLElement | null;
          if (!next?.dataset.run) return;
          next.focus();
          if (this.host.onSelect) this.choose(next.dataset.run, e.shiftKey ? "range" : "only");
        });
        return tr;
      }));
      this.shownKeys = rows.map((r) => r.run.key);
      // Rows filtered out are not selected.
      this.picked.setShown(this.shownKeys);
      this.marks();
      differing.textContent = `${rows.length} of ${this.rows.length} runs${odd ? ` · ${odd} differ from most` : ""}`;
      this.host.onRows?.(this.shownKeys);
      this.host.onSelect?.(this.selection);
      syncTicks();
    };
    search.addEventListener("input", () => {
      this.filter = search.value;
      fill();
    });
    this.refill = fill;
    fill();
    table.append(thead, tbody);
    wrap.append(table);
    box.append(bar, tickBar, wrap);
    // A click on the panel's empty space (not a row, the header, a filter or the toolbar): no row
    // chosen, every run again (as ← All runs or Esc).
    box.addEventListener("click", (e) => {
      if (!this.host.onSelect || !this.selection.length) return;
      if ((e.target as HTMLElement).closest("tbody tr, thead, input, button, select, label, .qc-bar, .dataset-banner")) return;
      this.clearSelection();
    });
    return box;
  }

  // A run's detail.

  private detail(key: string): HTMLElement {
    const files = runFiles(this.host.vfs, this.bids, key);
    const row = this.rows.find((r) => r.run.key === key);
    const box = el("div", "dataset-detail");
    const chips = el("div", "dataset-chips");
    const echoes = Math.max(files.magnitude.length, files.phase.length);
    let echo = 0;
    let part: "magnitude" | "phase" = "magnitude";
    const viewer = layeredView();
    this.viewer = viewer;
    const show = async () => {
      for (const c of chips.querySelectorAll<HTMLButtonElement>("button[data-echo]")) c.classList.toggle("on", Number(c.dataset.echo) === echo);
      for (const c of chips.querySelectorAll<HTMLButtonElement>("button[data-part]")) c.classList.toggle("on", c.dataset.part === part);
      const path = (part === "phase" ? files.phase : files.magnitude)[echo] ?? files.magnitude[echo] ?? files.phase[echo];
      if (!path) return;
      const bytes = await this.host.vfs.load(path);
      viewer.set([{ name: path.split("/").pop()!, bytes, ...layerStyle(part === "phase" ? "phase" : "magnitude", false) }]);
      info.replaceChildren(...this.sidecarRows(path));
    };
    for (const p of ["magnitude", "phase"] as const) {
      if (!(p === "phase" ? files.phase : files.magnitude).length) continue;
      const b = el("button", "dataset-chip", p === "phase" ? "Phase" : "Magnitude");
      b.type = "button";
      b.dataset.part = p;
      b.addEventListener("click", () => {
        part = p;
        void show();
      });
      chips.append(b);
    }
    chips.append(el("span", "dataset-chips-gap"));
    for (let i = 0; i < echoes; i++) {
      const te = row?.run.echo_times_s[i];
      const b = el("button", "dataset-chip", `Echo ${i + 1}${te !== undefined ? ` · ${fmt(te * 1000)} ms` : ""}`);
      b.type = "button";
      b.dataset.echo = String(i);
      b.addEventListener("click", () => {
        echo = i;
        void show();
      });
      chips.append(b);
    }
    const stage = el("div", "dataset-stage");
    stage.append(viewer.element);
    const side = el("div", "dataset-side");
    const info = el("div", "dataset-info");
    side.append(el("h3", "", "Sidecar"), info);
    if (row) {
      const facts = el("dl", "dataset-facts");
      for (const c of COMPARED) {
        if (!row.cells[c]) continue;
        facts.append(el("dt", "", c), el("dd", "", row.cells[c]));
      }
      side.prepend(el("h3", "", "Acquisition"), facts);
      if (row.problems.length) {
        const list = el("ul", "dataset-problems");
        list.append(...row.problems.map((p) => el("li", "", p)));
        side.prepend(el("h3", "", "Validation"), list);
      }
    }
    const main = el("div", "dataset-main");
    main.append(chips, stage);
    box.append(main, side);
    requestAnimationFrame(() => {
      viewer.shown?.();
      void show();
    });
    return box;
  }

  private sidecarRows(path: string): HTMLElement[] {
    const side = sidecar(this.host.vfs, path);
    const json = path.replace(NIFTI, ".json");
    if (!side) return [el("p", "muted", "No sidecar.")];
    const list = el("dl", "dataset-facts");
    for (const [k, v] of Object.entries(side)) {
      if (v === null || typeof v === "object") continue;
      list.append(el("dt", "", k), el("dd", "", String(v)));
    }
    const open = el("button", "run-hint-link", json.split("/").pop()!);
    open.type = "button";
    open.addEventListener("click", () => this.host.openFile(json));
    return [open, list];
  }

  shown(): void {
    this.viewer?.shown?.();
  }

  dispose(): void {
    this.observer?.disconnect();
    this.viewer?.dispose?.();
    this.volumes.clear();
  }
}
