/**
 * NiiVue views of the page's NIfTI files that change after they open: a run's latest output, or
 * one volume over another ("Overlay on…").
 */
import { NiivueView, type NiivueSource, type VolumeLayer } from "../app/niivueview.ts";
import type { View } from "../app/viewers.ts";
import type { Maximiser } from "../app/maximise.ts";

export type Layer = VolumeLayer;

/** How a layer of this kind of output shows best. */
export function layerStyle(kind: string | undefined, overlay: boolean): Partial<Layer> {
  if (kind === "mask" || kind === "segmentation") return overlay ? { colormap: "red", opacity: 0.35 } : { colormap: "gray" };
  if (kind === "chi") return { colormap: "gray", cal_min: -0.1, cal_max: 0.1, opacity: overlay ? 0.7 : 1 };
  if (overlay) return { colormap: "warm", opacity: 0.6 };
  return { colormap: "gray" };
}

export interface LayeredView extends View {
  /** Shows these layers, the first at the bottom (`label`: what, while it loads). */
  set(layers: Layer[], label?: string): void;
  /** Loading `label` (its files read first): blurred under a spinner until `set` has drawn, or `idle`. */
  busy(label?: string): void;
  idle(): void;
  /** Runs `work` once the view is attached (after the loads before it). */
  ready(work: (nv: import("@niivue/niivue").Niivue) => void): void;
  /** Its NiiVue view, for holders (the probe): its NiiVue may change (the context pool). */
  readonly source: NiivueSource;
  /** Its Maximise button (its target: the view, or what holds it with its controls). */
  readonly maximiser: Maximiser;
}

export function layeredView(initial: Layer[] = []): LayeredView {
  const view = new NiivueView("view-niivue", { isColorbar: false });
  let pending: Layer[] | undefined = initial;
  return {
    element: view.element,
    get niivue() { return view.nv; },
    source: view,
    maximiser: view.maximiser,
    shown: () => {
      view.shown();
      // The first layers wait for the first show (a hidden canvas has no size).
      if (pending) void view.load(pending);
      pending = undefined;
    },
    set: (layers, label) => {
      if (pending) pending = layers;
      else void view.load(layers, label);
    },
    busy: (label) => void view.busy(label),
    idle: () => view.idle(),
    ready: (work) => void view.whenReady(work),
    dispose: () => {
      pending = undefined;
      view.dispose();
    },
  };
}
