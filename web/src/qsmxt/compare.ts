/**
 * Compare: two or more outputs side by side (a χ map from two runs, two algorithms' maps, a map
 * and its field), with linked crosshairs and, when they are the same kind of image, the same
 * window/level (a contrast change in one is made in all). Each pane shows the value under the
 * crosshair, and one ROI control gives each pane's statistics over the same region.
 */
import { NiivueView } from "../app/niivueview.ts";
import { shownPaths } from "../app/paths.ts";
import type { View } from "../app/viewers.ts";
import { Probe, RoiControl } from "./probe.ts";
import type { Output } from "./runview.ts";
import type { Vfs } from "./vfs.ts";
import { layerStyle } from "./volumes.ts";
import { differenceNifti } from "./nifti.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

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
}


/** A short name for a pane: what it is, of which run, from where. */
function title(c: Candidate): string {
  if (!c.output) return c.source;
  const echo = c.output.path.match(/_echo-(\d+)_/)?.[1];
  return `${c.minus ? "Difference" : c.output.label}${echo ? ` (echo ${echo})` : ""} · ${c.output.run.replace(/_/g, " · ")}`;
}

export class CompareView implements View {
  readonly element = el("div", "compare-view");
  private readonly panes: { view: NiivueView; probe: Probe; diff: boolean }[] = [];
  private readonly control = new RoiControl("qsmxt-compare-roi");

  constructor(vfs: Vfs, picked: Candidate[], options: CompareOptions = {}) {
    const bar = el("div", "compare-bar");
    // One window/level for all when they are the same kind of image (in the same units); a
    // difference pane keeps its own (symmetric about 0).
    const plain = picked.filter((c) => c.output && !c.minus);
    const sameKind = plain.every((c) => c.output!.kind === plain[0]?.output!.kind && c.output!.units === plain[0]?.output!.units);
    bar.append(
      el("span", "compare-note", sameKind ? "Crosshairs and window/level are linked." : "Crosshairs are linked (different kinds of image: each keeps its window/level)."),
      this.control.element,
    );
    const grid = el("div", "compare-grid");
    grid.style.setProperty("--compare-columns", String(options.columns ?? (picked.length <= 3 ? picked.length : Math.ceil(picked.length / 2))));
    for (const c of picked) {
      const pane = el("figure", "compare-pane");
      const caption = el("figcaption", "compare-caption");
      const source = el("span", "compare-source", c.source);
      if (c.colour) source.style.borderLeft = `3px solid ${c.colour}`;
      caption.append(el("strong", "", title(c)), source);
      if (c.output) caption.title = shownPaths(c.output.path);
      if (!c.output) {
        pane.append(caption, el("div", "compare-missing", "Not computed for this run here."));
        grid.append(pane);
        continue;
      }
      const output = c.output;
      const view = new NiivueView("view-niivue compare-niivue", { isColorbar: false });
      const probe = new Probe(view.nv, {
        units: () => output.units ?? undefined,
        quantity: () => (output.kind === "chi" ? (c.minus ? "Δχ" : "χ") : undefined),
        maskLayer: () => undefined,
      }, this.control);
      pane.append(caption, view.element, probe.element);
      grid.append(pane);
      this.panes.push({ view, probe, diff: !!c.minus });
      // Its image, read once more if the first read fails; else said so, with Retry (never blank).
      const note = el("div", "compare-missing");
      note.hidden = true;
      pane.append(note);
      const load = async (tries: number): Promise<void> => {
        try {
          let bytes = await vfs.load(output.path);
          let style = layerStyle(output.kind, false);
          if (c.minus) {
            const diff = differenceNifti(bytes, await vfs.load(c.minus.path));
            if (!diff) throw new Error("different grids");
            bytes = diff;
            style = { colormap: "blue2red", cal_min: -0.05, cal_max: 0.05 };
          }
          note.hidden = true;
          view.element.hidden = false;
          await view.load([{ name: output.path.split("/").pop()!, bytes, ...style }]);
          // A difference: blue (B larger) through black (the same) to red (A larger).
          if (c.minus) {
            await view.whenReady((nv) => {
              nv.addColormap("qsmxt-diff", { R: [70, 0, 255], G: [130, 0, 70], B: [255, 0, 40], A: [255, 255, 255], I: [0, 128, 255] });
              const v = nv.volumes[0];
              if (v) nv.setColormap(v.id, "qsmxt-diff");
            });
          }
        } catch {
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
    this.element.append(bar, grid);
    // Linked once every pane has its image: the same window/level to start with, then each
    // pane passes on crosshair moves (and contrast changes) to the others.
    void Promise.all(this.panes.map((p) => p.view.whenReady(() => {}))).then(() => {
      const nvs = this.panes.filter((p) => !p.diff).map((p) => p.view.nv);
      const all = this.panes.map((p) => p.view.nv);
      const first = nvs[0]?.volumes[0];
      if (sameKind && first) {
        for (const nv of nvs.slice(1)) {
          const v = nv.volumes[0];
          if (!v) continue;
          v.cal_min = first.cal_min;
          v.cal_max = first.cal_max;
          nv.updateGLVolume();
        }
      }
      // Crosshairs linked across every pane; window/level too, unless a difference pane is among
      // them (it keeps its own, symmetric about 0; the others start on the same window).
      const diffs = all.length !== nvs.length;
      for (const nv of all) {
        nv.broadcastTo(all.filter((other) => other !== nv), { "2d": true, "3d": true, ...(sameKind && !diffs ? { cal_min: true, cal_max: true } : {}) });
      }
    });
  }

  shown(): void {
    for (const p of this.panes) p.view.shown();
  }

  /** Runs `work` on each pane's viewer once it is attached (the run view's viewer settings). */
  eachViewer(work: (nv: import("@niivue/niivue").Niivue) => void): void {
    for (const p of this.panes) void p.view.whenReady(work);
  }

  get niivue(): View["niivue"] {
    return this.panes[0]?.view.nv;
  }

  dispose(): void {
    for (const p of this.panes) {
      p.probe.dispose();
      p.view.dispose();
    }
    this.panes.length = 0;
    this.element.remove();
  }
}
