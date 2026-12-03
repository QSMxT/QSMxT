/**
 * The results view's Analysis tab: QSMxT's per-structure statistics (segmentation on), from the
 * dataset table `desc-segmentation_stats.tsv` (every run's rows with its BIDS entities) or each
 * run's `anat/*_desc-segmentation_stats.tsv`.
 *
 * Plots (a dot per run per structure) and a Table (per structure), driven by the Data view's
 * runs table; comparing reconstructions, one colour (and column) each. Export: CSV, and the chart
 * (SVG or PNG), as the server's policy allows.
 *
 * Without segmentation: where to turn it on in the TUI.
 */
import type { RunState } from "./runview.ts";
import type { Vfs } from "./vfs.ts";

export interface AnalysisHost {
  vfs: Vfs;
  /** Opens the TUI on a Reconstruction section. */
  tuiSection?(section: string): void;
  /** Chooses run `run` (a dot's click). */
  openRun(run: string): void;
  /** Saves bytes as a file (refused when downloads are off). */
  save(bytes: Uint8Array, name: string, type: string): void;
}

interface Row {
  run: string;
  map: string;
  unit: string;
  name: string;
  n_voxels: number;
  n_valid: number;
  volume_mm3: number;
  mean: number;
  sd: number;
  median: number;
  p5: number;
  p95: number;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

const NS = "http://www.w3.org/2000/svg";
function svg<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>, text = ""): SVGElementTagNameMap[K] {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  if (text) e.textContent = text;
  return e;
}

/** A TSV's rows as objects by column name. */
function parse(text: string): Record<string, string>[] {
  const lines = text.split("\n").filter(Boolean);
  const head = (lines.shift() ?? "").split("\t");
  return lines.map((l) => Object.fromEntries(l.split("\t").map((v, i) => [head[i], v])));
}

/** The run a group row belongs to, among `runs`, from its entities. */
function runOf(r: Record<string, string>, runs: string[]): string {
  const want = [`sub-${r.subject}`, r.session && `ses-${r.session}`, r.acquisition && `acq-${r.acquisition}`, r.reconstruction && `rec-${r.reconstruction}`, r.inversion && `inv-${r.inversion}`, r.run && `run-${r.run}`].filter(Boolean) as string[];
  return runs.find((k) => want.every((t) => k.split("_").includes(t))) ?? want.join("_");
}

/** Every row of the results' statistics. */
export function readStats(vfs: Vfs, state: RunState): Row[] {
  const num = (v: string | undefined) => (v === undefined || v === "" ? NaN : Number(v));
  const toRow = (r: Record<string, string>, run: string): Row => ({
    run, map: r.map, unit: r.unit, name: r.name, n_voxels: num(r.n_voxels), n_valid: num(r.n_valid), volume_mm3: num(r.volume_mm3),
    mean: num(r.mean), sd: num(r.sd), median: num(r.median), p5: num(r.p5), p95: num(r.p95),
  });
  const read = (path: string) => {
    try {
      return new TextDecoder().decode(vfs.readFile(path));
    } catch {
      return undefined;
    }
  };
  const group = read(`${state.outputDir}/desc-segmentation_stats.tsv`);
  if (group) return parse(group).map((r) => toRow(r, runOf(r, state.runs)));
  // Each run's own table.
  const rows: Row[] = [];
  try {
    for (const [path] of vfs.walk(state.outputDir)) {
      if (!path.endsWith("_desc-segmentation_stats.tsv") || path.includes("/workflow/")) continue;
      const name = path.split("/").pop()!;
      const run = state.runs.find((k) => k.split("_").slice(0, -1).every((t) => name.includes(t))) ?? name;
      const text = read(path);
      if (text) rows.push(...parse(text).map((r) => toRow(r, run)));
    }
  } catch {}
  return rows;
}

/** The stats files, read first (they may not be in memory yet). */
export async function loadStats(vfs: Vfs, state: RunState): Promise<void> {
  const files: string[] = [];
  try {
    for (const [path] of vfs.walk(state.outputDir)) if (path.endsWith("segmentation_stats.tsv") && !path.includes("/workflow/")) files.push(path);
  } catch {}
  await Promise.all(files.map((f) => vfs.load(f).catch(() => undefined)));
}

