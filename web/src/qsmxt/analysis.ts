/**
 * The results view's Analysis tab: QSMxT's per-structure statistics (segmentation on), from the
 * dataset table `desc-segmentation_stats.tsv` (every run's rows with its BIDS entities) or each
 * run's `anat/*_desc-segmentation_stats.tsv`.
 *
 * - One run: a sortable table of the chosen map's structures, and mean ± SD bars.
 * - Across runs: per structure, a strip of a dot per run (hover names it; outliers, beyond 3
 *   median absolute deviations, in red; a click opens that run).
 * - Export: the combined table (TSV or CSV) and the chart (SVG or PNG), as the server's policy
 *   allows.
 *
 * Without segmentation: where to turn it on in the TUI.
 */
import type { RunState } from "./runview.ts";
import type { Vfs } from "./vfs.ts";

export interface AnalysisHost {
  vfs: Vfs;
  /** Opens the TUI on a Reconstruction section. */
  tuiSection?(section: string): void;
  /** Shows run `run` (its images). */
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

export class AnalysisPanel {
  readonly element = el("div", "analysis");
  private rows: Row[] = [];
  private map = "";
  private filter = "";
  private sort: { key: keyof Row; up: boolean } = { key: "name", up: true };
  private chart: SVGSVGElement | undefined;

  constructor(private readonly host: AnalysisHost, private readonly state: RunState, private readonly run: string | undefined) {
    this.element.append(el("p", "muted", "Reading the statistics…"));
    void loadStats(host.vfs, state).then(() => {
      this.rows = readStats(host.vfs, state);
      const maps = [...new Set(this.rows.map((r) => r.map))];
      this.map = maps.includes("Chimap") ? "Chimap" : maps[0] ?? "";
      this.render();
    });
  }

  private render(): void {
    if (!this.rows.length) {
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
    const runs = [...new Set(this.rows.map((r) => r.run))];
    const one = this.run && runs.length > 1 ? this.run : runs.length === 1 ? runs[0] : undefined;
    const bar = el("div", "qc-bar");
    const mapPick = el("select", "qc-output");
    mapPick.setAttribute("aria-label", "Map");
    for (const m of new Set(this.rows.map((r) => r.map))) {
      const o = el("option", "", m);
      o.value = m;
      mapPick.append(o);
    }
    mapPick.value = this.map;
    mapPick.addEventListener("change", () => {
      this.map = mapPick.value;
      this.render();
    });
    const search = el("input", "dataset-filter");
    search.type = "search";
    search.placeholder = "Filter structures";
    search.value = this.filter;
    search.addEventListener("input", () => {
      this.filter = search.value;
      this.refresh(one, runs);
    });
    const exportTable = el("button", "datasets-bar-button quiet", "Table ▾");
    exportTable.type = "button";
    exportTable.addEventListener("click", () => this.exportTable());
    const exportChart = el("button", "datasets-bar-button quiet", "Chart ▾");
    exportChart.type = "button";
    exportChart.addEventListener("click", () => this.exportChart());
    bar.append(el("span", "qc-count", one ? `${one.replace(/_/g, " · ")}` : `${runs.length} runs`), mapPick, search, exportTable, exportChart);
    this.body = el("div", "analysis-body");
    this.element.replaceChildren(bar, this.body);
    this.refresh(one, runs);
  }

  private body = el("div");

  private selected(): Row[] {
    const words = this.filter.toLowerCase().split(/\s+/).filter(Boolean);
    return this.rows.filter((r) => r.map === this.map && words.every((w) => r.name.toLowerCase().includes(w)));
  }

  private refresh(one: string | undefined, runs: string[]): void {
    const rows = this.selected();
    if (one) {
      const mine = rows.filter((r) => r.run === one);
      this.chart = this.bars(mine);
      this.body.replaceChildren(this.table(mine), this.chart);
    } else {
      this.chart = this.strips(rows, runs);
      this.body.replaceChildren(this.chart);
    }
  }

  private table(rows: Row[]): HTMLElement {
    const wrap = el("div", "dataset-table-wrap analysis-table");
    const t = el("table", "dataset-table");
    const cols: [keyof Row, string][] = [["name", "Structure"], ["n_valid", "Voxels"], ["volume_mm3", "Volume (mm³)"], ["mean", "Mean"], ["sd", "SD"], ["median", "Median"], ["p5", "P5"], ["p95", "P95"]];
    const head = el("tr");
    for (const [k, label] of cols) {
      const th = el("th", "", label + (this.sort.key === k ? (this.sort.up ? " ▲" : " ▼") : ""));
      th.addEventListener("click", () => {
        this.sort = { key: k, up: this.sort.key === k ? !this.sort.up : true };
        const one = rows[0]?.run;
        if (one) this.body.replaceChildren(this.table(rows), this.chart ?? el("span"));
      });
      head.append(th);
    }
    const thead = el("thead");
    thead.append(head);
    const sorted = [...rows].sort((a, b) => {
      const x = a[this.sort.key];
      const y = b[this.sort.key];
      const c = typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true });
      return this.sort.up ? c : -c;
    });
    const tbody = el("tbody");
    for (const r of sorted) {
      const tr = el("tr");
      tr.append(el("td", "", r.name), ...cols.slice(1).map(([k]) => el("td", "", fmt(r[k] as number))));
      tbody.append(tr);
    }
    t.append(thead, tbody);
    wrap.append(t);
    return wrap;
  }

