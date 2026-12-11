/** The Data tab's viewer: the image shown with its masks, outputs side by side, following a run as it writes them, and landing on the χ map when it ends. */
import { layerStyle, type Layer } from "../../volumes.ts";
import { CompareView } from "../../compare.ts";
import { stepOutput } from "../../../model/pick.ts";
import { runLabel } from "../../runhead.ts";
import { chiMap, type Output } from "../../../model/types.ts";
import { coilOf, coilsOf, echoesOf, echoOf } from "../../../model/bids.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import { defaultInput, MASK_COLOURS, NIFTI, SHOWN } from "./shared.ts";

/** The image, the masks over it, and the caption. */
export function redraw(v: RunView): void {
  // The files are read first where they are kept in the browser and not read yet; a later
  // redraw supersedes one still reading.
  const token = ++v.redraws;
  // A file read once more if the first read races its writing, and given up after 60 s.
  const read = async (o: Output, overlay: boolean): Promise<Layer | undefined> => {
    for (let attempt = 0; attempt < 2; attempt++) {
      try {
        const bytes = await Promise.race([v.host.vfs.load(o.path), new Promise<never>((_, no) => setTimeout(() => no(new Error("timeout")), 60_000))]);
        return { name: o.path.split("/").pop()!, bytes, ...layerStyle(o.kind, overlay) };
      } catch {
        if (attempt === 0) await new Promise((r) => setTimeout(r, 700));
      }
    }
    return undefined;
  };
  const masksOn = [...v.masks];
  // Loading: the image before blurred under a spinner (after 150 ms) until the new one has drawn.
  const what = v.base ? `${v.base.label}${echoOf(v.base.path) !== undefined ? ` (echo ${echoOf(v.base.path)}${coilOf(v.base.path) !== undefined ? `, coil ${coilOf(v.base.path)}` : ""})` : ""}` : undefined;
  if (v.base) v.viewer.busy(what);
  void (async () => {
    const layers: Layer[] = [];
    const base = v.base && await read(v.base, false);
    if (base) layers.push(base);
    if (token !== v.redraws) return;
    // Nothing to read: said so, never an endless "loading".
    // Panes side by side shown meanwhile (Inputs & outputs opened on a run): they keep the stage.
    v.stageNote.hidden = !!base || !v.base || !!v.compare;
    v.viewer.element.hidden = (!base && !!v.base) || !!v.compare;
    if (v.base && !base) {
      v.viewer.idle();
      const b = v.base;
      const n = b.input ? echoesOf(v.inputsOf(b.run).filter((x) => x.label === b.label)).length : 0;
      const retry = el("button", "run-head-button", "Retry");
      retry.type = "button";
      retry.addEventListener("click", () => v.redraw());
      v.stageNote.replaceChildren(el("span", "", `${b.label}: not available for ${runLabel(b.run)}${n ? ` (${n} echo${n === 1 ? "" : "es"})` : ""}.`), retry);
      return;
    }
    const maskLayers: number[] = [];
    if (base) {
      for (const [i, m] of masksOn.entries()) {
        const layer = await read(m, true);
        if (!layer) continue;
        layer.colormap = MASK_COLOURS[i % MASK_COLOURS.length];
        layer.opacity = v.maskControl.opacity;
        maskLayers.push(layers.length);
        layers.push(layer);
      }
    }
    if (token !== v.redraws) return;
    v.maskLayers = maskLayers;
    v.maskControl.element.hidden = !maskLayers.length;
    if (!layers.length) v.viewer.idle();
    if (layers.length) {
      v.viewer.set(layers, what);
      v.viewer.ready((nv) => v.look.apply(nv));
    }
  })();
  const masks = v.masks.length ? ` with ${v.masks.map((m, i) => `${m.label} (${MASK_COLOURS[i % MASK_COLOURS.length]})`).join(", ")}` : "";
  // Of an output per echo (and per coil): which, of how many this run has.
  const b = v.base;
  const e = b && echoOf(b.path);
  const c = b && coilOf(b.path);
  const like = b && e !== undefined ? (b.input ? v.inputsOf(b.run) : v.state.outputs).filter((x) => x.run === b.run && x.label === b.label && echoOf(x.path) !== undefined) : [];
  const which = e !== undefined && e !== null ? ` · echo ${e} of ${echoesOf(like).length}${c !== undefined && c !== null ? `, coil ${c} of ${coilsOf(like).length}` : ""}` : "";
  v.captionText.textContent = b ? `${b.label}${which}${masks}${b.units ? ` · ${b.units}` : ""}` : "";
  v.renderSteps();
}

/** The mask control's setting on every mask drawn over the image. */
export function applyMask(v: RunView): void {
  const nv = v.viewer.niivue;
  if (!nv) return;
  for (const i of v.maskLayers) if (nv.volumes[i]) nv.setOpacity(i, v.maskControl.opacity);
  nv.updateGLVolume();
}

/** The viewer settings on every viewer shown. */
export function applyLook(v: RunView): void {
  v.viewer.ready((nv) => v.look.apply(nv));
  v.compare?.eachViewer((nv) => v.look.apply(nv, v.paneplane()));
}

/** Several runs side by side: their panes in the grid's plane alone (else every pane as set). */
export function paneplane(v: RunView): "axial" | "coronal" | "sagittal" | undefined {
  return v.viewSig.includes(",") ? v.grid?.plane ?? "axial" : undefined;
}

/** Ctrl/Shift-click: `o` in or out of the outputs shown side by side. */
export function toggleCompared(v: RunView, o: Output): void {
  if (!v.compared.length && v.base && v.base.path !== o.path) v.compared = [v.base];
  v.compared = v.compared.some((x) => x.path === o.path) ? v.compared.filter((x) => x.path !== o.path) : [...v.compared, o];
  v.showCompared();
}

