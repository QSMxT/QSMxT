/**
 * The runs table's Processing tab: one row per run of the active pipeline, its time and peak
 * memory, and its steps (every planned one from the start) as a strip of labelled pills: pending
 * (outlined; dashed when the scan decides), running (filled, pulsing), done (filled), failed
 * (red), cached or skipped (muted). A pill opens that step's main output of that run in the
 * viewer above. Made again from the run's events as they come (views/dataset/live.ts), as the sidebar is.
 */
import { indexSteps, runStatus, statusText, type StepIndex, type Output, type PlannedStep, type RunState, type Step } from "../model/types.ts";
import { seconds } from "./runtabs.ts";
import { mainOutput, NII } from "../model/pick.ts";
export { runSteps, stepOutput } from "../model/pick.ts";
import { runLabel } from "./runhead.ts";
import { el } from "../app/dom.ts";
import { marquee } from "./marquee.ts";
import { resizableColumns } from "./colwidths.ts";


export type NodeState = "pending" | "running" | "done" | "failed" | "skipped" | "cached";

/** Each step's short name on its pill, and its abbreviation when the strip is narrow. */
const SHORT: Record<string, [string, string]> = {
  load: ["Load", "Ld"], complex_to_mag_phase: ["Mag/Phase", "M/P"], scale_phase: ["Scale", "Sc"], combine_coils: ["Coils", "Co"],
  tukey_window: ["Tukey", "Tk"], resample_axial: ["Resample", "Rs"], inhomog: ["Inhomog", "Ih"], magnitude: ["Combine", "Cb"],
  mask: ["Mask", "Mk"], "mask-reliable": ["Mask 2", "Mk2"], motion: ["Motion", "Mo"], swi: ["SWI", "SWI"], segmentation: ["Seg", "Sg"],
  t2star_r2star: ["R2*", "R2*"], r2_r2prime: ["R2′", "R2′"], unwrap: ["Field", "Fd"], bgremove: ["BFR", "BFR"], "bgremove-reliable": ["BFR 2", "BF2"],
  invert: ["Inversion", "Inv"], "invert-reliable": ["Inversion 2", "In2"], tgv: ["TGV", "TGV"], "tgv-reliable": ["TGV 2", "TG2"],
  cosmos: ["COSMOS", "COS"], sti: ["STI", "STI"], qsmart: ["QSMART", "QM"], "qsmart-reliable": ["QSMART 2", "QM2"], twopass: ["Two-pass", "2P"], reference: ["Ref", "Ref"],
  "reference-singlepass": ["Ref 1", "Rf1"], smwi: ["SMWI", "SM"], chi_separation: ["χ-sep", "χs"], analysis: ["Stats", "St"], output_space: ["Regrid", "Rg"],
};

/** A step's pill names: [short, abbreviation]. */
export function shortName(step: string, label: string, short?: { name: string; abbrev: string }): [string, string] {
  if (short) return [short.name, short.abbrev];
  return SHORT[step] ?? [label.split(/\s+/)[0], label.slice(0, 3)];
}

export interface ProcessingHost {
  /** The runs shown (the Metadata table's filtered rows, in its order), then their groups. */
  runs: string[];
  /** A row's name (a multi-orientation group's own), else the run's. */
  label?(run: string): string;
  /** The runs chosen (marked). */
  chosen: string[];
  /** Each run's peak memory, if known. */
  peak(run: string): number | undefined;
  /** A row's click: that run chosen (as a row of the Metadata table). */
  choose(run: string, mode: "only" | "toggle" | "range"): void;
  /** A box dragged over rows: its runs become the selection (groups are left out). */
  selectMany?(runs: string[]): void;
  /** A pill's click: that step's output of that run in the viewer (undefined: not made yet). */
  open(run: string, output: Output | undefined, step: PlannedStep): void;
  /** A failed step's pill: why it failed (a pop-over at `anchor`). */
  failure?(run: string, step: string, anchor: HTMLElement): void;
  /** Whether a run is one of the run going now's (else, while one goes, "not in this run"). */
  inRun?(run: string): boolean;
}


/** What a run's step is at: its record of it, else pending (or skipped, the run over). */
export function nodeState(state: RunState, run: string, step: string, index: StepIndex = indexSteps(state)): { state: NodeState; record?: Step } {
  const record = index.last(run, step);
  if (!record) {
    const status = runStatus(state, run);
    return { state: status === "done" || status === "failed" ? "skipped" : "pending" };
  }
  if (record.failed || record.stopped) return { state: "failed", record };
  if (record.cached) return { state: "cached", record };
  if (record.seconds === undefined) return { state: "running", record };
  return { state: "done", record };
}