  /** Mean ± SD per structure, one run. */
  private bars(rows: Row[]): SVGSVGElement {
    const sorted = [...rows].sort((a, b) => b.mean - a.mean);
    const W = 640;
    const rowH = 16;
    const pad = { l: 190, r: 20, t: 22, b: 10 };
    const H = pad.t + pad.b + rowH * sorted.length;
    const lo = Math.min(0, ...sorted.map((r) => r.mean - (r.sd || 0)));
    const hi = Math.max(0, ...sorted.map((r) => r.mean + (r.sd || 0)));
    const x = (v: number) => pad.l + ((v - lo) / (hi - lo || 1)) * (W - pad.l - pad.r);
    const chart = svg("svg", { viewBox: `0 0 ${W} ${H}`, class: "analysis-chart", role: "img", "aria-label": `${this.map} per structure` });
    chart.append(svg("text", { x: pad.l, y: 14, class: "axis" }, `${this.map} (${sorted[0]?.unit ?? ""}), mean ± SD`));
    chart.append(svg("line", { x1: x(0), x2: x(0), y1: pad.t - 4, y2: H - pad.b, class: "zero" }));
    sorted.forEach((r, i) => {
      const y = pad.t + i * rowH;
      chart.append(svg("text", { x: pad.l - 6, y: y + 11, class: "label", "text-anchor": "end" }, r.name));
      const bar = svg("rect", { x: Math.min(x(0), x(r.mean)), y: y + 3, width: Math.max(1, Math.abs(x(r.mean) - x(0))), height: rowH - 6, class: "bar" });
      bar.append(svg("title", {}, `${r.name}: ${fmt(r.mean)} ± ${fmt(r.sd)} ${r.unit} (${r.n_valid} voxels)`));
      chart.append(bar, svg("line", { x1: x(r.mean - r.sd), x2: x(r.mean + r.sd), y1: y + rowH / 2, y2: y + rowH / 2, class: "sd" }));
    });
    return chart;
  }

  /** Per structure, a dot per run (outliers red; a click opens the run). */
  private strips(rows: Row[], runs: string[]): SVGSVGElement {
    const names = [...new Set(rows.map((r) => r.name))];
    const W = 640;
    const rowH = 18;
    const pad = { l: 190, r: 20, t: 22, b: 10 };
    const H = pad.t + pad.b + rowH * names.length;
    const vals = rows.map((r) => r.mean).filter(Number.isFinite);
    const lo = Math.min(...vals, 0);
    const hi = Math.max(...vals, 0);
    const x = (v: number) => pad.l + ((v - lo) / (hi - lo || 1)) * (W - pad.l - pad.r);
    const chart = svg("svg", { viewBox: `0 0 ${W} ${H}`, class: "analysis-chart", role: "img", "aria-label": `${this.map} per structure across runs` });
    chart.append(svg("text", { x: pad.l, y: 14, class: "axis" }, `${this.map} (${rows[0]?.unit ?? ""}) mean per structure: a dot per run (${runs.length}); red: outliers`));
    chart.append(svg("line", { x1: x(0), x2: x(0), y1: pad.t - 4, y2: H - pad.b, class: "zero" }));
    names.forEach((name, i) => {
      const y = pad.t + i * rowH + rowH / 2;
      chart.append(svg("text", { x: pad.l - 6, y: y + 4, class: "label", "text-anchor": "end" }, name));
      const these = rows.filter((r) => r.name === name && Number.isFinite(r.mean));
      const sorted = these.map((r) => r.mean).sort((a, b) => a - b);
      const median = sorted[Math.floor(sorted.length / 2)] ?? 0;
      const mad = [...sorted].map((v) => Math.abs(v - median)).sort((a, b) => a - b)[Math.floor(sorted.length / 2)] || 0;
      chart.append(svg("line", { x1: pad.l, x2: W - pad.r, y1: y, y2: y, class: "track" }));
      if (sorted.length > 1) chart.append(svg("line", { x1: x(median), x2: x(median), y1: y - 6, y2: y + 6, class: "median" }));
      for (const r of these) {
        const out = sorted.length >= 5 && mad > 0 && Math.abs(r.mean - median) > 3 * 1.4826 * mad;
        const dot = svg("circle", { cx: x(r.mean), cy: y, r: 3.2, class: out ? "dot out" : "dot" });
        dot.append(svg("title", {}, `${r.run.replace(/_/g, " · ")}: ${fmt(r.mean)} ${r.unit}${out ? " (outlier)" : ""}\nClick: open this run`));
        dot.addEventListener("click", () => this.host.openRun(r.run));
        chart.append(dot);
      }
    });
    return chart;
  }

  private exportTable(): void {
    const cols: (keyof Row)[] = ["run", "map", "unit", "name", "n_voxels", "n_valid", "volume_mm3", "mean", "sd", "median", "p5", "p95"];
    const pick = (sep: string) => [cols.join(sep), ...this.rows.map((r) => cols.map((c) => {
      const v = String(Number.isNaN(r[c]) ? "" : r[c]);
      return sep === "," && /[",\n]/.test(v) ? `"${v.replace(/"/g, '""')}"` : v;
    }).join(sep))].join("\n") + "\n";
    const name = (this.state.bidsDir.split("/").pop() || "results") + "_segmentation_stats";
    import("./runhead.ts").then(({ popupMenu }) => popupMenu(this.element.querySelector<HTMLElement>(".qc-bar button") ?? this.element, [
      ["As TSV", () => this.host.save(new TextEncoder().encode(pick("\t")), `${name}.tsv`, "text/tab-separated-values")],
      ["As CSV", () => this.host.save(new TextEncoder().encode(pick(",")), `${name}.csv`, "text/csv")],
    ]));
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