export function showCompared(v: RunView): void {
  v.inout = undefined;
  // The panes before go entirely (their viewers and DOM), never left black under new ones.
  v.dropPanes();
  if (v.compared.length < 2) {
    v.leaveCompare();
    return;
  }
  v.compare = new CompareView(v.host.vfs, v.compared.map((output) => ({ output, source: runLabel(output.run) })));
  v.viewer.element.hidden = true;
  v.stageNote.hidden = true;
  v.stage.append(v.compare.element);
  v.compare.shown();
  v.compare.eachViewer((nv) => v.look.apply(nv, v.paneplane()));
  v.captionText.textContent = `${v.compared.length} side by side · a plain click shows one again`;
  v.renderSteps();
}

/** Removes the side-by-side panes (viewers disposed, DOM gone), and any stray ones. */
export function dropPanes(v: RunView): void {
  v.compare?.dispose();
  v.compare = undefined;
  for (const stray of v.stage.querySelectorAll(":scope > .compare-view")) stray.remove();
}

/** Back to one image. */
export function leaveCompare(v: RunView): void {
  v.inout = undefined;
  if (!v.compare && !v.compared.length && !v.stage.querySelector(":scope > .compare-view")) return;
  v.dropPanes();
  v.compared = [];
  v.viewer.element.hidden = false;
  v.viewer.shown?.();
}

/**
 * Shows `output`: an image as the base (the masks that are on stay over it), a mask turned on
 * or off over the image.
 */
export function show(v: RunView, output: Output, followed = false): void {
  if (!output.input && v.state.sources) v.setActive(v.srcOf(output));
  if (output.run !== v.selected && v.state.runs.length > 1) {
    // Another run's output (following a run of several): its run is the one shown now.
    if (v.base?.run !== output.run) v.base = undefined;
    v.masks = v.masks.filter((m) => m.run === output.run);
    v.selected = output.run;
    v.renderHead();
  }
  v.leaveCompare();
  v.selectedOutput = output;
  if (output.kind === "mask" && v.base) {
    // Following the run: its newest mask over the image, in place of the one before.
    if (followed) {
      v.masks = [output];
      return v.redraw();
    }
    return v.toggleMask(output);
  }
  v.base = output;
  v.redraw();
}

/** Turns mask `m` on or off over the image (`on`: on). */
export function toggleMask(v: RunView, m: Output, on?: boolean): void {
  const has = v.masks.some((x) => x.path === m.path);
  if (has && on !== true) v.masks = v.masks.filter((x) => x.path !== m.path);
  else if (!has) v.masks.push(m);
  v.selectedOutput = m;
  v.redraw();
}

/** A click on an output: shows it (a mask on or off); with Ctrl or Shift, side by side. */
export function pick(v: RunView, output: Output, event?: MouseEvent): void {
  v.following = false;
  v.followBox.checked = false;
  if (event && (event.ctrlKey || event.metaKey || event.shiftKey) && NIFTI.test(output.path)) return v.toggleCompared(output);
  // Several runs chosen in the table: that output of each, side by side.
  // The output chosen in its source (modes.ts gridColumn): All runs show it too.
  if (NIFTI.test(output.path) && output.kind !== "mask") v.ui.picks.set(output.input || !v.state.sources ? "" : v.srcOf(output), { label: output.label, echo: echoOf(output.path) });
  if (v.tableChosen.length > 1 && NIFTI.test(output.path)) return v.showRuns(v.tableChosen, output);
  v.show(output);
}

/** A step finished: a pill clicked while it ran shows its output; following, its newest image. */
export function stepFinished(v: RunView, run: string, step: string, dir: string | undefined): void {
  const s = v.state;
  const source = s.sources && dir !== undefined && s.sources.some((x) => x.deriv === dir) ? dir : undefined;
  const waited = v.awaiting;
  if (waited && waited.run === run && waited.step === step && (!source || source === waited.source)) {
    const part = s.sources?.find((x) => x.deriv === waited.source)?.state ?? s;
    const made = stepOutput(part, waited.run, waited.step);
    if (made) {
      v.awaiting = undefined;
      v.show({ ...made, source: s.sources ? waited.source : undefined });
      return;
    }
  }
  // Following the run: its step's newest image, now that the step (and its files) is done.
  if (!v.following) return;
  const done = s.outputs.filter((o) => o.run === run && o.step === step && (!source || v.srcOf(o) === source) && NIFTI.test(o.path) && SHOWN.has(o.kind)).pop();
  if (done) v.show(done, true);
}

export function finish(v: RunView): void {
  const s = v.activeState();
  v.renderHead();
  const chi = chiMap(s, s.runs.length > 1 ? v.selected : undefined);
  // No results (the dataset view): the inputs' default (modes.ts gridColumn), the magnitude's first echo.
  const input = !chi && v.selected ? defaultInput(v.inputsOf(v.selected)) : undefined;
  if (input) v.show(input);
  // The run lands on its χ map (the run shown's).
  if (chi) {
    v.following = true;
    v.followBox.checked = true;
    v.show(chiMap(s, v.selected) ?? chi);
    if (s.saved) {
      v.following = false;
      v.followBox.checked = false;
    }
  }
  if (!s.saved && s.finished?.ok) v.captionText.textContent = `Finished: ${v.captionText.textContent}`;
  if (v.tab !== "images") v.showTab(v.tab);
  // A dataset opens on its tiles, one run or many (whichever reconstruction has the most results);
  // a run's own tab of one run on its images.
  if (s.saved && (v.state.sources ? v.state.runs.length > 0 : s.runs.length > 1)) {
    // On what the Showing list shows (modes.ts gridColumn).
    v.showGrid();
  }
}
