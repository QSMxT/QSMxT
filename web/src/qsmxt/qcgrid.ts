/**
 * The QC grid: one slice of every run's χ map, side by side, for checking many runs at a glance.
 * One window/level, plane and slice for every tile: each tile is cropped to its run's brain mask
 * (with a margin) and starts at the mask's centre, the slider moving every tile from there; the
 * mask's outer edge can be drawn over it (off at first); a ✗ tile
 * for a run that failed and ● for one with a mask edited by hand. A click opens that run in the
 * results view.
 *
 * Tiles are small 2D canvases (no WebGL context each), drawn only when they scroll into view,
 * from volumes read once and kept a while (a few at a time), so fifty runs or more stay usable.
 * The source is a run view's state, so a sweep's variant can be a grid of its own.
 */
import type { NativeSlice } from "./native.ts";
import type { View } from "../app/viewers.ts";
import { customMasks } from "./datamodel.ts";
import { axisOf, headerSlice, maskExtent, niftiHeader, outerEdge, readNifti, sliceAt, type NiftiHeader, type Plane, type Volume } from "./nifti.ts";
import { runLabel } from "./runhead.ts";
import { revealIn } from "../app/scroll.ts";
import { chiMap, runStatus, type Output, type RunState, type RunStatus } from "../model/types.ts";
import { echoOf, nearestEcho } from "../model/bids.ts";

const NIFTI = /\.nii(\.gz)?$/i;
import type { Vfs } from "./vfs.ts";
import { el } from "../app/dom.ts";


export interface GridHost {
  vfs: Vfs;
  /** A tile's right-click: that run's menu at the tile. */
  context?(run: string, anchor: HTMLElement, at: MouseEvent): void;
  /** Opens run `run` in the results view. */
  open(run: string): void;
  /** A results folder's pipeline name (a column's caption). */
  sourceName?(deriv: string): string | undefined;
  /** A run's status in the results the tiles show (a Dataset view: the active reconstruction's). */
  status?(run: string): RunStatus;
  /** The runs whose tiles show, in order (the table's rows: filtered, sorted, selected); default all. */
  runs?(): string[];
  /** A tile hovered (its row is marked), or none. */
  hover?(run: string | undefined): void;
  /** A tile's click: selects its run (alone, added or a range); without it, a click opens it. */
  select?(run: string, mode: "only" | "toggle" | "range"): void;
  /** A tile's slice cut elsewhere (qsmxt web): no volume read here. */
  slice?(path: string, plane: Plane, fraction: number, mask?: string, outline?: boolean): Promise<NativeSlice>;
  /** The steps sidebar chooses what the tiles show (no picker of the grid's own). */
  sidebar?: boolean;
  /** A run's outputs besides the run's own (its inputs, listed under Load). */
  extraOutputs?(run: string): Output[];
}

/** Volumes kept read (χ maps and masks): the most recently drawn. */
const KEEP = 4;
/** A tile's canvas, in pixels (square). */
const TILE = 256;
const KEY = "qsmxt-qc-grid";

interface Settings {
  plane: Plane;
  fraction: number;
  min: number;
  max: number;
  outline: boolean;
  /** The tiles' size: small, medium, large. */
  size?: "fit" | "s" | "m" | "l";
  /** What the tiles show: an output's label (χ map, the brain mask, the local field, …). */
  output?: string;
}

/** What one column of every tile shows: an output (by label), its echo, its results folder. */
export interface Column {
  label?: string;
  echo?: number;
  source?: string;
}

/** The window an output is first shown with: χ in ppm, a mask 0–1, else from the first tile. */
/** A χ map before referencing: its offset is the run's own, so no shared fixed window fits. */
function unreferenced(o: Output | undefined): boolean {
  return !!o && o.kind === "chi" && (/unreferenced/i.test(o.label) || /desc-unreferenced/i.test(o.path) || o.step === "invert" || o.step?.startsWith("invert-") === true);
}

function defaultWindow(o: Output | undefined): [number, number] | undefined {
  if (unreferenced(o)) return undefined;
  if (!o || o.kind === "chi") return o?.input ? undefined : [-0.1, 0.1];
  if (o.kind === "mask") return [0, 1];
  return undefined;
}

