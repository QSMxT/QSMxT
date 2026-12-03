/**
 * The runs table's Processing tab: one row per run of the active pipeline, its time and peak
 * memory, and its steps (every planned one from the start) as a strip of labelled pills: pending
 * (outlined; dashed when the scan decides), running (filled, pulsing), done (filled), failed
 * (red), cached or skipped (muted). A pill opens that step's main output of that run in the
 * viewer above. Made again from the run's events as they come (runview.ts), as the sidebar is.
 */
import type { Output, PlannedStep, RunState, Step } from "./runview.ts";
import { runStatus, seconds } from "./runview.ts";
import { runLabel } from "./runhead.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export type NodeState = "pending" | "running" | "done" | "failed" | "skipped" | "cached";

/** Each step's short name on its pill, and its abbreviation when the strip is narrow. */
const SHORT: Record<string, [string, string]> = {
  load: ["Load", "Ld"], complex_to_mag_phase: ["Mag/Phase", "M/P"], scale_phase: ["Scale", "Sc"], combine_coils: ["Coils", "Co"],
  tukey_window: ["Tukey", "Tk"], resample_axial: ["Resample", "Rs"], inhomog: ["Inhomog", "Ih"], magnitude: ["Combine", "Cb"],
  mask: ["Mask", "Mk"], "mask-reliable": ["Mask 2", "Mk2"], motion: ["Motion", "Mo"], swi: ["SWI", "SWI"], segmentation: ["Seg", "Sg"],
  t2star_r2star: ["R2*", "R2*"], r2_r2prime: ["R2′", "R2′"], unwrap: ["Field", "Fd"], bgremove: ["BFR", "BFR"], "bgremove-reliable": ["BFR 2", "BF2"],
  invert: ["Inversion", "Inv"], "invert-reliable": ["Inversion 2", "In2"], tgv: ["TGV", "TGV"], "tgv-reliable": ["TGV 2", "TG2"],
  qsmart: ["QSMART", "QM"], "qsmart-reliable": ["QSMART 2", "QM2"], twopass: ["Two-pass", "2P"], reference: ["Ref", "Ref"],
  "reference-singlepass": ["Ref 1", "Rf1"], smwi: ["SMWI", "SM"], chi_separation: ["χ-sep", "χs"], analysis: ["Stats", "St"], output_space: ["Regrid", "Rg"],
};

/** A step's pill names: [short, abbreviation]. */
export function shortName(step: string, label: string): [string, string] {
  return SHORT[step] ?? [label.split(/\s+/)[0], label.slice(0, 3)];
}

export interface ProcessingHost {
  /** The runs shown (the Metadata table's filtered rows, in its order). */
  runs: string[];
  /** The runs chosen (marked). */
  chosen: string[];
  /** Each run's peak memory, if known. */
  peak(run: string): number | undefined;
  /** A row's click: that run chosen (as a row of the Metadata table). */
  choose(run: string, mode: "only" | "toggle" | "range"): void;
  /** A pill's click: that step's output of that run in the viewer (undefined: not made yet). */
  open(run: string, output: Output | undefined, step: PlannedStep): void;
  /** Whether a run is one of the run going now's (else, while one goes, "not in this run"). */
  inRun?(run: string): boolean;
}

/**
 * A run's steps in order: its plan's (every step it will take), with any step it took that the
 * plan did not list after the planned one before it; without a plan, the steps taken.
 */
export function runSteps(state: RunState, run: string): PlannedStep[] {
  const out: PlannedStep[] = (state.plans?.[run] ?? []).map((p) => ({ ...p }));
  let at = -1;
  for (const s of state.steps.filter((x) => x.run === run)) {
    const i = out.findIndex((x) => x.step === s.step);
    if (i >= 0) at = i;
    else out.splice(++at, 0, { step: s.step, label: s.label });
  }
  return out;
}

/** What a run's step is at: its record of it, else pending (or skipped, the run over). */
export function nodeState(state: RunState, run: string, step: string): { state: NodeState; record?: Step } {
  const record = [...state.steps].reverse().find((x) => x.run === run && x.step === step);
  if (!record) {
    const status = runStatus(state, run);
    return { state: status === "done" || status === "failed" ? "skipped" : "pending" };
  }
  if (record.failed || record.stopped) return { state: "failed", record };
  if (record.cached) return { state: "cached", record };
  if (record.seconds === undefined) return { state: "running", record };
  return { state: "done", record };
}

/** Of a step's outputs, its main or final one: the published, else by the step's kind, else its last image. */
export function stepOutput(state: RunState, run: string, step: string): Output | undefined {
  const outs = state.outputs.filter((o) => o.run === run && o.step === step && /\.nii(\.gz)?$/i.test(o.path));
  const kind: Record<string, string> = { mask: "mask", bgremove: "field", unwrap: "field", invert: "chi", reference: "chi", magnitude: "magnitude", scale_phase: "phase" };
  return outs.find((o) => o.published && o.kind === "chi") ?? outs.find((o) => o.kind === kind[step]) ?? outs.filter((o) => o.published).pop() ?? outs.pop();
}

