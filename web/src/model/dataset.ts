/**
 * A dataset as its Dataset tab shows it: its results folders read back from disk (`saved`), with
 * the runs going on it laid over them. A live run's folders take the place of what those folders
 * held for its runs (their earlier results make way for the new ones); the other runs' results
 * stay. When a run ends, its folders are read again from disk and it is taken off.
 */
import { liveState, type LiveRun } from "./reducer.ts";
import { runStatus, type RunState } from "./types.ts";

export interface DatasetModel {
  /** The dataset's folder (page path). */
  bids: string;
  /** What is on disk: the dataset's runs and each results folder's (qsmxt/results.ts datasetFromDisk). */
  saved: RunState;
  /** The runs laid over it (by id), in the order they started. */
  live: string[];
  version: number;
}

/** A results folder's name in the Dataset view (the plain one has none of its own). */
export const PLAIN_NAME = "QSMxT defaults";

const cache = new WeakMap<DatasetModel, { key: string; state: RunState }>();

/**
 * The dataset's state with its live runs over it: what the Dataset tab draws. Computed once per
 * change (of the model or of a live run).
 */
export function datasetState(model: DatasetModel, runs: (id: string) => LiveRun | undefined): RunState {
  const live = model.live.map(runs).filter((r): r is LiveRun => !!r);
  const key = `${model.version}|${live.map((r) => `${r.id}:${r.version}`).join(",")}`;
  const hit = cache.get(model);
  if (hit && hit.key === key) return hit.state;
  const saved = model.saved;
  const s: RunState = { ...saved, runs: [...saved.runs], sources: (saved.sources ?? []).map((x) => ({ ...x })), steps: [], outputs: [] };
  for (const run of live) {
    const mine = new Set(run.runs);
    const keep = (x: { run: string }) => !mine.has(x.run);
    for (const part of run.parts) {
      const deriv = part.outputDir;
      const src = s.sources!.find((x) => x.deriv === deriv);
      const prev = src?.state;
      const merged: RunState = {
        ...part,
        bidsDir: s.bidsDir,
        runs: [...new Set([...(prev?.runs ?? []), ...part.runs])],
        // Its groups (read from disk: a run's events say nothing of them) stay until it is read again.
        ...(prev?.groups || part.groups ? { groups: { ...prev?.groups, ...part.groups } } : {}),
        steps: [...(prev?.steps.filter(keep) ?? []), ...part.steps],
        outputs: [...(prev?.outputs.filter(keep) ?? []), ...part.outputs],
        // The other runs keep how they ended (else, the folder going, they would read as running).
        done: { ...Object.fromEntries((prev?.runs ?? []).filter((r) => !mine.has(r) && prev!.steps.some((x) => x.run === r)).map((r) => [r, prev!.done?.[r] ?? { ok: runStatus(prev!, r) !== "failed" }])), ...part.done },
        saved: undefined,
        running: undefined,
        variant: part.variant ?? src?.name ?? PLAIN_NAME,
      };
      if (src) src.state = merged;
      else s.sources!.push({ deriv, name: part.variant ?? PLAIN_NAME, state: merged });
    }
    for (const r of run.runs) if (!s.runs.includes(r)) s.runs.push(r);
  }
  for (const src of s.sources!) {
    const st = src.state;
    if (!st) continue;
    // Tagged in place (a record is only ever of its own folder), so nothing is copied per change.
    for (const x of st.steps) {
      x.source = src.deriv;
      s.steps.push(x);
    }
    for (const o of st.outputs) {
      o.source = src.deriv;
      s.outputs.push(o);
    }
  }
  cache.set(model, { key, state: s });
  return s;
}

/** The runs going on the dataset now (not finished). */
export function goingRuns(model: DatasetModel, runs: (id: string) => LiveRun | undefined): LiveRun[] {
  return model.live.map(runs).filter((r): r is LiveRun => !!r && !r.finished);
}

export { liveState };
