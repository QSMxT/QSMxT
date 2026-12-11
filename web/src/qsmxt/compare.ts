/**
 * Compare: two or more outputs side by side (a χ map from two runs, two algorithms' maps, a map
 * and its field), with linked crosshairs and, when they are the same kind of image, the same
 * window/level (a contrast change in one is made in all). Each pane shows the value under the
 * crosshair, and one ROI control gives each pane's statistics over the same region.
 */
import { loadLayers, NiivueView } from "../app/niivueview.ts";
import { shownPaths } from "../app/paths.ts";
import type { View } from "../app/viewers.ts";
import { Probe, RoiControl } from "./probe.ts";
import type { Output } from "../model/types.ts";
import { coilOf, echoOf } from "../model/bids.ts";
import type { Vfs } from "./vfs.ts";
import { layerStyle } from "./volumes.ts";
import { differenceNifti } from "./nifti.ts";
import { el } from "../app/dom.ts";
import { Maximiser } from "../app/maximise.ts";
import { paneColumns, paneWindow } from "./panewindow.ts";


/** An output to offer, with where it is from (the run or results view's name). */
export interface Candidate {
  /** Undefined: a cell with nothing to show (that run has no such output there). */
  output?: Output;
  source: string;
  /** A difference pane: `output` − this, in a diverging map. */
  minus?: Output;
  /** The reconstruction's colour (its caption's mark). */
  colour?: string;
}

/** Layout: a fixed number of columns (runs × reconstructions), and the panes' captions. */
export interface CompareOptions {
  columns?: number;
  /** Viewers only for the panes near the view (rows scrolled to), at most `maxLive` at once. */
  lazy?: boolean;
  maxLive?: number;
  /** An off-screen pane's stand-in: a slice of its image. */
  placeholder?(output: Output): Promise<HTMLCanvasElement | undefined>;
  /** A pane's viewer has its image (the run view's viewer settings go on it). */
  ready?(nv: import("@niivue/niivue").Niivue): void;
  /** Controls for the bar, before the ROI control (Inputs & outputs: its echo and images). */
  tools?: HTMLElement[];
  /** The bar's note, in place of what is linked. */
  note?: string;
}


/** A short name for a pane: what it is, of which run, from where. */
function title(c: Candidate): string {
  if (!c.output) return c.source;
  const echo = echoOf(c.output.path);
  const coil = coilOf(c.output.path);
  return `${c.minus ? "Difference" : c.output.label}${echo ? ` (echo ${echo}${coil ? `, coil ${coil}` : ""})` : ""} · ${c.output.run.replace(/_/g, " · ")}`;
}

/** One pane: what it shows, its figure, and (while it is on screen) its viewer. */
interface Pane {
  c: Candidate;
  fig: HTMLElement;
  body: HTMLElement;
  view?: NiivueView;
  probe?: Probe;
  diff: boolean;
  /** Being looked at (inside the grid's view, with a margin). */
  near: boolean;
}

export class CompareView implements View {
  readonly element = el("div", "compare-view");
  private readonly panes: Pane[] = [];
  private readonly control = new RoiControl("qsmxt-compare-roi");
  private readonly grid = el("div", "compare-grid");
  private readonly observer: IntersectionObserver | undefined;
  private readonly sameKind: boolean;
  private readonly maxLive: number;
  private linkTimer: ReturnType<typeof setTimeout> | undefined;
  /** Every pane at once fills the window (each pane has its own button too). */
  readonly maximiser = new Maximiser(this.element, () => this.shown());

