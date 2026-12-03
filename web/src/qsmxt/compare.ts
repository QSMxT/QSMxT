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

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

/** An output to offer, with where it is from (the run or results view's name). */
export interface Candidate {
  output: Output;
  source: string;
}


/** A short name for a pane: what it is, of which run, from where. */
function title(c: Candidate): string {
  const echo = c.output.path.match(/_echo-(\d+)_/)?.[1];
  return `${c.output.label}${echo ? ` (echo ${echo})` : ""} · ${c.output.run.replace(/_/g, " · ")}`;
}

export class CompareView implements View {
  readonly element = el("div", "compare-view");
  private readonly panes: { view: NiivueView; probe: Probe }[] = [];
  private readonly control = new RoiControl("qsmxt-compare-roi");

  constructor(vfs: Vfs, picked: Candidate[]) {
    const bar = el("div", "compare-bar");
    // One window/level for all when they are the same kind of image (in the same units).
    const sameKind = picked.every((c) => c.output.kind === picked[0].output.kind && c.output.units === picked[0].output.units);
    bar.append(
      el("span", "compare-note", sameKind ? "Crosshairs and window/level are linked." : "Crosshairs are linked (different kinds of image: each keeps its window/level)."),
      this.control.element,
    );
    const grid = el("div", "compare-grid");
    grid.style.setProperty("--compare-columns", String(picked.length <= 3 ? picked.length : Math.ceil(picked.length / 2)));
    for (const c of picked) {
      const pane = el("figure", "compare-pane");
      const caption = el("figcaption", "compare-caption");
      caption.append(el("strong", "", title(c)), el("span", "compare-source", c.source));
      caption.title = shownPaths(c.output.path);
      const view = new NiivueView("view-niivue compare-niivue", { isColorbar: false });
      const probe = new Probe(view.nv, {
        units: () => c.output.units ?? undefined,
        quantity: () => (c.output.kind === "chi" ? "χ" : undefined),
        maskLayer: () => undefined,
      }, this.control);
      pane.append(caption, view.element, probe.element);
      grid.append(pane);
      this.panes.push({ view, probe });
      // Its image, read once more if the first read fails; else said so, with Retry (never blank).
      const note = el("div", "compare-missing");
      note.hidden = true;
      pane.append(note);
      const load = async (tries: number): Promise<void> => {
        try {
          const bytes = await vfs.load(c.output.path);
          note.hidden = true;
          view.element.hidden = false;
          await view.load([{ name: c.output.path.split("/").pop()!, bytes, ...layerStyle(c.output.kind, false) }]);
        } catch {
          if (tries > 0) {
            await new Promise((r) => setTimeout(r, 700));
            return load(tries - 1);
          }
          view.element.hidden = true;
          const retry = el("button", "run-head-button", "Retry");
          retry.type = "button";
          retry.addEventListener("click", () => void load(0));
          note.replaceChildren(el("span", "", "Not available for this run."), retry);
          note.hidden = false;
        }
      };
      void load(1);
    }
    this.element.append(bar, grid);
    // Linked once every pane has its image: the same window/level to start with, then each
    // pane passes on crosshair moves (and contrast changes) to the others.
    void Promise.all(this.panes.map((p) => p.view.whenReady(() => {}))).then(() => {
      const nvs = this.panes.map((p) => p.view.nv);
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
      for (const nv of nvs) {
        nv.broadcastTo(nvs.filter((other) => other !== nv), { "2d": true, "3d": true, ...(sameKind ? { cal_min: true, cal_max: true } : {}) });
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