const fmt = (v: number) => (Number.isFinite(v) ? (Math.abs(v) >= 100 ? v.toFixed(0) : Math.abs(v) >= 1 ? v.toFixed(2) : v.toPrecision(3)) : "");

/** One reconstruction's statistics in the panel: its state, name and colour. */
export interface StatsSource {
  state: RunState;
  name: string;
  colour: string;
}

/** What the Data view's runs table says: the runs it shows (filters), and those chosen. */
export interface RunsScope {
  runs: string[];
  chosen: string[];
}

/** Whether a reconstruction has per-structure statistics (segmentation and analysis on). */
export function hasStats(vfs: Vfs, state: RunState): boolean {
  if (vfs.exists(`${state.outputDir}/desc-segmentation_stats.tsv`)) return true;
  try {
    for (const [path] of vfs.walk(state.outputDir)) if (path.endsWith("_desc-segmentation_stats.tsv") && !path.includes("/workflow/")) return true;
  } catch {}
  return false;
}

const mean = (v: number[]) => v.reduce((a, b) => a + b, 0) / (v.length || 1);
const sd = (v: number[]) => (v.length > 1 ? Math.sqrt(v.reduce((a, b) => a + (b - mean(v)) ** 2, 0) / (v.length - 1)) : NaN);

/**
 * The Data view's Analysis: per-structure statistics of the active reconstruction (or, comparing,
 * of each), driven by the runs table. Plots: a dot per run per structure (the chosen runs
 * highlighted; comparing, coloured by reconstruction; a click chooses that run). Table: per
 * structure, the one chosen run's mean, SD and voxels, else the mean ± SD across the runs shown
 * (comparing: a column per reconstruction); sortable; Export CSV.
 */
export class AnalysisPanel {
  readonly element = el("div", "analysis");
  private rows = new Map<StatsSource, Row[]>();
  private map = "";
  private filter = "";
  private view: "plots" | "table" = "plots";
  private sort: { key: string; up: boolean } = { key: "name", up: true };
  private scope: RunsScope = { runs: [], chosen: [] };
  private chart: SVGSVGElement | undefined;

  constructor(private readonly host: AnalysisHost, private readonly sources: StatsSource[]) {
    this.element.append(el("p", "muted", "Reading the statistics…"));
    void Promise.all(sources.map((src) => loadStats(host.vfs, src.state))).then(() => {
      for (const src of sources) this.rows.set(src, readStats(host.vfs, src.state));
      const maps = [...new Set([...this.rows.values()].flat().map((r) => r.map))];
      this.map = maps.includes("Chimap") ? "Chimap" : maps[0] ?? "";
      this.render();
    });
  }

  /** The table's runs and selection changed. */
  setScope(scope: RunsScope): void {
    this.scope = scope;
    if (this.rows.size) this.refresh();
  }

  private all(): Row[] {
    return [...this.rows.values()].flat();
  }