/** Each run's step's images, indexed once per render. */
function indexOutputs(state: RunState): (run: string, step: string) => Output | undefined {
  const by = new Map<string, Output[]>();
  for (const o of state.outputs) {
    if (!NII.test(o.path)) continue;
    const k = `${o.run}\u0000${o.step}`;
    const list = by.get(k);
    if (list) list.push(o);
    else by.set(k, [o]);
  }
  return (run, step) => {
    const list = by.get(`${run}\u0000${step}`);
    return list && mainOutput(list, step);
  };
}

/** A run's steps in order (as `runSteps`), from an index built once per render. */
function stepsOf(state: RunState, index: StepIndex, run: string): PlannedStep[] {
  const out: PlannedStep[] = (state.plans?.[run] ?? []).map((p) => ({ ...p }));
  let at = -1;
  for (const s of index.steps(run)) {
    const i = out.findIndex((x) => x.step === s.step);
    if (i >= 0) at = i;
    else out.splice(++at, 0, { step: s.step, label: s.label, short: s.short });
  }
  return out;
}

/**
 * The Processing tab's table, kept between renders: each run's row is made again only when what
 * it shows changed (a run of 200 going changes one row at a time), and the steps are indexed once
 * per render instead of searched per cell.
 */
export class ProcessingTable {
  readonly element = el("div", "processing-box");
  private readonly wrap = el("div", "dataset-table-wrap");
  private readonly tbody = el("tbody");
  private readonly note = el("p", "muted processing-note");
  private readonly rows = new Map<string, { tr: HTMLElement; sig: string }>();
  private host: ProcessingHost | undefined;

  constructor() {
    const table = el("table", "dataset-table processing-table");
    const head = el("tr");
    for (const c of ["Run", "Time", "Memory", "Steps"]) {
      const th = el("th", c === "Steps" ? "processing-steps-head" : "", c);
      th.dataset.col = c;
      head.append(th);
    }
    const thead = el("thead");
    thead.append(head);
    table.append(thead, this.tbody);
    resizableColumns(table, "processing");
    // A box dragged over the rows selects their runs, as in the Metadata tab (its selection).
    marquee({
      scroller: this.wrap,
      rows: true,
      canStart: (e) => !!this.host?.selectMany && !(e.target as HTMLElement).closest("thead, button, a, input"),
      items: () => this.tbody.querySelectorAll<HTMLElement>("tr[data-run]"),
      key: (tr) => tr.dataset.run,
      top: () => thead.getBoundingClientRect().height,
      selected: () => this.host?.chosen ?? [],
      apply: (runs) => this.host?.selectMany?.(runs),
    });
    this.wrap.append(table);
    this.note.hidden = true;
    this.element.append(this.note, this.wrap);
  }

