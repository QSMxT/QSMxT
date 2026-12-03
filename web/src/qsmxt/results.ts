/**
 * A QSMxT derivatives folder (`…/derivatives/qsmxt`) read back from disk as the run view's state
 * (runview.ts), so a dataset's results can be looked at as a run's are, after a reload too. Each run
 * QSMxT finished left `workflow/<sub>/…/.pipeline_state.json` (each step's outputs, in order) and
 * `<prefix>_runrecord.json` (the steps' names); the outputs' names and kinds follow from their
 * BIDS file names, as `qsmxt run` names them in its events.
 */
import { datasetOf, folderRunning, resultsSources, variantName } from "./datamodel.ts";
import type { Output, RunState } from "../model/types.ts";
import { describe } from "./outputs.ts";
import { workflowDir } from "./resources.ts";
import type { Vfs } from "./vfs.ts";

interface PipelineState {
  run_key?: string;
  status?: string;
  completed_steps?: Record<string, { outputs?: string[] }>;
}

interface RunRecord {
  steps?: { id: string; label: string; state: string }[];
}


function json<T>(vfs: Vfs, path: string): T | undefined {
  try {
    return JSON.parse(new TextDecoder().decode(vfs.readFile(path))) as T;
  } catch {
    return undefined;
  }
}

/** The runs QSMxT finished in `deriv`, as one run view's state; undefined when there are none. */
export function resultsFromDisk(vfs: Vfs, deriv: string, running?: (deriv: string) => boolean): RunState | undefined {
  const states = [...vfs.walk(`${deriv}/workflow`)].map(([path]) => path).filter((p) => p.endsWith("/.pipeline_state.json")).sort();
  const state: RunState = { bidsDir: datasetOf(deriv), outputDir: deriv, runs: [], steps: [], outputs: [], warnings: [], variant: variantName(vfs, deriv) };
  // A variant's `variant.json` says "running" from its start: it is, while its run is going
  // (a run here, or its files written in the last two minutes); else it was interrupted.
  // One rule with the Welcome cards and the Datasets tab (datamodel.ts folderRunning).
  const said = json<{ status?: string }>(vfs, `${deriv}/variant.json`)?.status === "running";
  const live = !!running?.(deriv) || folderRunning(vfs, deriv);
  for (const file of states) {
    const ps = json<PipelineState>(vfs, file);
    if (!ps?.completed_steps || !ps.run_key) continue;
    const dir = file.slice(0, file.lastIndexOf("/"));
    const recordName = vfs.list(dir).map(([name]) => name).find((name) => name.endsWith("_runrecord.json"));
    const recordPath = recordName ? `${dir}/${recordName}` : undefined;
    const record = recordPath ? json<RunRecord>(vfs, recordPath) : undefined;
    const run = ps.run_key;
    state.runs.push(run);
    // A run whose steps did not all run (it failed, or was stopped) is not complete; unless the
    // results are still being written (a variant's `variant.json` says it is running).
    if (ps.status !== "complete") {
      if (live) (state.running ??= []).push(run);
      else (state.done ??= {})[run] = said
        ? { ok: false, error: "interrupted: its run stopped before it finished" }
        : { ok: false, error: "it did not finish: see its log in the workflow folder" };
    }
    const order = record?.steps?.filter((s) => s.state !== "skipped") ?? Object.keys(ps.completed_steps).map((id) => ({ id, label: id, state: "computed" }));
    for (const step of order) {
      const done = ps.completed_steps[step.id];
      const seconds = json<{ duration_secs?: number }>(vfs, `${dir}/${step.id}/provenance.json`)?.duration_secs;
      // A step reused from an earlier run is "cached", its outputs listed as any step's.
      const cached = step.state === "cached" || (!done && step.state !== "computed");
      state.steps.push({ run, step: step.id, label: step.label, started: 0, seconds: cached ? 0 : seconds ?? 0, cached, was: cached ? seconds : undefined });
      for (const recorded of done?.outputs ?? []) {
        // A run started in a terminal records paths as it was given them (relative to /data).
        const path = recorded.startsWith("/") ? recorded : `/data/${recorded}`;
        if (!vfs.exists(path) || bookkeeping(path)) continue;
        const what = describe(path, step.id);
        const output: Output = { run, step: step.id, path, ...what, published: !path.includes("/workflow/") };
        state.outputs.push(output);
      }
    }
  }
  if (!state.runs.length) return undefined;
  const methods = `${deriv}/methods.md`;
  state.finished = { ok: true, seconds: state.steps.reduce((n, s) => n + (s.seconds ?? 0), 0), methods: vfs.exists(methods) ? methods : undefined };
  return state;
}