  private render(): void {
    if (!this.all().length) {
      const p = el("p", "analysis-empty", "No per-structure statistics: these runs had no segmentation. ");
      if (this.host.tuiSection) {
        const go = el("button", "run-hint-link", "Turn on segmentation in the TUI");
        go.type = "button";
        go.addEventListener("click", () => this.host.tuiSection?.("Segmentation"));
        p.append(go, " to get a table per structure (and Analysis here) on the next run.");
      }
      this.element.replaceChildren(p);
      return;
    }
    const bar = el("div", "qc-bar");
    const tabs = el("div", "analysis-tabs");
    for (const [id, label] of [["plots", "Plots"], ["table", "Table"]] as const) {
      const b = el("button", `run-table-tab${this.view === id ? " on" : ""}`, label);
      b.type = "button";
      b.addEventListener("click", () => {
        this.view = id;
        this.render();
      });
      tabs.append(b);
    }
    const mapPick = el("select", "qc-output");
    mapPick.setAttribute("aria-label", "Map");
    for (const m of new Set(this.all().map((r) => r.map))) {
      const o = el("option", "", m);
      o.value = m;
      mapPick.append(o);
    }
    mapPick.value = this.map;
    mapPick.addEventListener("change", () => {
      this.map = mapPick.value;
      this.refresh();
    });
    const search = el("input", "dataset-filter");
    search.type = "search";
    search.placeholder = "Filter structures";
    search.value = this.filter;
    search.addEventListener("input", () => {
      this.filter = search.value;
      this.refresh();
    });
    this.count = el("span", "qc-count");
    bar.append(tabs, mapPick, search, this.count, el("span", "run-head-gap"));
    if (this.view === "table") {
      const csv = el("button", "datasets-bar-button quiet", "Export CSV");
      csv.type = "button";
      csv.title = "The table as shown, as a CSV file";
      csv.addEventListener("click", () => this.exportCsv());
      bar.append(csv);
    } else {
      const chart = el("button", "datasets-bar-button quiet", "Chart ▾");
      chart.type = "button";
      chart.addEventListener("click", () => this.exportChart());
      bar.append(chart);
    }
    this.body = el("div", "analysis-body");
    this.element.replaceChildren(bar, this.body);
    this.refresh();
  }

  private body = el("div");
  private count = el("span");

  /** The rows of the chosen map, the structures the filter leaves, the runs the table shows. */
  private visible(rows: Row[]): Row[] {
    const words = this.filter.toLowerCase().split(/\s+/).filter(Boolean);
    const runs = this.scope.runs.length ? new Set(this.scope.runs) : undefined;
    return rows.filter((r) => r.map === this.map && (!runs || runs.has(r.run)) && words.every((w) => r.name.toLowerCase().includes(w)));
  }

  private refresh(): void {
    const one = this.scope.chosen.length === 1 ? this.scope.chosen[0] : undefined;
    const runs = new Set(this.sources.flatMap((s) => this.visible(this.rows.get(s) ?? []).map((r) => r.run)));
    this.count.textContent = one ? one.replace(/_/g, " · ") : `${runs.size} run${runs.size === 1 ? "" : "s"}${this.scope.chosen.length > 1 ? ` · ${this.scope.chosen.length} chosen` : ""}`;
    if (this.view === "plots") {
      this.chart = this.strips();
      this.body.replaceChildren(this.chart);
    } else {
      this.chart = undefined;
      this.body.replaceChildren(this.table());
    }
  }

  /** Per structure: the chosen run's value (one chosen), else the mean ± SD across the runs shown. */
  private cells(src: StatsSource, name: string): { mean: number; sd: number; n: number; label: string } {
    const rows = this.visible(this.rows.get(src) ?? []).filter((r) => r.name === name);
    const one = this.scope.chosen.length === 1 ? this.scope.chosen[0] : undefined;
    if (one) {
      const r = rows.find((x) => x.run === one);
      return { mean: r?.mean ?? NaN, sd: r?.sd ?? NaN, n: r?.n_valid ?? NaN, label: r ? `${fmt(r.mean)} ± ${fmt(r.sd)}` : "" };
    }
    const chosen = this.scope.chosen.length > 1 ? rows.filter((r) => this.scope.chosen.includes(r.run)) : rows;
    const v = chosen.map((r) => r.mean).filter(Number.isFinite);
    const m = mean(v);
    const s = sd(v);
    return { mean: v.length ? m : NaN, sd: s, n: mean(chosen.map((r) => r.n_valid).filter(Number.isFinite)), label: v.length ? `${fmt(m)} ± ${fmt(s)}` : "" };
  }