export class QcGrid implements View {
  readonly element = el("div", "qc-grid");
  private readonly tiles = el("div", "qc-tiles");
  private readonly volumes = new Map<string, Volume | null>();
  private readonly observer: IntersectionObserver;
  private readonly visible = new Set<HTMLElement>();
  private settings: Settings = { plane: "axial", fraction: 0.5, min: -0.1, max: 0.1, outline: false };
  private queue: Promise<void> = Promise.resolve();
  private drawn = new WeakMap<HTMLElement, string>();

  constructor(private readonly host: GridHost, private readonly state: RunState) {
    try {
      const saved = JSON.parse(localStorage.getItem(KEY) ?? "null") as Partial<Settings> | null;
      if (saved) this.settings = { ...this.settings, ...saved, outline: false };
      // The outline is off unless turned on in this session.
      this.settings.outline = sessionStorage.getItem(`${KEY}-outline`) === "1";
    } catch {}
    this.observer = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (e.isIntersecting) this.visible.add(e.target as HTMLElement);
        else this.visible.delete(e.target as HTMLElement);
      }
      this.drawVisible();
    }, { root: this.tiles, rootMargin: "200px" });
    // The window kept from before, for the output it was of.
    if (this.settings.output) this.windows.set(this.settings.output, [this.settings.min, this.settings.max]);
    this.toolbar();
    this.fit.observe(this.tiles);
    this.element.append(this.colourbarBox, this.tiles);
    this.build();
  }

  private save(): void {
    try {
      localStorage.setItem(KEY, JSON.stringify(this.settings));
      sessionStorage.setItem(`${KEY}-outline`, this.settings.outline ? "1" : "0");
    } catch {}
  }

  /**
   * The grid's controls, for its host's toolbar: the plane (A C S), the slice, the window (a
   * popover: each kind shown's range, Auto, the colourbars) and the mask outline.
   */
  readonly controls = el("div", "qc-controls");

  private toolbar(): void {
    const planes = el("span", "viewer-look-group qc-planes");
    for (const [plane, label, title] of [["axial", "A", "Axial"], ["coronal", "C", "Coronal"], ["sagittal", "S", "Sagittal"]] as const) {
      const b = el("button", `viewer-look-button${this.settings.plane === plane ? " on" : ""}`, label);
      b.type = "button";
      b.title = title;
      b.setAttribute("aria-label", title);
      b.addEventListener("click", () => {
        this.settings.plane = plane;
        for (const x of planes.children) x.classList.toggle("on", x === b);
        this.changed();
      });
      planes.append(b);
    }
    const range = el("input", "qc-range");
    range.type = "range";
    range.min = "0";
    range.max = "100";
    range.value = String(Math.round(this.settings.fraction * 100));
    range.setAttribute("aria-label", "Slice");
    range.addEventListener("input", () => {
      this.settings.fraction = Number(range.value) / 100;
      this.changed();
    });
    range.title = "Slice: through each run from its brain mask's centre (the middle)";
    this.number = (value: number, label: string, set: (v: number) => void) => {
      const input = el("input", "qc-number");
      input.type = "number";
      input.step = "0.01";
      input.value = String(value);
      input.setAttribute("aria-label", label);
      input.addEventListener("change", () => {
        const v = Number(input.value);
        if (Number.isFinite(v)) {
          set(v);
          this.changed();
        }
      });
      return input;
    };
    const windowButton = el("button", "viewer-look-button qc-icon", "◐ ▾");
    windowButton.type = "button";
    windowButton.title = "Window: each output's grey-scale range, and the colourbars";
    windowButton.setAttribute("aria-haspopup", "dialog");
    windowButton.addEventListener("click", () => this.toggleWindowPop(windowButton));
    const outline = el("button", `viewer-look-button qc-icon${this.settings.outline ? " on" : ""}`, "◯");
    outline.type = "button";
    outline.title = "Mask outline: the brain mask's edge over every tile";
    outline.setAttribute("aria-label", "Mask outline");
    outline.setAttribute("aria-pressed", String(this.settings.outline));
    outline.addEventListener("click", () => {
      this.settings.outline = !this.settings.outline;
      outline.classList.toggle("on", this.settings.outline);
      outline.setAttribute("aria-pressed", String(this.settings.outline));
      this.changed();
    });
    const sizes = el("span", "viewer-look-group qc-sizes");
    for (const [size, title] of [["fit", "Tiles as large as fit the panel"], ["s", "Small tiles"], ["m", "Medium tiles"], ["l", "Large tiles"]] as const) {
      const b = el("button", `viewer-look-button${(this.settings.size ?? "fit") === size ? " on" : ""}`, size === "fit" ? "Fit" : size.toUpperCase());
      b.type = "button";
      b.title = title;
      b.setAttribute("aria-label", title);
      b.addEventListener("click", () => {
        this.settings.size = size;
        for (const x of sizes.children) x.classList.toggle("on", x === b);
        this.applySize();
        this.save();
      });
      sizes.append(b);
    }
    this.applySize();
    this.controls.append(planes, range, windowButton, outline, sizes);
    this.renderWindows();
  }

  /** The tiles' size: the one chosen, or (Fit) the largest at which every tile shows at once. */
  private applySize(): void {
    const size = this.settings.size ?? "fit";
    this.tiles.classList.toggle("fit", size === "fit");
    if (size !== "fit") return this.tiles.style.setProperty("--qc-tile", `${{ s: 120, m: 180, l: 280 }[size]}px`);
    const n = this.tiles.querySelectorAll(".qc-tile").length;
    const cols = this.columns.length;
    const w = this.tiles.clientWidth - 24;
    const h = this.tiles.clientHeight - 20;
    if (!n || w <= 0 || h <= 0) return;
    let best = 120;
    for (let s = 120; s <= 520; s += 10) {
      const across = Math.max(1, Math.floor((w + 8) / (s * cols + 8 + 12)));
      const rows = Math.ceil(n / across);
      if (rows * (s + 34 + 8) <= h) best = s;
    }
    this.tiles.style.setProperty("--qc-tile", `${best}px`);
  }

  private readonly fit = new ResizeObserver(() => {
    if ((this.settings.size ?? "fit") === "fit") this.applySize();
  });

  private windowPop: { pop: HTMLElement; close: () => void } | undefined;

  private toggleWindowPop(anchor: HTMLElement): void {
    if (this.windowPop) return this.windowPop.close();
    const pop = el("div", "run-selector-pop qc-window-pop");
    pop.role = "dialog";
    pop.setAttribute("aria-label", "Window");
    pop.append(this.windowBox);
    document.body.append(pop);
    const box = anchor.getBoundingClientRect();
    pop.style.left = `${Math.max(8, Math.min(box.right - pop.offsetWidth, innerWidth - pop.offsetWidth - 8))}px`;
    pop.style.top = `${box.bottom + 4}px`;
    const outside = (event: Event) => {
      if (!pop.contains(event.target as Node) && !anchor.contains(event.target as Node)) close();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") close();
    };
    const close = () => {
      pop.remove();
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape, true);
      this.windowPop = undefined;
    };
    setTimeout(() => {
      document.addEventListener("pointerdown", outside, true);
      document.addEventListener("keydown", escape, true);
    }, 0);
    this.windowPop = { pop, close };
  }

  private number!: (value: number, label: string, set: (v: number) => void) => HTMLInputElement;
  private readonly windowBox = el("div", "qc-windows");
  private readonly colourbarBox = el("div", "qc-colourbars");
  private colourbars = (() => {
    try {
      return localStorage.getItem(`${KEY}-colourbar`) === "1";
    } catch {
      return false;
    }
  })();
  /** Each kind of output's window (by label), shared by every column and run showing it. */
  private readonly windows = new Map<string, [number, number]>();
  /** The kinds whose window comes from the first tile drawn. */
  private readonly autoWindows = new Set<string>();

  /** The columns every tile shows: the output chosen, then any added (Ctrl/Shift-click). */
  get columns(): Column[] {
    return [{ label: this.settings.output, echo: this.echo, source: this.source }, ...this.extra];
  }

  private extra: Column[] = [];

  /** A kind of output's window: its own, else χ's and a mask's fixed one, else from a tile. */
  private windowOf(label: string | undefined): [number, number] {
    const key = label ?? "";
    const known = this.windows.get(key);
    if (known) return known;
    const sample = this.sample(label);
    const w = defaultWindow(sample);
    if (w) this.windows.set(key, w);
    else this.autoWindows.add(key);
    return w ?? [this.settings.min, this.settings.max];
  }

  /**
   * A tile's window: the shared one for its kind, except an unreferenced χ map's (unless set by
   * hand), from its own slice's percentiles, each run's offset being its own.
   */
  private tileWindow(label: string | undefined, values: Float32Array): [number, number] {
    const key = label ?? "";
    if (unreferenced(this.sample(label)) && !this.windows.has(key)) {
      const w = percentileWindow(values);
      if (w) return w;
    }
    return this.windowOf(label);
  }

  private sample(label: string | undefined): Output | undefined {
    return this.state.outputs.find((o) => o.label === label) ?? this.state.runs.flatMap((r) => this.host.extraOutputs?.(r) ?? []).find((o) => o.label === label);
  }

  /** The window fields (one pair per kind shown) and, when on, their colourbars. */
  private renderWindows(): void {
    const labels = [...new Set(this.columns.map((c) => c.label ?? ""))];
    const rows: HTMLElement[] = [];
    const bars: HTMLElement[] = [];
    for (const label of labels) {
      const [min, max] = this.windowOf(label);
      const set = (i: 0 | 1) => (v: number) => {
        const w = [...this.windowOf(label)] as [number, number];
        w[i] = v;
        this.windows.set(label, w);
        this.autoWindows.delete(label);
        if (label === (this.settings.output ?? "")) [this.settings.min, this.settings.max] = w;
        this.renderWindows();
      };
      const lo = this.number(min, `${label} window minimum`, set(0));
      const hi = this.number(max, `${label} window maximum`, set(1));
      lo.value = String(+min.toPrecision(4));
      hi.value = String(+max.toPrecision(4));
      const auto = el("button", "run-copy", "Auto");
      auto.type = "button";
      auto.title = "From the first tile's 2nd to 98th percentile";
      auto.addEventListener("click", () => {
        this.windows.delete(label);
        this.autoWindows.add(label);
        this.drawn = new WeakMap();
        this.drawVisible();
      });
      const row = el("div", "qc-window");
      row.append(el("span", "qc-window-label", short(label || "χ")), lo, el("span", "", "to"), hi, auto);
      rows.push(row);
      if (this.colourbars) {
        const units = this.sample(label)?.units;
        const bar = el("span", "qc-colourbar");
        bar.append(el("span", "qc-window-label", short(label || "χ")), el("span", "", fmt(min)), el("span", "qc-ramp"), el("span", "", `${fmt(max)}${units ? ` ${units}` : ""}`));
        bars.push(bar);
      }
    }
    const toggle = el("label", "qc-window-bars");
    const check = el("input");
    check.type = "checkbox";
    check.checked = this.colourbars;
    check.addEventListener("change", () => {
      this.colourbars = check.checked;
      try {
        localStorage.setItem(`${KEY}-colourbar`, this.colourbars ? "1" : "0");
      } catch {}
      this.renderWindows();
    });
    toggle.append(check, el("span", "", "Colourbars over the tiles"));
    rows.push(toggle);
    this.windowBox.replaceChildren(...rows);
    this.colourbarBox.replaceChildren(...bars);
    this.colourbarBox.hidden = !bars.length;
  }

  /** The output a run's tile shows (the echo chosen, for a per-echo output). */
  private shownOutput(run: string, column: Column = this.columns[0]): Output | undefined {
    const label = column.label;
    if (!label) return chiMap(this.state, run);
    const all = [...this.state.outputs, ...(this.host.extraOutputs?.(run) ?? [])].filter((o) => o.run === run && o.label === label && NIFTI.test(o.path) && this.fromSource(o, column.source));
    const echoed = all.filter((o) => echoOf(o.path) !== undefined);
    if (echoed.length && (column.echo !== undefined || all.length === echoed.length)) {
      // A run with fewer echoes: its nearest (past its last, its last).
      return nearestEcho(echoed, column.echo);
    }
    const matches = all.filter((o) => echoOf(o.path) === undefined);
    return matches.find((o) => o.published) ?? matches.pop();
  }

  /** Whether an output is from the chosen results folder (any, if none chosen or an input). */
  private fromSource(o: Output, source: string | undefined): boolean {
    return !source || o.input === true || (o.source ?? this.state.outputDir) === source;
  }

  /** The results folder (pipeline) the chosen output and overlay are from, in a view of several. */
  private source: string | undefined;
  private overlaySource: string | undefined;

  /** The echo per-echo outputs show (the sidebar's chips). */
  private echo: number | undefined;
  /** The mask drawn over every tile (an output's label), else none. */
  private overlay: string | undefined;

  /**
   * What every tile shows, from the steps sidebar: an output (by label) and, for one per echo, the
   * echo. Its own window (χ's and a mask's fixed, others from the first tile drawn).
   */
  setOutput(label: string, echo?: number, source?: string): void {
    this.source = source || undefined;
    this.extra = [];
    if (this.settings.output !== label) {
      this.settings.output = label;
      [this.settings.min, this.settings.max] = this.windowOf(label);
    }
    this.echo = echo;
    this.renderWindows();
    this.rebuildTiles();
    this.changed();
  }

  /**
   * Another column beside the ones shown (Ctrl/Shift-click in the sidebar): every run's tile shows
   * each, side by side; again, it goes (unless it is the only one).
   */
  toggleColumn(label: string, echo?: number, source?: string): void {
    const col: Column = { label, echo, source: source || undefined };
    const same = (c: Column) => c.label === col.label && (c.echo ?? 0) === (col.echo ?? 0) && (c.source ?? "") === (col.source ?? "");
    const cols = this.columns;
    const at = cols.findIndex(same);
    if (at < 0) this.extra.push(col);
    else if (cols.length > 1) {
      cols.splice(at, 1);
      const [first, ...rest] = cols;
      this.settings.output = first.label;
      this.echo = first.echo;
      this.source = first.source;
      [this.settings.min, this.settings.max] = this.windowOf(first.label);
      this.extra = rest;
    }
    this.renderWindows();
    this.rebuildTiles();
    this.changed();
  }

  /** A mask (by label) outlined over every tile, or none. */
  setOverlay(label: string | undefined, source?: string): void {
    this.overlay = label;
    this.overlaySource = source || undefined;
    this.settings.outline = !!label;
    this.changed();
  }

  /** The output shown and the mask over it (for the sidebar's marks). */
  get choice(): { output?: string; echo?: number; overlay?: string; source?: string; overlaySource?: string; columns: Column[] } {
    return { output: this.settings.output, echo: this.echo, overlay: this.overlay, source: this.source, overlaySource: this.overlaySource, columns: this.columns };
  }

  private changed(): void {
    this.save();
    this.drawn = new WeakMap();
    this.drawVisible();
  }


  /** The plane the tiles are cut in. */
  get plane(): "axial" | "coronal" | "sagittal" {
    return this.settings.plane as "axial" | "coronal" | "sagittal";
  }

  /** Tile `run` marked (its row is hovered), or none; brought into view. */
  highlight(run: string | undefined): void {
    for (const t of this.tiles.querySelectorAll<HTMLElement>(".qc-tile")) {
      const on = t.dataset.run === run;
      t.classList.toggle("linked", on);
      if (on) revealIn(this.tiles, t);
    }
  }

  /** Tiles of runs `runs` marked as selected. */
  markSelected(runs: string[]): void {
    const set = new Set(runs);
    for (const t of this.tiles.querySelectorAll<HTMLElement>(".qc-tile")) t.classList.toggle("chosen", set.has(t.dataset.run ?? ""));
  }

  /** The tiles again (another output, or the runs shown changed). */
  rebuildTiles(): void {
    for (const t of this.tiles.querySelectorAll("button")) this.observer.unobserve(t);
    this.visible.clear();
    this.tiles.replaceChildren();
    this.build();
    this.applySize();
  }

  private build(): void {
    const masks = customMasks(this.host.vfs, this.state.bidsDir);
    const runs = this.host.runs?.() ?? this.state.runs;
    const cols = this.columns;
    this.tiles.style.setProperty("--qc-cols", String(cols.length));
    // Each column's caption: its output, its echo, its pipeline (when they differ).
    const sources = new Set(cols.map((c) => c.source ?? ""));
    const captions = cols.map((c) => [short(c.label ?? "χ"), c.echo !== undefined ? `echo ${c.echo}` : "", sources.size > 1 && c.source ? this.host.sourceName?.(c.source) ?? "" : ""].filter(Boolean).join(" · "));
    if (!runs.length) this.tiles.append(el("p", "qc-none muted", "No run matches the filter."));
    for (const run of runs) {
      const failed = (this.host.status?.(run) ?? runStatus(this.state, run)) === "failed";
      const tile = el("button", `qc-tile${failed ? " failed" : ""}`);
      tile.type = "button";
      tile.dataset.run = run;
      tile.title = `${runLabel(run)}${failed ? " · failed" : ""}${masks.has(run) ? " · custom mask" : ""}\n${this.host.select ? "Click: its images (Ctrl/Shift-click: several runs' tiles)" : "Click: open it"}`;
      // A frame per column (one, unless more were added): each its output of this run.
      const frames = el("div", "qc-frames");
      let any = false;
      for (const [i, col] of cols.entries()) {
        const shown = this.shownOutput(run, col);
        const frame = el("div", "qc-frame");
        frame.dataset.col = String(i);
        if (shown) frame.append(el("canvas", "qc-canvas"));
        else frame.append(el("span", "qc-missing", failed ? "failed" : "not computed"));
        any ||= !!shown;
        if (cols.length > 1) {
          const box = el("div", "qc-column");
          box.append(frame, el("span", "qc-column-label", captions[i]));
          frames.append(box);
        } else frames.append(frame);
      }
      const label = el("span", "qc-label", runLabel(run));
      if (masks.has(run)) label.prepend(el("span", "qc-mark", "● "));
      if (failed) label.prepend(el("span", "qc-fail", "✗ "));
      tile.append(frames, label);
      if (this.host.select) tile.addEventListener("click", (e) => this.host.select?.(run, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "only"));
      else tile.addEventListener("click", () => this.host.open(run));
      tile.addEventListener("contextmenu", (e) => {
        if (!this.host.context) return;
        e.preventDefault();
        this.host.context(run, tile, e);
      });
      tile.addEventListener("mouseenter", () => this.host.hover?.(run));
      tile.addEventListener("mouseleave", () => this.host.hover?.(undefined));
      this.tiles.append(tile);
      if (any) this.observer.observe(tile);
    }
  }

  private drawVisible(): void {
    const key = JSON.stringify([this.settings, this.columns, [...this.windows]]);
    for (const tile of this.visible) {
      if (this.drawn.get(tile) === key) continue;
      this.drawn.set(tile, key);
      // Slices cut on the server: a few at once (it cuts them in parallel); else one at a time.
      // A draw that is no longer the tile's latest paints nothing (scrubbing the slider).
      if (this.host.slice) this.pool(tile, () => this.draw(tile, key));
      else this.queue = this.queue.then(() => this.draw(tile, key)).catch(() => undefined);
    }
  }

  private running = 0;
  private readonly waiting: { tile: HTMLElement; job: () => Promise<void> }[] = [];

  /** Runs `job` when fewer than four are running; a tile's job still waiting gives way to its newer one. */
  private pool(tile: HTMLElement, job: () => Promise<void>): void {
    const old = this.waiting.findIndex((w) => w.tile === tile);
    if (old >= 0) this.waiting.splice(old, 1);
    this.waiting.push({ tile, job });
    const next = () => {
      while (this.running < 4 && this.waiting.length) {
        const j = this.waiting.shift()!.job;
        this.running++;
        void j().catch(() => undefined).finally(() => {
          this.running--;
          next();
        });
      }
    };
    next();
  }

  /** A volume, read once and kept among the last few used. */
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
    } catch {
      v = null;
    }
    this.volumes.set(path, v);
    while (this.volumes.size > KEEP) this.volumes.delete(this.volumes.keys().next().value!);
    return v ?? undefined;
  }

  /** An image's header and (inflated) bytes, kept among the last few used. */
  private async header(path: string | undefined): Promise<NiftiHeader | undefined> {
    if (!path) return undefined;
    const known = this.headers.get(path);
    if (known) {
      this.headers.delete(path);
      this.headers.set(path, known);
      return known;
    }
    try {
      const h = niftiHeader(await this.host.vfs.load(path));
      this.headers.set(path, h);
      while (this.headers.size > KEEP) this.headers.delete(this.headers.keys().next().value!);
      return h;
    } catch {
      return undefined;
    }
  }

  private readonly headers = new Map<string, NiftiHeader>();

  private brainMask(run: string): Output | undefined {
    if (this.overlay) {
      const chosen = this.state.outputs.filter((o) => o.run === run && o.label === this.overlay && NIFTI.test(o.path) && this.fromSource(o, this.overlaySource)).pop();
      if (chosen) return chosen;
    }
    return this.state.outputs.filter((o) => o.run === run && o.kind === "mask" && /\.nii(\.gz)?$/.test(o.path)).find((o) => o.step === "mask")
      ?? this.state.outputs.filter((o) => o.run === run && o.kind === "mask").pop();
  }

  private async draw(tile: HTMLElement, key: string): Promise<void> {
    // One tile a frame: the page stays responsive while many draw.
    await new Promise((r) => requestAnimationFrame(r));
    const current = () => tile.isConnected && this.drawn.get(tile) === key;
    if (!current()) return;
    const run = tile.dataset.run!;
    const cols = this.columns;
    tile.classList.add("loading");
    try {
      for (const frame of tile.querySelectorAll<HTMLElement>(".qc-frame")) {
        const col = cols[Number(frame.dataset.col ?? 0)];
        const canvas = frame.querySelector<HTMLCanvasElement>("canvas");
        if (!col || !canvas) continue;
        const again = this.host.slice ? await this.drawNative(canvas, run, col, current) : await this.drawHere(canvas, run, col, current);
        if (again) return;
      }
    } finally {
      tile.classList.remove("loading");
    }
  }

  /** A column's window from this slice, when it is to come from the first tile: true (redraw). */
  private autoFrom(col: Column, values: Float32Array): boolean {
    const key = col.label ?? "";
    if (!this.autoWindows.has(key) || unreferenced(this.sample(col.label))) return false;
    const w = percentileWindow(values);
    if (!w) return false;
    this.autoWindows.delete(key);
    this.windows.set(key, w);
    if (key === (this.settings.output ?? "")) [this.settings.min, this.settings.max] = w;
    this.renderWindows();
    this.save();
    this.drawn = new WeakMap();
    this.drawVisible();
    return true;
  }

  /** A frame from the image's bytes (no whole volume); the mask read whole (small). */
  private async drawHere(canvas: HTMLCanvasElement, run: string, col: Column, current: () => boolean): Promise<boolean> {
    const chi = await this.header(this.shownOutput(run, col)?.path);
    if (!chi) return false;
    const { plane, fraction, outline } = this.settings;
    const maskVolume = await this.volume(this.brainMask(run)?.path);
    const mask = maskVolume && maskVolume.dims.join() === chi.dims.join() ? maskVolume : undefined;
    const tile_ = tileSliceOf({ dims: chi.dims, slice: (p, i) => headerSlice(chi, p, i) }, mask, plane, fraction);
    this.windowOf(col.label);
    if (this.autoFrom(col, tile_.slice.values)) return true;
    const [min, max] = this.tileWindow(col.label, tile_.slice.values);
    if (!current()) return false;
    paintTile(canvas, tile_, min, max, outline && mask ? sliceAt(mask, plane, tile_.index).values : undefined);
    return false;
  }

  /** A frame from a slice cut on the server (qsmxt web): only that slice is fetched and kept. */
  private async drawNative(canvas: HTMLCanvasElement, run: string, col: Column, current: () => boolean): Promise<boolean> {
    const output = this.shownOutput(run, col);
    if (!output) return false;
    const { plane, fraction, outline } = this.settings;
    const t = await this.host.slice!(output.path, plane, fraction, this.brainMask(run)?.path, outline);
    if (!current()) return false;
    this.windowOf(col.label);
    if (this.autoFrom(col, t.slice.values)) return true;
    const [min, max] = this.tileWindow(col.label, t.slice.values);
    if (!current()) return false;
    paintTile(canvas, t, min, max, outline ? t.mask : undefined);
    return false;
  }

  dispose(): void {
    this.observer.disconnect();
    this.fit.disconnect();
    this.volumes.clear();
    this.headers.clear();
  }
}

