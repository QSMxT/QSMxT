/**
 * The Dataset view's runs table: a row per run with its acquisition (echoes, TEs, field strength,
 * B0 direction, matrix, voxel size, protocol, scanner), whether it has results, a custom mask,
 * what it can make and its validation problems, sortable and filterable (values that differ from
 * most runs stand out), and the selection (a checkbox per row) that Run pipeline… and Open act on.
 * Also the helpers the view reads a run's files and facts with.
 */
import { Gunzip } from "fflate";
import type { View } from "../app/viewers.ts";
import { customMasks } from "./datamodel.ts";
import { echoOf as echoNumber, runFolder } from "../model/bids.ts";
import { tableUi, type TableUi } from "../store/ui.ts";
import type { ValidateReport } from "./recognise.ts";
import { popupMenu } from "./runhead.ts";
import { abilities, abilitiesText, datasetProblems, runProblems } from "./capabilities.ts";
import { Selection } from "./selection.ts";
import { revealIn } from "../app/scroll.ts";
import type { FileNode, Vfs } from "./vfs.ts";
import { el } from "../app/dom.ts";

type Run = ValidateReport["runs"][number];

/** A multi-orientation group's row: its key, name, members (keys, and as people read them) and method. */
export interface GroupRow {
  key: string;
  label: string;
  memberKeys: string[];
  members: string;
  method: string;
}

export { tableUi, type TableUi };

export interface DatasetViewHost {
  /** Each run's result in the plain results folder (QSMxT's status). */
  results?(): Map<string, "done" | "failed">;
  /** The table's state, kept by the host across tables (else its own). */
  ui?: TableUi;
  vfs: Vfs;
  /** Opens a file (a sidecar) in the editor. */
  openFile(path: string): void;
  /** More columns (a results set's): their names, each run's values, and how they sort. */
  extra?: { columns: string[]; values(run: string): Record<string, string>; sortKey?(run: string, column: string): number | undefined };
  /** A row's double-click or Enter (default: the run's inputs here). */
  openRow?(run: string): void;
  /** The rows shown (filtered, in the table's order), after each change. */
  onRows?(runs: string[]): void;
  /** The rows selected (click, Ctrl/Shift-click, a drag over rows, ↑ ↓, the checkboxes), after each change. */
  onSelect?(runs: string[]): void;
  /** Opens runs (a double-click or Enter: the selection, or the row alone when it is not in it). */
  open?(runs: string[]): void;
  /** A row hovered (undefined: none). */
  hover?(run: string | undefined): void;
  /** A row's right-click: that run's menu at the row. */
  context?(run: string, anchor: HTMLElement, at: MouseEvent): void;
  /** Run pipeline… on the selected runs (the checkbox column shows only with this). */
  runOn?(runs: string[], anchor: HTMLElement): void;
  /**
   * The multi-orientation groups to list below the runs (COSMOS or STI over several of them): a
   * row each, marked as a group, with its members. Never selected, ticked or run: a double-click
   * or Enter opens it (`open`), a right-click its menu (`context`).
   */
  groups?(): GroupRow[];
}


const NIFTI = /\.nii(\.gz)?$/i;

/** A run's input files: its magnitude and phase images, by echo. */
interface RunFiles {
  magnitude: string[];
  phase: string[];
}

function echoOf(path: string): number {
  return echoNumber(path) ?? 1;
}