/**
 * A file a step's record lists that is not an output: the shared step store's `key.json` (which
 * settings made the step), kept beside a variant's steps.
 */
function bookkeeping(path: string): boolean {
  return path.endsWith("/key.json");
}

/**
 * A step a run reported cached (`step_cached`, which lists no files): its outputs, from the run's
 * `.pipeline_state.json` (as the saved results read them), and how long it took when it ran.
 */
export function cachedStep(vfs: Vfs, deriv: string, run: string, step: string): { outputs: Output[]; seconds?: number } {
  const dir = workflowDir(vfs, deriv, run);
  if (!dir) return { outputs: [] };
  const ps = json<PipelineState>(vfs, `${dir}/.pipeline_state.json`);
  const outputs: Output[] = [];
  for (const recorded of ps?.completed_steps?.[step]?.outputs ?? []) {
    const path = recorded.startsWith("/") ? recorded : `/data/${recorded}`;
    if (!vfs.exists(path) || bookkeeping(path)) continue;
    outputs.push({ run, step, path, ...describe(path, step), published: !path.includes("/workflow/") });
  }
  return { outputs, seconds: json<{ duration_secs?: number }>(vfs, `${dir}/${step}/provenance.json`)?.duration_secs };
}

/**
 * A dataset's results sets together, as one run view's state (the Dataset view): the plain
 * results, then each variant's, their steps and outputs tagged with their folder (`source`). The
 * runs: the dataset's (`runs`, its inputs) and any with results; with no results, those alone.
 * `active`: the set first shown (else the one written last).
 */
export function datasetFromDisk(vfs: Vfs, bids: string, runs: string[], active?: string, running?: (deriv: string) => boolean): { state: RunState; active?: string } {
  const state: RunState = { bidsDir: bids, outputDir: `${bids}/derivatives/qsmxt`, runs: [...runs], steps: [], outputs: [], warnings: [], saved: true, sources: [] };
  let latest: [number, string] | undefined;
  for (const src of resultsSources(vfs, bids)) {
    const part = resultsFromDisk(vfs, src.deriv, running);
    if (!part) continue;
    const name = src.variant ?? "QSMxT defaults";
    state.sources!.push({ deriv: src.deriv, name, state: { ...part, saved: true, variant: name } });
    for (const r of part.runs) if (!state.runs.includes(r)) state.runs.push(r);
    state.steps.push(...part.steps.map((x) => ({ ...x, source: src.deriv })));
    state.outputs.push(...part.outputs.map((o) => ({ ...o, source: src.deriv })));
    for (const [r, d] of Object.entries(part.done ?? {})) if (!d.ok) (state.done ??= {})[r] = d;
    for (const r of part.running ?? []) if (!state.running?.includes(r)) (state.running ??= []).push(r);
    let when = 0;
    try {
      for (const [path, node] of vfs.walk(`${src.deriv}/workflow`)) if (path.endsWith("/.pipeline_state.json")) when = Math.max(when, node.mtime);
    } catch {}
    if (!latest || when > latest[0]) latest = [when, src.deriv];
  }
  if (state.sources!.length) {
    state.finished = { ok: true, seconds: state.steps.reduce((n, x) => n + (x.seconds ?? 0), 0) };
    state.outputDir = (active && state.sources!.some((x) => x.deriv === active) ? active : latest?.[1]) ?? state.sources![0].deriv;
  }
  return { state, active: state.sources!.length ? state.outputDir : undefined };
}