  private table(): HTMLElement {
    const wrap = el("div", "dataset-table-wrap analysis-table");
    const t = el("table", "dataset-table");
    const one = this.scope.chosen.length === 1;
    const names = [...new Set(this.sources.flatMap((s) => this.visible(this.rows.get(s) ?? []).map((r) => r.name)))];
    const unit = this.all().find((r) => r.map === this.map)?.unit ?? "";
    const several = this.sources.length > 1;
    // Columns: the structure, then per reconstruction its mean, SD and voxels (one run) or mean ± SD
    // and runs' mean voxels (across runs).
    const cols: { key: string; label: string; value: (name: string) => number | string }[] = [{ key: "name", label: "Structure", value: (n) => n }];
    for (const src of this.sources) {
      const tag = several ? ` · ${src.name}` : "";
      cols.push({ key: `mean${tag}`, label: `${one ? "Mean" : "Mean of runs"} (${unit})${tag}`, value: (n) => this.cells(src, n).mean });
      cols.push({ key: `sd${tag}`, label: `${one ? "SD" : "SD across runs"}${tag}`, value: (n) => this.cells(src, n).sd });
      cols.push({ key: `n${tag}`, label: `Voxels${tag}`, value: (n) => this.cells(src, n).n });
    }
    const head = el("tr");
    for (const c of cols) {
      const th = el("th", "", c.label + (this.sort.key === c.key ? (this.sort.up ? " ▲" : " ▼") : ""));
      th.addEventListener("click", () => {
        this.sort = { key: c.key, up: this.sort.key === c.key ? !this.sort.up : true };
        this.refresh();
      });
      head.append(th);
    }
    const sortCol = cols.find((c) => c.key === this.sort.key) ?? cols[0];
    const sorted = [...names].sort((a, b) => {
      const x = sortCol.value(a);
      const y = sortCol.value(b);
      const c = typeof x === "number" && typeof y === "number" ? (Number.isFinite(x) ? x : Infinity) - (Number.isFinite(y) ? y : Infinity) : String(x).localeCompare(String(y), undefined, { numeric: true });
      return this.sort.up ? c : -c;
    });
    const thead = el("thead");
    thead.append(head);
    const tbody = el("tbody");
    for (const n of sorted) {
      const tr = el("tr");
      for (const c of cols) {
        const v = c.value(n);
        tr.append(el("td", "", typeof v === "number" ? (c.key.startsWith("n") ? (Number.isFinite(v) ? String(Math.round(v)) : "") : fmt(v)) : v));
      }
      tbody.append(tr);
    }
    t.append(thead, tbody);
    wrap.append(t);
    this.tableCols = cols;
    this.tableNames = sorted;
    return wrap;
  }

  private tableCols: { key: string; label: string; value: (name: string) => number | string }[] = [];
  private tableNames: string[] = [];