  /**
   * `options.lazy`: a pane's viewer exists only while it is near the view (at most `maxLive` at
   * once, about 12 WebGL contexts); the others show `placeholder` (a slice), or their name.
   */
  constructor(private readonly vfs: Vfs, picked: Candidate[], private readonly options: CompareOptions = {}) {
    const bar = el("div", "compare-bar");
    // One window/level for all when they are the same kind of image (in the same units); a
    // difference pane keeps its own (symmetric about 0).
    const plain = picked.filter((c) => c.output && !c.minus);
    this.sameKind = plain.every((c) => c.output!.kind === plain[0]?.output!.kind && c.output!.units === plain[0]?.output!.units);
    this.maxLive = options.maxLive ?? 12;
    bar.append(
      el("span", "compare-note", options.note ?? (this.sameKind ? "Crosshairs and window/level are linked." : "Crosshairs are linked (different kinds of image: each keeps its window/level).")),
      ...(options.tools ?? []),
      this.control.element,
      this.maximiser.element,
    );
    this.grid.style.setProperty("--compare-columns", String(options.columns ?? paneColumns(picked.length)));
    for (const c of picked) {
      const fig = el("figure", "compare-pane");
      const caption = el("figcaption", "compare-caption");
      const source = el("span", "compare-source", c.source);
      if (c.colour) source.style.borderLeft = `3px solid ${c.colour}`;
      caption.append(el("strong", "", title(c)), source);
      if (c.output) caption.title = shownPaths(c.output.path);
      const body = el("div", "compare-body");
      fig.append(caption, body);
      this.grid.append(fig);
      const pane: Pane = { c, fig, body, diff: !!c.minus, near: !options.lazy };
      this.panes.push(pane);
      if (!c.output) body.append(el("div", "compare-missing", "Not computed for this run here."));
      else if (options.lazy) this.placeholder(pane);
    }
    this.element.append(bar, this.grid);
    if (options.lazy) this.element.classList.add("lazy");
    if (options.lazy && typeof IntersectionObserver !== "undefined") {
      this.observer = new IntersectionObserver((entries) => {
        for (const e of entries) {
          const pane = this.panes.find((p) => p.fig === e.target);
          if (pane) pane.near = e.isIntersecting;
        }
        this.settle();
      }, { root: this.grid, rootMargin: "150px" });
      for (const p of this.panes) this.observer.observe(p.fig);
    } else for (const p of this.panes) this.mount(p);
  }

  /** Viewers for the panes near the view (the nearest first, at most `maxLive`); the rest let go. */
  private settle(): void {
    const near = this.panes.filter((p) => p.near && p.c.output);
    const keep = new Set(near.slice(0, this.maxLive));
    for (const p of this.panes) if (p.view && !keep.has(p)) this.unmount(p);
    for (const p of keep) if (!p.view) this.mount(p);
  }

  /** A pane off screen: a slice of its image (cheap), else its name. */
  private placeholder(p: Pane): void {
    const box = el("div", "compare-placeholder");
    p.body.replaceChildren(box);
    if (!p.c.output || p.c.minus || !this.options.placeholder) return;
    void this.options.placeholder(p.c.output).then((canvas) => {
      if (canvas && !p.view && box.isConnected) box.replaceChildren(canvas);
    }, () => undefined);
  }