export function processingTable(state: RunState, host: ProcessingHost): HTMLElement {
  const box = el("div", "processing-box");
  const wrap = el("div", "dataset-table-wrap");
  const table = el("table", "dataset-table processing-table");
  const head = el("tr");
  for (const c of ["Run", "Time", "Memory", "Steps"]) head.append(el("th", c === "Steps" ? "processing-steps-head" : "", c));
  let anySteps = false;
  const thead = el("thead");
  thead.append(head);
  const tbody = el("tbody");
  for (const run of host.runs) {
    const tr = el("tr");
    tr.dataset.run = run;
    tr.tabIndex = 0;
    if (host.chosen.includes(run)) tr.classList.add("chosen");
    const status = runStatus(state, run);
    const going = [...state.steps].reverse().find((x) => x.run === run && x.seconds === undefined && !x.failed);
    const time = state.steps.filter((x) => x.run === run && !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
    const peak = host.peak(run);
    const has = state.steps.some((x) => x.run === run);
    const outside = host.inRun ? !host.inRun(run) : false;
    const statusText = outside ? "not in this run" : !has && (state.saved || state.finished) ? "no results" : status === "running" ? `running · ${going?.label ?? "starting"}` : status === "done" ? "done" : status === "failed" ? `failed${state.done?.[run]?.error ? `: ${state.done[run].error}` : ""}` : "queued";
    // The run's status: its mark beside its name (in full on hover); the strip shows the rest.
    const name = el("td", `processing-run ${status}`);
    name.append(el("span", "processing-mark", status === "done" ? "✓" : status === "failed" ? "✗" : status === "running" ? "▸" : has ? "" : "·"), el("span", "", runLabel(run)));
    name.title = `${runLabel(run)}: ${statusText}`;
    tr.append(name, el("td", "processing-num", time ? seconds(time) : ""), el("td", "processing-num", peak ? `${(peak / 1e9).toFixed(1)} GB` : ""));
    const strip = el("td", "processing-strip");
    const line = el("span", "proc-line");
    const steps = runSteps(state, run);
    anySteps ||= steps.length > 0;
    // A step the run has gone past without taking was skipped (a conditional one not needed).
    const states = steps.map((s) => nodeState(state, run, s.step));
    const lastTaken = states.map((x) => !!x.record).lastIndexOf(true);
    for (const [i, s] of steps.entries()) {
      const { record } = states[i];
      const at: NodeState = !record && i < lastTaken ? "skipped" : states[i].state;
      const decided = !s.only_when || !!record || at === "skipped";
      const [short, abbr] = shortName(s.step, s.label);
      const pill = el("button", `proc-pill ${at}${decided ? "" : " conditional"}`);
      pill.type = "button";
      pill.append(el("span", "proc-long", short), el("span", "proc-abbr", abbr));
      const took = at === "done" && record?.seconds !== undefined ? seconds(record.seconds) : "";
      if (took) pill.append(el("span", "proc-time", took));
      const when = took ? ` · ${took}` : at === "cached" ? ` · cached${record?.was ? ` (took ${seconds(record.was)})` : ""}` : at === "running" ? " · running" : at === "failed" ? " · did not finish" : at === "skipped" ? " · skipped" : !decided ? ` · only when ${s.only_when}` : " · to come";
      const output = at === "done" || at === "cached" || at === "running" ? stepOutput(state, run, s.step) : undefined;
      // A step under way (or to come) of a run going: its output once it is made.
      const awaitable = !output && !outside && (at === "running" || at === "pending") && !state.saved && !state.finished;
      pill.title = `${s.label}${when}${output ? `\nClick: ${output.label} in the viewer` : awaitable ? "\nClick: shown when it is made" : ""}`;
      pill.disabled = !output && !awaitable;
      pill.addEventListener("click", (e) => {
        e.stopPropagation();
        if (output || awaitable) host.open(run, output, s);
      });
      line.append(pill);
    }
    if (!steps.length) line.append(el("span", "muted", outside ? "— not in this run" : status === "queued" ? "waiting to start" : statusText));
    strip.append(line);
    tr.append(strip);
    tr.addEventListener("click", (e) => host.choose(run, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "only"));
    tr.addEventListener("keydown", (e) => {
      if (e.key === "Enter") host.choose(run, "only");
    });
    tbody.append(tr);
  }
  if (!host.runs.length) {
    const tr = el("tr");
    const td = el("td", "muted", "No run matches the filter.");
    td.colSpan = 4;
    tr.append(td);
    tbody.append(tr);
  }
  table.append(thead, tbody);
  wrap.append(table);
  if (!anySteps && host.runs.length) box.append(el("p", "muted processing-note", state.saved || state.finished ? "No steps recorded for this pipeline." : "Steps appear here as the runs start."));
  box.append(wrap);
  return box;
}