/** Run `key`'s images in `bids` (its anat folder's files with every entity of the key). */
export function runFiles(vfs: Vfs, bids: string, key: string): RunFiles {
  const dir = runFolder(bids, key);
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
/** At most this many runs, all seen at a glance: no search or column filters offered (unless in use). */
const FEW_RUNS = 3;

const SEARCH_ICON = '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>';
const FILTER_ICON = '<path d="M4 5h16l-6.2 7.4V19l-3.6-1.8v-4.8z"/>';

/** A small button showing an icon (its label as its tooltip and accessible name). */
function iconButton(paths: string, label: string): HTMLButtonElement {
  const b = el("button", "dataset-tool");
  b.type = "button";
  b.title = label;
  b.setAttribute("aria-label", label);
  b.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
  return b;
}

/** "1 run", "4 runs". */
function plural(n: number): string {
  return `${n} run${n === 1 ? "" : "s"}`;
}

const COLUMNS = ["Subject", "Session", "Acq", "Run", ...COMPARED, "Results", "Mask", "Can run", "Problems"];

export class DatasetView implements View {
  readonly element = el("div", "run-view dataset-view");
  private readonly body = el("div", "dataset-body");
  private rows: Row[] = [];
  /** What the table remembers (the rows selected, filters, sort, columns): its host's,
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

  constructor(private readonly host: DatasetViewHost, readonly bids: string, private readonly report: ValidateReport) {
    this.ui = host.ui ?? tableUi();
    this.element.append(this.body);
    this.rows = this.buildRows();
    this.render();
    void this.addHeaders();
  }

  /** The table (the Dataset view's runs table). */
  tableOnly(): HTMLElement {
    return this.body;
  }

  /** The table's controls (search, count, column filters, Run pipeline…, Columns ▾), for its host's bar. */
  tools(): HTMLElement {
    return this.toolsEl;
  }

  /** Opens the search box and focuses it (the "/" key), when the table has one. */
  openSearch: () => void = () => {};

  private readonly toolsEl = el("div", "run-table-tools dataset-tools");
  /** The search box opened (kept across the table drawn again), and the column filters' row. */
  private searchOpen = false;
  private filtersOpen = false;

  private buildRows(): Row[] {
    const results = this.host.results?.() ?? new Map<string, "done" | "failed">();
    const masks = customMasks(this.host.vfs, this.bids);
    return this.report.runs.map((run) => {
      const tokens = run.key.split("_");
      const entity = (p: string) => tokens.find((t) => t.startsWith(`${p}-`))?.slice(p.length + 1) ?? "";
      // QSMxT's report says what the sidecars and headers do (`dataset.inspect`); an older one, read here.
      const told = run.protocol !== undefined || run.scanner !== undefined;
      const files = told ? undefined : runFiles(this.host.vfs, this.bids, run.key);
      const side = files ? sidecar(this.host.vfs, files.magnitude[0] ?? files.phase[0] ?? "") ?? {} : {};
      const text = (k: string) => (typeof side[k] === "string" ? (side[k] as string) : "");
      const scanner = told ? run.scanner ?? "" : [text("Manufacturer"), text("ManufacturersModelName")].filter(Boolean).join(" ");
      const b0 = run.b0_direction;
      const cells: Record<string, string> = {
        Echoes: String(run.echoes),
        "TE (ms)": run.echo_times_s.map((t) => fmt(t * 1000)).join(", "),
        "Field (T)": run.field_strength_t ? fmt(run.field_strength_t, 1) : "",
        "B0 direction": b0 ? `(${b0.map((x) => fmt(Math.abs(x) < 0.005 ? 0 : x)).join(", ")})` : "…",
        Matrix: run.dims.slice(0, 3).join(" × "),
        "Voxel (mm)": run.voxel_size_mm ? run.voxel_size_mm.map((x) => fmt(x)).join(" × ") : "",
        Protocol: told ? run.protocol ?? "" : text("ProtocolName") || text("SeriesDescription"),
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
    if (this.rows.every((r) => r.run.b0_direction)) return;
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
    this.render();
  }

  private render(): void {
    this.body.replaceChildren(this.table());
  }

  /**
   * Made again in place (what the host's columns show changed: another reconstruction, results
   * that arrived): the rows' results and masks read again, the columns chosen again; the
   * selection, ticks, filters, sort and the headers already read stay.
   */
  rerender(): void {
    const results = this.host.results?.() ?? new Map<string, "done" | "failed">();
    const masks = customMasks(this.host.vfs, this.bids);
    for (const r of this.rows) {
      r.results = results.get(r.run.key);
      r.mask = masks.has(r.run.key);
    }
    const scroll = this.body.querySelector(".dataset-table-wrap")?.scrollTop ?? 0;
    this.render();
    const wrap = this.body.querySelector(".dataset-table-wrap");
    if (wrap) wrap.scrollTop = scroll;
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

  /** A multi-orientation group's row shown as chosen (its image above): never in the selection. */
  private groupChosen: string | undefined;

  /** Selects run `run` (a tile's click): alone, or added/removed (Ctrl), or a range (Shift). A
   * group (no run's row) is never selected: its row is marked, and no run is selected. */
  choose(run: string, mode: "only" | "toggle" | "range" = "only", quiet = false): void {
    if (!this.rows.some((r) => r.run.key === run)) {
      this.groupChosen = run;
      this.picked.clear();
      this.marks();
      if (!quiet) this.host.onSelect?.([]);
      return;
    }
    this.groupChosen = undefined;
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
    this.groupChosen = undefined;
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
      const on = tr.dataset.group ? tr.dataset.run === this.groupChosen : this.picked.has(tr.dataset.run ?? "");
      tr.classList.toggle("chosen", on);
      tr.setAttribute("aria-selected", String(on));
    }
    this.syncSelection();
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

  /** Selects `runs` (a marquee over the tiles): alone, or added to the selection (`add`). */
  selectMany(runs: string[], add = false): void {
    this.picked.select(runs, add);
    this.marks();
    this.host.onSelect?.(this.selection);
  }

  /** The runs a double-click, Enter or Open on `run` opens: the selection when it is in it, else it alone (selected). */
  openOn(run: string): string[] {
    if (!this.rows.some((r) => r.run.key === run)) return [run];
    if (!this.picked.has(run)) this.choose(run, "only");
    return this.selection;
  }

  /** The selection's toolbar items and the checkboxes, as the selection is now. */
  private syncSelection: () => void = () => {};

  /** Only these runs (a run going on some of them), with a chip saying so and Show all. */
  private only: { runs: Set<string>; label: string; cleared?: () => void } | undefined;

  /** Only `runs`, with a quiet chip (`label` · Show all); `cleared`: Show all was clicked. */
  restrictTo(runs: string[] | undefined, label = "", cleared?: () => void): void {
    const same = runs && this.only && runs.length === this.only.runs.size && runs.every((r) => this.only!.runs.has(r)) && label === this.only.label;
    if (same || (!runs && !this.only)) return;
    this.only = runs ? { runs: new Set(runs), label, cleared } : undefined;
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
    // The panel's bar (its host puts it beside the tabs): search, the count, the column filters'
    // toggle, Run pipeline… and Columns ▾. A few runs are seen at a glance: search and the filters
    // come with more (or while one is in use), the checkboxes with two or more.
    const total = this.rows.length;
    const searchable = total > FEW_RUNS;
    const ticks = !!this.host.runOn && total > 1;
    const selBar = el("span", "dataset-selbar");
    const headTick = el("input", "dataset-tick");
    headTick.type = "checkbox";
    headTick.title = "Select every run shown (the filters' rows)";
    headTick.setAttribute("aria-label", "Select every run shown");
    this.syncSelection = () => {
      const n = this.selection.length;
      const shown = this.shownKeys.length;
      headTick.checked = n > 0 && n === shown;
      headTick.indeterminate = n > 0 && n < shown;
      for (const box of this.tbody?.querySelectorAll<HTMLInputElement>("input.dataset-tick") ?? []) box.checked = this.picked.has(box.dataset.run ?? "");
      const parts: HTMLElement[] = [];
      if (this.host.runOn) {
        // Nothing selected: every run shown (all, or the filters' rows).
        const filtered = shown !== total;
        const on = n && n !== total ? ` on ${n} selected` : !n && filtered && shown ? ` on ${shown} shown` : "";
        const go = el("button", "run-head-button primary", `Run pipeline…${on}`);
        go.type = "button";
        go.disabled = !n && !shown;
        go.title = n ? `Choose a pipeline to run on the ${plural(n)} selected (--include)` : filtered ? `Choose a pipeline to run on the ${plural(shown)} shown (the filters' rows, --include)` : "Choose a pipeline to run on every run of the dataset";
        go.addEventListener("click", () => this.host.runOn?.(n ? this.selection : filtered ? [...this.shownKeys] : [], go));
        parts.push(go);
      }
      if (n) {
        const clear = el("button", "run-copy dataset-clear", "✕");
        clear.type = "button";
        clear.title = `Clear the selection (${n} selected; Esc)`;
        clear.setAttribute("aria-label", "Clear the selection");
        clear.addEventListener("click", () => this.clearSelection());
        parts.push(clear);
      }
      selBar.replaceChildren(...parts);
    };
    headTick.addEventListener("change", () => {
      if (headTick.checked) this.picked.all();
      else this.picked.clear();
      this.marks();
      this.host.onSelect?.(this.selection);
    });
    const chips: HTMLElement[] = [];
    if (this.only) {
      const chip = el("button", "dataset-filter-chip", `${this.only.label} · Show all ✕`);
      chip.type = "button";
      chip.title = "Show every run of the dataset";
      chip.addEventListener("click", () => {
        const cleared = this.only?.cleared;
        this.restrictTo(undefined);
        cleared?.();
      });
      chips.push(chip);
    }
    if (this.problemsOnly) {
      const chip = el("button", "dataset-filter-chip", "Runs with problems ✕");
      chip.type = "button";
      chip.title = "Show every run again";
      chip.addEventListener("click", () => {
        this.problemsOnly = false;
        this.render();
      });
      chips.push(chip);
    }
    // Search: a button that opens into the box (or "/"), open while it has text.
    const search = el("input", "dataset-filter");
    search.type = "search";
    search.placeholder = "Search runs";
    search.title = "Search runs: words found in any column";
    search.setAttribute("aria-label", "Search runs");
    search.value = this.filter;
    const searchButton = iconButton(SEARCH_ICON, "Search runs (/)");
    const showSearch = (open: boolean) => {
      this.searchOpen = open;
      search.hidden = !open;
      searchButton.hidden = open || (!searchable && !this.filter);
    };
    showSearch(this.searchOpen || !!this.filter);
    this.openSearch = () => {
      if (searchButton.hidden && search.hidden) return;
      showSearch(true);
      search.focus();
      search.select();
    };
    searchButton.addEventListener("click", () => this.openSearch());
    search.addEventListener("blur", () => { if (!search.value) showSearch(false); });
    search.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (search.value) {
        search.value = this.filter = "";
        fill();
      }
      search.blur();
    });
    const differing = el("span", "dataset-count");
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
    // The column filters: a row under the headers, shown by the funnel, and always while one is in use.
    const filterRow = el("tr", "dataset-filters");
    const funnel = iconButton(FILTER_ICON, "Filter by column");
    const badge = el("span", "dataset-tool-badge");
    funnel.append(badge);
    const inUse = () => [...this.columnFilters.values()].filter((f) => f.trim()).length;
    const syncFilters = () => {
      const k = inUse();
      filterRow.hidden = !this.filtersOpen && !k;
      funnel.hidden = !searchable && !k;
      funnel.classList.toggle("on", !filterRow.hidden);
      funnel.setAttribute("aria-pressed", String(!filterRow.hidden));
      badge.textContent = k ? String(k) : "";
      funnel.title = k ? `${k} column filter${k === 1 ? "" : "s"} in use: click to clear` : filterRow.hidden ? "Filter by column" : "Hide the column filters";
      funnel.setAttribute("aria-label", funnel.title);
    };
    funnel.addEventListener("click", () => {
      if (inUse()) {
        this.columnFilters.clear();
        for (const input of filterRow.querySelectorAll("input")) input.value = "";
        this.filtersOpen = false;
        fill();
      } else this.filtersOpen = !this.filtersOpen;
      syncFilters();
      if (this.filtersOpen) filterRow.querySelector("input")?.focus();
    });
    this.toolsEl.replaceChildren(...chips, searchButton, search, differing, funnel, selBar, chooser);
    const wrap = el("div", "dataset-table-wrap");
    const table = el("table", "dataset-table");
    table.setAttribute("aria-multiselectable", "true");
    const headRow = el("tr");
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
        // Kept open while typed in (clearing the last filter does not hide the box being typed in).
        this.filtersOpen = true;
        fill();
        syncFilters();
      });
      cell.append(input);
      filterRow.append(cell);
    }
    const thead = el("thead");
    thead.append(headRow, filterRow);
    const tbody = el("tbody");
    this.tbody = tbody;
    const most = this.majority();
    const open = (key: string) => this.host.openRow?.(key);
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
        tr.title = `${r.run.key.replace(/_/g, " · ")}\nClick: select · Ctrl/Shift-click or drag: several · double-click or Enter: open · ↑ ↓: the next run`;
        tr.tabIndex = 0;
        const more = this.host.extra?.values(r.run.key) ?? {};
        if (ticks) {
          const td = el("td", "dataset-tick-cell");
          const box = el("input", "dataset-tick");
          box.type = "checkbox";
          box.dataset.run = r.run.key;
          box.checked = this.picked.has(r.run.key);
          box.title = "Select (with the others selected)";
          box.setAttribute("aria-label", `Select ${r.run.key}`);
          // The checkbox adds to (or takes from) the selection.
          td.addEventListener("pointerdown", (e) => e.stopPropagation());
          td.addEventListener("click", (e) => {
            e.stopPropagation();
            e.preventDefault();
            this.choose(r.run.key, "toggle");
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
        if (this.host.onSelect) {
          tr.addEventListener("click", (e) => {
            // The end of a drag over rows has selected already.
            if (dragged) return void (dragged = false);
            this.choose(key, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "only");
          });
          tr.addEventListener("dblclick", () => this.host.open?.(this.openOn(key)));
        } else tr.addEventListener("click", () => open(key));
        tr.addEventListener("contextmenu", (e) => {
          if (!this.host.context) return;
          e.preventDefault();
          // The menu acts on the selection: a row outside it is selected first.
          if (this.host.onSelect && !this.picked.has(key)) this.choose(key, "only");
          this.host.context(key, tr, e);
        });
        tr.addEventListener("mouseenter", () => this.host.hover?.(key));
        tr.addEventListener("mouseleave", () => this.host.hover?.(undefined));
        tr.addEventListener("keydown", (e) => {
          if (e.key === "Enter") return this.host.onSelect ? this.host.open?.(this.openOn(key)) : open(key);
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
      // The multi-orientation groups of the runs shown: a row each, below them, marked as a group.
      const shownRuns = new Set(rows.map((r) => r.run.key));
      for (const g of this.host.groups?.() ?? []) {
        if (g.memberKeys.length && !g.memberKeys.some((m) => shownRuns.has(m))) continue;
        if (!words.every((w) => `${g.key} ${g.label} ${g.members}`.toLowerCase().includes(w))) continue;
        tbody.append(this.groupRow(g, visible, ticks));
      }
      this.shownKeys = rows.map((r) => r.run.key);
      // Rows filtered out are not selected.
      this.picked.setShown(this.shownKeys);
      this.marks();
      differing.textContent = rows.length === total ? plural(total) : `${rows.length} of ${plural(total)}`;
      differing.title = odd ? `${odd} differ from most (marked in the table)` : "";
      this.host.onRows?.(this.shownKeys);
      this.host.onSelect?.(this.selection);
      this.syncSelection();
    };
    search.addEventListener("input", () => {
      this.filter = search.value;
      fill();
    });
    this.refill = fill;
    fill();
    syncFilters();
    table.append(thead, tbody);
    wrap.append(table);
    box.append(wrap);
    // A drag over rows selects them (from the row pressed to the one under the pointer; with
    // Ctrl or Shift, added to the selection).
    let drag: { from: string; add: boolean; base: string[] } | undefined;
    let dragged = false;
    let dragEnded = false;
    const endDrag = () => {
      if (drag && dragged) {
        dragEnded = true;
        setTimeout(() => (dragEnded = false), 0);
        this.host.onSelect?.(this.selection);
      }
      drag = undefined;
    };
    tbody.addEventListener("pointerdown", (e) => {
      const tr = (e.target as HTMLElement).closest<HTMLElement>("tr[data-run]:not([data-group])");
      if (!this.host.onSelect || e.button !== 0 || !tr || (e.target as HTMLElement).closest("input, button, a")) return;
      drag = { from: tr.dataset.run!, add: e.ctrlKey || e.metaKey || e.shiftKey, base: this.selection };
      dragged = false;
      addEventListener("pointerup", endDrag, { once: true });
    });
    tbody.addEventListener("pointerover", (e) => {
      if (!drag || !(e.buttons & 1)) return;
      const tr = (e.target as HTMLElement).closest<HTMLElement>("tr[data-run]:not([data-group])");
      const to = tr?.dataset.run;
      if (!to || (to === drag.from && !dragged)) return;
      const [i, j] = [this.shownKeys.indexOf(drag.from), this.shownKeys.indexOf(to)].sort((a, b) => a - b);
      if (i < 0) return;
      dragged = true;
      document.getSelection()?.removeAllRanges();
      this.picked.select([...(drag.add ? drag.base : []), ...this.shownKeys.slice(i, j + 1)]);
      this.marks();
    });

    // A click on the panel's empty space (not a row, the header, a filter or the toolbar): no row
    // chosen, every run again (as ← All runs or Esc).
    box.addEventListener("click", (e) => {
      // The click that ends a drag over rows (on the table body) is not a click on empty space.
      if (dragEnded) return void (dragEnded = false);
      if (!this.host.onSelect || !this.selection.length) return;
      if ((e.target as HTMLElement).closest("tbody tr, thead, input, button, select, label, .dataset-banner")) return;
      this.clearSelection();
    });
    return box;
  }

  /**
   * A multi-orientation group's row: its subject and session, then one cell across the acquisition
   * columns naming it and its members, then the results columns (status, time) as a run's. No
   * checkbox: it is never selected or run.
   */
  private groupRow(g: GroupRow, visible: string[], ticks: boolean): HTMLElement {
    const tr = el("tr", "dataset-group");
    tr.dataset.run = g.key;
    tr.dataset.group = g.method;
    tr.tabIndex = 0;
    tr.title = `${g.label}: a multi-orientation group, made from ${g.members}\nDouble-click or Enter: open its image · it is not a run: it is never selected or run on its own`;
    if (ticks) tr.append(el("td", "dataset-tick-cell"));
    const tokens = g.key.split("_");
    const entity = (p: string) => tokens.find((t) => t.startsWith(`${p}-`))?.slice(p.length + 1) ?? "";
    const more = this.host.extra?.values(g.key) ?? {};
    let spanned: HTMLTableCellElement | undefined;
    for (const c of visible) {
      if (c === "Subject" || c === "Session") {
        tr.append(el("td", "", entity(c === "Subject" ? "sub" : "ses")));
        spanned = undefined;
      } else if (c in more) {
        tr.append(el("td", c === "Status" && /failed|interrupted/.test(more[c]) ? "bad" : "", more[c]));
        spanned = undefined;
      } else if (spanned) spanned.colSpan++;
      else {
        spanned = el("td", "dataset-group-cell");
        spanned.append(el("span", "dataset-group-badge", g.method), el("span", "", ` ${g.label.replace(/^[^·]*·\s*/, "")} · from ${g.members}`));
        tr.append(spanned);
      }
    }
    tr.addEventListener("click", () => this.choose(g.key, "only"));
    tr.addEventListener("dblclick", () => this.host.open?.([g.key]));
    tr.addEventListener("contextmenu", (e) => {
      if (!this.host.context) return;
      e.preventDefault();
      this.choose(g.key, "only");
      this.host.context(g.key, tr, e);
    });
    tr.addEventListener("mouseenter", () => this.host.hover?.(g.key));
    tr.addEventListener("mouseleave", () => this.host.hover?.(undefined));
    tr.addEventListener("keydown", (e) => {
      if (e.key === "Enter") this.host.open?.([g.key]);
      if (e.key === "Escape" && this.host.onSelect) this.clearSelection();
    });
    if (g.key === this.groupChosen) tr.classList.add("chosen");
    return tr;
  }

  dispose(): void {
    clearTimeout(this.refreshTimer);
  }
}