/** A tile's slice of `image`: across `plane` at the mask's centre (else the middle) moved by
 * `fraction` through the volume, and its crop (the mask's box with a 5% margin, else all). */
export function tileSlice(image: Volume, mask: Volume | undefined, plane: Plane, fraction: number) {
  return tileSliceOf({ dims: image.dims, slice: (p, i) => sliceAt(image, p, i) }, mask, plane, fraction);
}

/** `tileSlice` of an image that gives its slices itself (read straight from its bytes). */
export function tileSliceOf(image: { dims: [number, number, number]; slice: (plane: Plane, index: number) => ReturnType<typeof sliceAt> }, mask: Volume | undefined, plane: Plane, fraction: number) {
  const extent = mask && maskExtent(mask);
  const axis = axisOf(plane);
  const n = image.dims[axis];
  const centre = extent ? extent.centre[axis] : (n - 1) / 2;
  const index = Math.max(0, Math.min(n - 1, Math.round(centre + (fraction - 0.5) * n)));
  const s = image.slice(plane, index);
  let [c0, r0, c1, r1] = [0, 0, s.width - 1, s.height - 1];
  if (extent) {
    const [a, b] = [s.place(extent.min), s.place(extent.max)];
    [c0, c1] = [Math.min(a[0], b[0]), Math.max(a[0], b[0])];
    [r0, r1] = [Math.min(a[1], b[1]), Math.max(a[1], b[1])];
    const mc = Math.round((c1 - c0 + 1) * 0.05);
    const mr = Math.round((r1 - r0 + 1) * 0.05);
    [c0, c1, r0, r1] = [Math.max(0, c0 - mc), Math.min(s.width - 1, c1 + mc), Math.max(0, r0 - mr), Math.min(s.height - 1, r1 + mr)];
  }
  return { slice: s, index, crop: [c0, r0, c1, r1] as [number, number, number, number] };
}