  private mount(p: Pane): void {
    const c = p.c;
    if (!c.output || p.view) return;
    const output = c.output;
    const view = new NiivueView("view-niivue compare-niivue", { isColorbar: false });
    const probe = new Probe(view, {
      units: () => output.units ?? undefined,
      quantity: () => (output.kind === "chi" ? (c.minus ? "Δχ" : "χ") : undefined),
      maskLayer: () => undefined,
    }, this.control);
    p.view = view;
    p.probe = probe;
    // Its Maximise button: the pane with its caption and value fills the window.
    view.maximiser.target = p.fig;
    // Its image, read once more if the first read fails; else said so, with Retry (never blank).
    const note = el("div", "compare-missing");
    note.hidden = true;
    p.body.replaceChildren(view.element, probe.element, note);
    const load = async (tries: number): Promise<void> => {
      // Its files read, then drawn: blurred under a spinner (after 150 ms) until then.
      const token = view.busy(c.minus ? "the difference" : output.label);
      try {
        let bytes = await this.vfs.load(output.path);
        let style = layerStyle(output.kind, false);
        if (c.minus) {
          const diff = differenceNifti(bytes, await this.vfs.load(c.minus.path));
          if (!diff) throw new Error("different grids");
          bytes = diff;
          style = { colormap: "gray", cal_min: -0.05, cal_max: 0.05 };
        }
        if (p.view !== view) return;
        note.hidden = true;
        view.element.hidden = false;
        const layers = [{ name: output.path.split("/").pop()!, bytes, ...style }];
        // Loaded again on a new NiiVue, should the context pool park the pane.
        await view.show(async (nv) => {
          await loadLayers(nv, layers);
          // Its own starting window, by kind (a wrapped phase over its range, χ symmetric in ppm).
          const vol = nv.volumes[0];
          const w = !c.minus && vol?.img ? paneWindow(output.kind, vol.img as ArrayLike<number>, vol.hdr?.scl_slope, vol.hdr?.scl_inter) : undefined;
          if (vol && w) {
            vol.cal_min = w[0];
            vol.cal_max = w[1];
            nv.updateGLVolume();
          }
          // A difference: blue (B larger) through black (the same) to red (A larger).
          if (c.minus) {
            nv.addColormap("qsmxt-diff", { R: [70, 0, 255], G: [130, 0, 70], B: [255, 0, 40], A: [255, 255, 255], I: [0, 128, 255] });
            const v = nv.volumes[0];
            if (v) nv.setColormap(v.id, "qsmxt-diff");
          }
        }, c.minus ? "the difference" : output.label);
        this.options.ready?.(view.nv);
        // A new NiiVue (parked, then back): its settings and links again.
        view.onAttach((nv) => {
          this.options.ready?.(nv);
          this.relinkSoon();
        });
        this.relinkSoon();
      } catch {
        view.idle(token);
        if (p.view !== view) return;
        if (tries > 0) {
          await new Promise((r) => setTimeout(r, 700));
          return load(tries - 1);
        }
        view.element.hidden = true;
        const retry = el("button", "run-head-button", "Retry");
        retry.type = "button";
        retry.addEventListener("click", () => void load(0));
        note.replaceChildren(el("span", "", c.minus ? "No difference: the two are not on the same grid, or one is missing." : "Not available for this run."), retry);
        note.hidden = false;
      }
    };
    void load(1);
  }

  private unmount(p: Pane): void {
    p.probe?.dispose();
    p.view?.dispose();
    p.view = undefined;
    p.probe = undefined;
    this.placeholder(p);
    this.relinkSoon();
  }

  /** The viewers there are now linked: the same window/level to start with, crosshairs (and
   * contrast) passed on to each other. */
  private relinkSoon(): void {
    clearTimeout(this.linkTimer);
    this.linkTimer = setTimeout(() => this.relink(), 150);
  }

  private relink(): void {
    const live = this.panes.filter((p) => p.view && p.view.nv.volumes.length);
    const plain = live.filter((p) => !p.diff).map((p) => p.view!.nv);
    const all = live.map((p) => p.view!.nv);
    const first = plain[0]?.volumes[0];
    if (this.sameKind && first) {
      for (const nv of plain.slice(1)) {
        const v = nv.volumes[0];
        if (!v || (v.cal_min === first.cal_min && v.cal_max === first.cal_max)) continue;
        v.cal_min = first.cal_min;
        v.cal_max = first.cal_max;
        nv.updateGLVolume();
      }
    }
    // Crosshairs across every pane; window/level too, unless a difference pane is among them.
    const diffs = all.length !== plain.length;
    for (const nv of all) {
      nv.broadcastTo(all.filter((other) => other !== nv), { "2d": true, "3d": true, ...(this.sameKind && !diffs ? { cal_min: true, cal_max: true } : {}) });
    }
  }

  shown(): void {
    for (const p of this.panes) p.view?.shown();
  }

  /** Runs `work` on each pane's viewer once it is attached (the run view's viewer settings). */
  eachViewer(work: (nv: import("@niivue/niivue").Niivue) => void): void {
    for (const p of this.panes) if (p.view) void p.view.whenReady(work);
  }

  get niivue(): View["niivue"] {
    return this.panes.find((p) => p.view)?.view?.nv;
  }

  dispose(): void {
    this.maximiser.dispose();
    this.observer?.disconnect();
    clearTimeout(this.linkTimer);
    for (const p of this.panes) {
      p.probe?.dispose();
      p.view?.dispose();
    }
    this.panes.length = 0;
    this.element.remove();
  }
}
