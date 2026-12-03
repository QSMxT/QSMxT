/**
 * The runs table's Processing tab: one row per run of the active pipeline, its status, time and
 * peak memory, and its steps as a strip of small nodes (○ pending, ◐ running, ● done, ✗ failed,
 * ⊘ skipped or cached). A node opens that step's main output of that run in the viewer above.
 * Made again from the run's events as they come (runview.ts), as the sidebar is.
 */
import type { Output, RunState, Step } from "./runview.ts";
import { runStatus, seconds } from "./runview.ts";
import { runLabel } from "./runhead.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export type NodeState = "pending" | "running" | "done" | "failed" | "skipped" | "cached";

const GLYPH: Record<NodeState, string> = { pending: "○", running: "◐", done: "●", failed: "✗", skipped: "⊘", cached: "⊘" };

export interface ProcessingHost {
  /** The runs shown (the Metadata table's filtered rows, in its order). */
  runs: string[];
  /** The runs chosen (marked). */
  chosen: string[];
  /** Each run's peak memory, if known. */
  peak(run: string): number | undefined;
  /** A row's click: that run chosen (as a row of the Metadata table). */
  choose(run: string, mode: "only" | "toggle" | "range"): void;
  /** A node's click: that step's output of that run in the viewer. */
  open(run: string, output: Output): void;
}

/** The pipeline's steps in order: every step any run has started (its first label). */
function stepOrder(state: RunState): { id: string; label: string }[] {
  const out: { id: string; label: string }[] = [];
  for (const s of state.steps) if (!out.some((x) => x.id === s.step)) out.push({ id: s.step, label: s.label });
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
  const steps = stepOrder(state);
  const wrap = el("div", "dataset-table-wrap");
  const table = el("table", "dataset-table processing-table");
  const head = el("tr");
  for (const c of ["Run", "Status", "Time", "Peak memory", "Steps"]) head.append(el("th", "", c));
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
    const statusText = !has && (state.saved || state.finished) ? "—" : status === "running" ? `running · ${going?.label ?? "starting"}` : status === "done" ? "done ✓" : status === "failed" ? "failed ✗" : "queued";
    tr.append(el("td", "", runLabel(run)), el("td", status === "failed" ? "bad" : "", statusText), el("td", "", time ? seconds(time) : ""), el("td", "", peak ? `${(peak / 1e9).toFixed(2)} GB` : ""));
    const strip = el("td", "processing-strip");
    const line = el("span", "proc-line");
    for (const s of steps) {
      const { state: at, record } = nodeState(state, run, s.id);
      const node = el("button", `proc-node ${at}`, GLYPH[at]);
      node.type = "button";
      const when = at === "done" && record?.seconds !== undefined ? ` · ${seconds(record.seconds)}` : at === "cached" ? ` · cached${record?.was ? ` (took ${seconds(record.was)})` : ""}` : at === "running" ? " · running" : at === "failed" ? " · did not finish" : at === "skipped" ? " · skipped" : " · pending";
      const output = at === "done" || at === "cached" || at === "running" ? stepOutput(state, run, s.id) : undefined;
      node.title = `${s.label}${when}${output ? `\nClick: ${output.label} in the viewer` : ""}`;
      node.disabled = !output;
      node.addEventListener("click", (e) => {
        e.stopPropagation();
        if (output) host.open(run, output);
      });
      line.append(node);
    }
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
    td.colSpan = 5;
    tr.append(td);
    tbody.append(tr);
  }
  table.append(thead, tbody);
  wrap.append(table);
  if (!steps.length) box.append(el("p", "muted processing-note", state.saved || state.finished ? "No steps recorded for this pipeline." : "Steps appear here as the runs start."));
  box.append(wrap);
  return box;
}