/** A slice's 2nd to 98th percentile (its nonzero values), for a window. */
export function percentileWindow(values: Float32Array): [number, number] | undefined {
  const v = Array.from(values).filter((x) => Number.isFinite(x) && x !== 0).sort((a, b) => a - b);
  return v.length ? [v[Math.floor(v.length * 0.02)], v[Math.floor(v.length * 0.98)]] : undefined;
}

/** Draws a tile: its crop fitted in a square (the voxels' aspect kept) on black, `edge` (a
 * mask's slice) as a thin outline over it. */
export function paintTile(canvas: HTMLCanvasElement, t: ReturnType<typeof tileSlice>, min: number, max: number, edgeOf?: Float32Array): void {
  const s = t.slice;
  const [c0, r0, c1, r1] = t.crop;
  const image = new ImageData(s.width, s.height);
  const span = max - min || 1;
  for (let i = 0; i < s.values.length; i++) {
    const g = Math.max(0, Math.min(255, Math.round(((s.values[i] - min) / span) * 255)));
    image.data[4 * i] = image.data[4 * i + 1] = image.data[4 * i + 2] = g;
    image.data[4 * i + 3] = 255;
  }
  if (edgeOf) {
    const edge = outerEdge(edgeOf, s.width, s.height);
    for (let i = 0; i < edge.length; i++) {
      if (!edge[i]) continue;
      // 1 px, a little transparent over the image.
      image.data[4 * i] = Math.round(image.data[4 * i] * 0.35 + 255 * 0.65);
      image.data[4 * i + 1] = Math.round(image.data[4 * i + 1] * 0.35 + 107 * 0.65);
      image.data[4 * i + 2] = Math.round(image.data[4 * i + 2] * 0.35 + 107 * 0.65);
    }
  }
  const scratch = document.createElement("canvas");
  scratch.width = s.width;
  scratch.height = s.height;
  scratch.getContext("2d")!.putImageData(image, 0, 0);
  const size = TILE;
  canvas.width = canvas.height = size;
  const cropW = c1 - c0 + 1;
  const cropH = r1 - r0 + 1;
  const scale = Math.min(size / cropW, size / (cropH * s.aspect));
  const w = cropW * scale;
  const h = cropH * s.aspect * scale;
  const ctx = canvas.getContext("2d")!;
  ctx.fillStyle = "#000";
  ctx.fillRect(0, 0, size, size);
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(scratch, c0, r0, cropW, cropH, (size - w) / 2, (size - h) / 2, w, h);
}

/** An output's label, short (a column's caption, a window's name). */
function short(label: string): string {
  return label.replace(/\s*\((input)\)$/, " (in)").replace(/^Susceptibility.*$/, "χ");
}

/** A window's end, briefly. */
function fmt(v: number): string {
  return String(+v.toPrecision(3));
}

/** The plane and slice the grids share (results and dataset), kept between sessions. */
export function sharedPlace(): { plane: Plane; fraction: number } {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "null") as { plane?: Plane; fraction?: number } | null;
    return { plane: saved?.plane ?? "axial", fraction: saved?.fraction ?? 0.5 };
  } catch {
    return { plane: "axial", fraction: 0.5 };
  }
}

export function saveSharedPlace(plane: Plane, fraction: number): void {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") as object;
    localStorage.setItem(KEY, JSON.stringify({ ...saved, plane, fraction }));
  } catch {}
}