  update(state: RunState, host: ProcessingHost): void {
    this.host = host;
    const index = indexSteps(state);
    const outputOf = indexOutputs(state);
    const going = !state.saved && !state.finished;
    let anySteps = false;
    const trs: HTMLElement[] = [];
    const keep = new Set<string>();
    for (const run of host.runs) {
      keep.add(run);
      const steps = stepsOf(state, index, run);
      anySteps ||= steps.length > 0;
      const status = runStatus(state, run);
      const outside = host.inRun ? !host.inRun(run) : false;
      const states = steps.map((s) => nodeState(state, run, s.step, index));
      const peak = host.peak(run);
      const time = index.steps(run).filter((x) => !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
      const sig = [status, outside, going, host.chosen.includes(run), time, peak ?? "", state.done?.[run]?.error ?? "", index.going(run)?.label ?? "",
        steps.map((s, i) => `${s.step}:${s.label}:${states[i].state}:${states[i].record?.seconds ?? ""}:${states[i].record ? outputOf(run, s.step)?.path ?? "" : ""}`).join(",")].join("|");
      const had = this.rows.get(run);
      if (had && had.sig === sig) {
        trs.push(had.tr);
        continue;
      }
      const tr = this.row(state, index, outputOf, run, steps, states, status, outside, time, peak);
      this.rows.set(run, { tr, sig });
      trs.push(tr);
    }
    for (const run of [...this.rows.keys()]) if (!keep.has(run)) this.rows.delete(run);
    if (!host.runs.length) {
      const tr = el("tr");
      const td = el("td", "muted", "No run matches the filter.");
      td.colSpan = 4;
      tr.append(td);
      trs.push(tr);
    }
    // Only rows that moved or changed are touched.
    const now = [...this.tbody.children];
    if (now.length !== trs.length || trs.some((tr, i) => now[i] !== tr)) this.tbody.replaceChildren(...trs);
    this.note.hidden = anySteps || !host.runs.length;
    this.note.textContent = state.saved || state.finished ? "No steps recorded for this pipeline." : "Steps appear here as the runs start.";
  }

  /** Where the table is scrolled (kept by its host across tables). */
  get scroller(): HTMLElement {
    return this.wrap;
  }

  private row(state: RunState, index: StepIndex, outputOf: (run: string, step: string) => Output | undefined, run: string, steps: PlannedStep[], states: { state: NodeState; record?: Step }[], status: ReturnType<typeof runStatus>, outside: boolean, time: number, peak: number | undefined): HTMLElement {
    const tr = el("tr");
    tr.dataset.run = run;
    tr.tabIndex = 0;
    if (this.host!.chosen.includes(run)) tr.classList.add("chosen");
    const has = index.steps(run).length > 0;
    const text = outside ? statusText("outside", undefined, "plain") : !has && (state.saved || state.finished) ? statusText("none", undefined, "plain")
      : status === "failed" ? `failed${state.done?.[run]?.error ? `: ${state.done[run].error}` : ""}` : statusText(status, index.going(run)?.label, "plain");
    // The run's status: its mark beside its name (in full on hover); the strip shows the rest.
    const name = el("td", `processing-run ${status}`);
    const called = this.host!.label?.(run) ?? runLabel(run);
    name.append(el("span", "processing-mark", status === "done" ? "✓" : status === "failed" ? "✗" : status === "running" ? "▸" : has ? "" : "·"), el("span", "", called));
    name.title = `${called}: ${text}`;
    tr.append(name, el("td", "processing-num", time ? seconds(time) : ""), el("td", "processing-num", peak ? `${(peak / 1e9).toFixed(1)} GB` : ""));
    const strip = el("td", "processing-strip");
    const line = el("span", "proc-line");
    // A step the run has gone past without taking was skipped (a conditional one not needed).
    const lastTaken = states.map((x) => !!x.record).lastIndexOf(true);
    for (const [i, s] of steps.entries()) {
      const { record } = states[i];
      const at: NodeState = !record && i < lastTaken ? "skipped" : states[i].state;
      const decided = !s.only_when || !!record || at === "skipped";
      const [short, abbr] = shortName(s.step, s.label, s.short ?? record?.short);
      const pill = el("button", `proc-pill ${at}${decided ? "" : " conditional"}`);
      pill.type = "button";
      pill.append(el("span", "proc-long", short), el("span", "proc-abbr", abbr));
      const took = at === "done" && record?.seconds !== undefined ? seconds(record.seconds) : "";
      if (took) pill.append(el("span", "proc-time", took));
      const when = took ? ` · ${took}` : at === "cached" ? ` · cached${record?.was ? ` (took ${seconds(record.was)})` : ""}` : at === "running" ? " · running" : at === "failed" ? " · did not finish" : at === "skipped" ? " · skipped" : !decided ? ` · only when ${s.only_when}` : " · to come";
      const output = at === "done" || at === "cached" || at === "running" ? outputOf(run, s.step) : undefined;
      // A step under way (or to come) of a run going: its output once it is made.
      const awaitable = !output && !outside && (at === "running" || at === "pending") && !state.saved && !state.finished;
      const why = at === "failed" && !!this.host?.failure;
      pill.title = `${s.label}${when}${output ? `\nClick: ${output.label} in the viewer` : awaitable ? "\nClick: shown when it is made" : why ? "\nClick: why it failed" : ""}`;
      pill.disabled = !output && !awaitable && !why;
      if (why) pill.setAttribute("aria-haspopup", "dialog");
      pill.addEventListener("click", (e) => {
        e.stopPropagation();
        if (why) this.host?.failure?.(run, s.step, pill);
        else if (output || awaitable) this.host?.open(run, output, s);
      });
      line.append(pill);
    }
    // Waiting to start: only a run of the run going that has not started yet.
    const queued = status === "queued" && !state.saved && !state.finished && (this.host?.inRun?.(run) ?? true);
    if (!steps.length) line.append(el("span", "muted", outside ? "— not in this run" : queued ? "waiting to start" : text));
    strip.append(line);
    tr.append(strip);
    tr.addEventListener("click", (e) => this.host?.choose(run, e.shiftKey ? "range" : e.ctrlKey || e.metaKey ? "toggle" : "only"));
    tr.addEventListener("keydown", (e) => {
      if (e.key === "Enter") this.host?.choose(run, "only");
    });
    return tr;
  }
}
