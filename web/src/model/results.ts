/**
 * What QSMxT answers about results folders (`results.list`, `results.get`: PROTOCOL.md §7) as the
 * page's run state. QSMxT reads its own records (`.pipeline_state.json`, run records, provenance,
 * status files) and says each run's status, steps and outputs; nothing here is guessed.
 */
import type { OutputInfo, Reconstruction, ResultsDetail, ResultsList } from "../protocol/index.ts";
import { toPage } from "../protocol/index.ts";
import { PLAIN_NAME } from "./dataset.ts";
import type { Output, RunState } from "./types.ts";

/** An output as the page keeps it (its path a page path). */
export function outputOf(o: OutputInfo, run: string): Output {
  return { run, step: o.step, path: toPage(o.path), kind: o.kind, label: o.label, units: o.units, published: o.published };
}

/** A reconstruction's name in the Dataset view's sections (the plain one: QSMxT's defaults'). */
export function sectionName(r: Reconstruction): string {
  return r.slug ? r.name : PLAIN_NAME;
}

/** One results folder's runs (`results.get`), as a run state read back. */
export function folderState(detail: ResultsDetail, bids: string): RunState | undefined {
  const r = detail.reconstruction;
  const state: RunState = {
    bidsDir: bids, outputDir: toPage(r.folder), runs: [], steps: [], outputs: [], warnings: [], variant: r.slug ? r.name : undefined,
  };
  for (const run of detail.runs) {
    const key = run.key;
    // Where a failed run stopped, and when: its status (the step it ended on, its end).
    const said = r.status.runs.find((x) => x.key === key);
    const where = { ...(said?.step ? { step: said.step, label: said.label ?? said.step } : {}), ...(said?.ended ? { at: said.ended } : {}) };
    // A multi-orientation group: kept apart from the runs (its steps and outputs as theirs).
    if (run.kind === "group" && run.group) (state.groups ??= {})[key] = { method: run.group.method, members: [...run.group.members] };
    else state.runs.push(key);
    if (run.state === "running" || run.state === "queued") (state.running ??= []).push(key);
    else if (run.state === "failed") (state.done ??= {})[key] = { ok: false, error: run.error ?? "it did not finish: see its log in the workflow folder", ...where };
    else if (run.state === "interrupted") (state.done ??= {})[key] = { ok: false, error: `interrupted${run.error ? `: ${run.error}` : ": its run stopped before it finished"}`, ...where };
    if (run.peak_bytes) (state.peaks ??= {})[key] = run.peak_bytes;
    if (run.resources) (state.resources ??= {})[key] = run.resources;
    for (const s of run.steps) {
      if (s.state === "skipped" || s.state === "pending") continue;
      const cached = s.state === "cached";
      state.steps.push({
        run: key, step: s.step, label: s.label, short: s.short, started: 0, cached,
        seconds: s.state === "running" ? undefined : cached ? 0 : s.seconds ?? 0,
        was: cached ? s.seconds_when_computed ?? undefined : undefined,
        failed: s.state === "failed" ? true : undefined,
      });
    }
    for (const o of run.outputs) if (o.step !== null) state.outputs.push(outputOf(o, key));
  }
  if (!state.runs.length && !state.groups) return undefined;
  state.finished = { ok: true, seconds: r.seconds, methods: r.methods ? toPage(r.methods.path) : undefined };
  return state;
}

/**
 * A dataset's results folders together (`results.list` and each one's `results.get`), as the
 * Dataset view's state: the dataset's runs (`runs`, its inputs) and any with results, each folder
 * a section. With no results, the runs alone.
 */
export function datasetState(list: ResultsList | undefined, details: (ResultsDetail | undefined)[], bids: string, runs: string[]): RunState {
  const state: RunState = { bidsDir: bids, outputDir: `${bids}/derivatives/qsmxt`, runs: [...runs], steps: [], outputs: [], warnings: [], saved: true, sources: [] };
  let latest: [number, string] | undefined;
  (list?.reconstructions ?? []).forEach((r, i) => {
    const detail = details[i];
    const part = detail && folderState(detail, bids);
    if (!part) return;
    const deriv = toPage(r.folder);
    const name = sectionName(r);
    state.sources!.push({ deriv, name, state: { ...part, saved: true, variant: name } });
    for (const k of part.runs) if (!state.runs.includes(k)) state.runs.push(k);
    if (part.groups) state.groups = { ...state.groups, ...part.groups };
    for (const [k, d] of Object.entries(part.done ?? {})) if (!d.ok) (state.done ??= {})[k] = d;
    for (const k of part.running ?? []) if (!state.running?.includes(k)) (state.running ??= []).push(k);
    const when = r.finished ?? r.started ?? 0;
    if (!latest || when > latest[0]) latest = [when, deriv];
  });
  if (state.sources!.length) {
    state.finished = { ok: true, seconds: state.sources!.reduce((n, x) => n + (x.state?.finished?.seconds ?? 0), 0) };
    state.outputDir = latest?.[1] ?? state.sources![0].deriv;
  }
  return state;
}
