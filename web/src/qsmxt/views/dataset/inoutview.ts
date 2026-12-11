/**
 * Inputs & outputs: one run's input images and outputs side by side in the Data tab's viewer (a
 * CompareView: crosshairs linked, each pane its own window by kind), with the echo and the images
 * chosen in its bar. Opened from the Steps and outputs panel's button and a run's right-click menu.
 */
import { CompareView } from "../../compare.ts";
import { defaultInOut, inOutChoices, MAX_PANES, type InOutChoice } from "../../inout.ts";
import { runLabel } from "../../runhead.ts";
import { coilOf, echoesOf, echoOf } from "../../../model/bids.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";

/** What Inputs & outputs shows: the run, the echo of per-echo images (the coil of per-coil ones), and the images (keys). */
export interface InOut {
  run: string;
  echo: number;
  coil?: number;
  keys: string[];
}

/** The run's outputs to offer: of the reconstruction shown, else the one the run has results in. */
function outputsOf(v: RunView, run: string) {
  const all = v.state.outputs.filter((o) => o.run === run && !o.input);
  if (!v.state.sources) return all;
  const src = v.activeSource && all.some((o) => v.srcOf(o) === v.activeSource) ? v.activeSource : all.length ? v.srcOf(all[all.length - 1]) : undefined;
  return all.filter((o) => v.srcOf(o) === src);
}

/** The run Inputs & outputs would open on now: the one shown, else the first chosen or shown in the grid. */
export function inOutRun(v: RunView): string | undefined {
  const grid = v.mode === "grid" && !v.gridArea.hidden;
  const run = grid ? v.tableChosen[0] ?? v.gridRuns()[0] : v.selected ?? v.state.runs[0];
  return run && !v.isGroup(run) ? run : undefined;
}

/** Shows run `run`'s inputs and outputs side by side (`keys`, `echo`, `coil`: what; else as last, else the defaults). */
export function showInOut(v: RunView, run = inOutRun(v), keys?: string[], echo?: number, coil?: number): void {
  if (!run) return;
  const before = v.inout?.run === run ? v.inout : undefined;
  const at = before ? v.compare?.niivue?.scene.crosshairPos : undefined;
  // From the tiles (or another run): that run's own view first.
  if (v.mode !== "detail" || !v.gridArea.hidden || v.selected !== run) v.openDetail(run);
  const e = echo ?? before?.echo ?? 1;
  const c = coil ?? before?.coil;
  const choices = inOutChoices(v.inputsOf(run), outputsOf(v, run), run, e, c);
  const want = (keys ?? before?.keys ?? defaultInOut(choices)).filter((k) => choices.some((c) => c.key === k));
  const chosen = want.length ? want : defaultInOut(choices);
  v.following = false;
  v.followBox.checked = false;
  // The slice and crosshair where they were (another echo, an image added).
  const pos = at ? [at[0], at[1], at[2]] : undefined;
  v.dropPanes();
  if (!chosen.length) {
    v.inout = undefined;
    v.host.note?.(`${runLabel(run)} has no images to compare`);
    return v.leaveCompare();
  }
  v.inout = { run, echo: e, coil: c, keys: chosen };
  const picked = chosen.map((k) => choices.find((c) => c.key === k)!);
  v.compare = new CompareView(v.host.vfs, picked.map((c) => ({ output: c.output, source: c.output.input ? "input" : "output" })), {
    note: "Crosshairs are linked; each image has its own window.",
    tools: tools(v, run, choices, e, c),
    ready: (nv) => {
      v.look.apply(nv);
      if (pos && nv.volumes.length) {
        nv.scene.crosshairPos = [pos[0], pos[1], pos[2]] as typeof nv.scene.crosshairPos;
        nv.drawScene();
      }
    },
  });
  v.compared = picked.map((c) => c.output);
  v.viewer.element.hidden = true;
  v.stageNote.hidden = true;
  v.stage.append(v.compare.element);
  v.compare.shown();
  v.compare.eachViewer((nv) => v.look.apply(nv));
  v.captionText.textContent = `Inputs & outputs of ${runLabel(run)} · a plain click on an output shows one again`;
  v.renderSteps();
}

/** The bar's controls: the echo (of the per-echo images), the coil (of uncombined coils' images) and which images (at most six). */
function tools(v: RunView, run: string, choices: InOutChoice[], echo: number, coil: number | undefined): HTMLElement[] {
  const out: HTMLElement[] = [];
  const picker = (name: string, aria: string, values: number[], at: number, show: (n: number) => void) => {
    const label = el("label", "inout-echo", `${name} `);
    const select = el("select");
    select.setAttribute("aria-label", aria);
    for (const n of values) {
      const opt = el("option", "", String(n));
      opt.value = String(n);
      opt.selected = n === at;
      select.append(opt);
    }
    select.addEventListener("change", () => show(Number(select.value)));
    label.append(select);
    out.push(label);
  };
  const echoes = echoesOf(v.inputsOf(run));
  if (echoes.length > 1 && choices.some((c) => c.perEcho)) {
    picker("Echo", "Echo of the per-echo images", echoes, echo, (n) => showInOut(v, run, v.inout?.keys, n, coil));
  }
  // Uncombined coils: which coil's images the per-coil images show (the combined ones are their own images).
  const coils = [...new Set(choices.flatMap((c) => c.coils))].sort((a, b) => a - b);
  if (coils.length > 1) {
    picker("Coil", "Receive coil of the per-coil images", coils, coil ?? coils[0], (n) => showInOut(v, run, v.inout?.keys, echo, n));
  }
  const group = el("span", "inout-images");
  group.role = "group";
  group.setAttribute("aria-label", "Images shown");
  const keys = v.inout?.keys ?? [];
  for (const c of choices) {
    const on = keys.includes(c.key);
    const b = el("button", `inout-chip${on ? " on" : ""}`, c.name);
    b.type = "button";
    b.setAttribute("aria-pressed", String(on));
    const full = !on && keys.length >= MAX_PANES;
    b.disabled = full || (on && keys.length === 1);
    b.title = full ? `At most ${MAX_PANES} images: take one out first` : `${on ? "Take out" : "Add"} ${c.name}${c.perEcho ? ` (echo ${echoOf(c.output.path) ?? echo}${c.coils.length > 1 ? `, coil ${coilOf(c.output.path)}` : ""})` : ""}`;
    b.addEventListener("click", () => {
      const now = v.inout?.keys ?? [];
      // In pipeline order (the choices').
      const next = on ? now.filter((k) => k !== c.key) : choices.map((x) => x.key).filter((k) => now.includes(k) || k === c.key);
      showInOut(v, run, next, echo, coil);
    });
    group.append(b);
  }
  out.push(group);
  return out;
}