  /** Per structure, a dot per run (chosen runs highlighted; comparing, a colour per reconstruction). */
  private strips(): SVGSVGElement {
    const per = this.sources.map((src) => [src, this.visible(this.rows.get(src) ?? [])] as const);
    const rows = per.flatMap(([, r]) => r);
    const names = [...new Set(rows.map((r) => r.name))];
    const W = 680;
    const rowH = 18;
    const pad = { l: 190, r: 20, t: 22, b: 10 };
    const H = pad.t + pad.b + rowH * names.length;
    const vals = rows.map((r) => r.mean).filter(Number.isFinite);
    const lo = Math.min(...vals, 0);
    const hi = Math.max(...vals, 0);
    const x = (v: number) => pad.l + ((v - lo) / (hi - lo || 1)) * (W - pad.l - pad.r);
    const several = this.sources.length > 1;
    const chosen = new Set(this.scope.chosen);
    const chart = svg("svg", { viewBox: `0 0 ${W} ${H}`, class: "analysis-chart", role: "img", "aria-label": `${this.map} per structure` });
    chart.append(svg("text", { x: pad.l, y: 14, class: "axis" }, `${this.map} (${rows[0]?.unit ?? ""}) per structure: a dot per run${several ? ", a colour per reconstruction" : ""}${chosen.size ? "; chosen runs ringed" : ""}`));
    chart.append(svg("line", { x1: x(0), x2: x(0), y1: pad.t - 4, y2: H - pad.b, class: "zero" }));
    names.forEach((name, i) => {
      const y = pad.t + i * rowH + rowH / 2;
      chart.append(svg("text", { x: pad.l - 6, y: y + 4, class: "label", "text-anchor": "end" }, name));
      chart.append(svg("line", { x1: pad.l, x2: W - pad.r, y1: y, y2: y, class: "track" }));
      per.forEach(([src, srcRows], k) => {
        const these = srcRows.filter((r) => r.name === name && Number.isFinite(r.mean));
        const sorted = these.map((r) => r.mean).sort((a, b) => a - b);
        const median = sorted[Math.floor(sorted.length / 2)] ?? 0;
        if (sorted.length > 1) {
          const m = svg("line", { x1: x(median), x2: x(median), y1: y - 6, y2: y + 6, class: "median" });
          if (several) m.setAttribute("style", `stroke:${src.colour}`);
          chart.append(m);
        }
        // Comparing: each reconstruction's dots a little apart vertically.
        const dy = several ? (k - (per.length - 1) / 2) * 3 : 0;
        for (const r of these) {
          const on = chosen.has(r.run);
          const dot = svg("circle", { cx: x(r.mean), cy: y + dy, r: on ? 4.2 : 3, class: `dot${on ? " chosen" : ""}${chosen.size && !on ? " faded" : ""}` });
          if (several) dot.setAttribute("style", `fill:${src.colour}`);
          dot.append(svg("title", {}, `${several ? `${src.name} · ` : ""}${r.run.replace(/_/g, " · ")}: ${fmt(r.mean)} ${r.unit}\nClick: choose this run`));
          dot.addEventListener("click", () => this.host.openRun(r.run));
          chart.append(dot);
        }
      });
    });
    return chart;
  }

  private exportCsv(): void {
    const q = (v: string) => (/[",\n]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v);
    const lines = [this.tableCols.map((c) => q(c.label)).join(",")];
    for (const n of this.tableNames) lines.push(this.tableCols.map((c) => {
      const v = c.value(n);
      return q(typeof v === "number" ? (Number.isFinite(v) ? String(v) : "") : v);
    }).join(","));
    const name = `${(this.sources[0]?.state.bidsDir.split("/").pop() || "results")}_${this.map}_per_structure.csv`;
    this.host.save(new TextEncoder().encode(lines.join("\n") + "\n"), name, "text/csv");
  }

  private exportChart(): void {
    const chart = this.chart;
    if (!chart) return;
    const text = new XMLSerializer().serializeToString(chart);
    const name = `${this.map}_per_structure`;
    const png = () => {
      const img = new Image();
      const box = chart.viewBox.baseVal;
      img.onload = () => {
        const c = document.createElement("canvas");
        c.width = box.width * 2;
        c.height = box.height * 2;
        const ctx = c.getContext("2d")!;
        ctx.fillStyle = "#11141a";
        ctx.fillRect(0, 0, c.width, c.height);
        ctx.drawImage(img, 0, 0, c.width, c.height);
        c.toBlob((b) => b && void b.arrayBuffer().then((buf) => this.host.save(new Uint8Array(buf), `${name}.png`, "image/png")));
      };
      img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(styled(text))}`;
    };
    import("./runhead.ts").then(({ popupMenu }) => popupMenu([...this.element.querySelectorAll<HTMLElement>(".qc-bar button")].pop() ?? this.element, [
      ["As SVG", () => this.host.save(new TextEncoder().encode(styled(text)), `${name}.svg`, "image/svg+xml")],
      ["As PNG", png],
    ]));
  }
}

/** The chart with its styles inline (a saved file has no page stylesheet). */
function styled(text: string): string {
  const css = "<style>text{font:11px sans-serif;fill:#c3c8d1}.axis{fill:#8b93a1}.bar{fill:#6b56a8}.sd{stroke:#cdb4ff;stroke-width:1.5}.zero{stroke:#555}.track{stroke:#2a303c}.median{stroke:#cdb4ff;stroke-width:2}.dot{fill:#9d6bff}.dot.out{fill:#ff6b6b}</style>";
  return text.replace(/(<svg[^>]*>)/, `$1${css}`);
}
