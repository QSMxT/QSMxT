/**
 * The one fold of a run's events into state. A run followed from its `run_started` (a plain run,
 * or a sweep's variants) is a `LiveRun`: one part per results folder it writes, each a `RunState`
 * its events are told apart into by `output_dir`. Its own view of itself (`liveState`) and a
 * dataset's view with it laid over the results on disk (dataset.ts) are both read from it.
 *
 * Deterministic and DOM-free (tested with node:test on recorded event logs). The one thing it
 * reads from outside is `ctx`: a folder's name, and a cached step's outputs while QSMxT's
 * `step_cached` does not list them (protocol v1 does).
 */
import type { RunEvent, RunStarted } from "./events.ts";
import type { Finished, Output, RunState } from "./types.ts";

export interface ReduceCtx {
  /** A results folder's display name (a variant's), if it has one. */
  name?(deriv: string): string | undefined;
  /** A cached step's outputs and how long it took when it ran (until events carry them). */
  cached?(deriv: string, run: string, step: string): { outputs: Output[]; seconds?: number };
}

export interface LiveRun {
  /** Its id: the event's `run_id` (v1), else the follower's. */
  id: string;
  bidsDir: string;
  /** Its folder (a plain run's; a sweep's first variant's). */
  outputDir: string;
  runs: string[];
  /** A sweep: a part per variant, kept as sections even when there is one. */
  sweep: boolean;
  /** One per results folder it writes, in the order it named them. */
  parts: RunState[];
  memory?: Record<string, number>;
  peaks?: Record<string, number>;
  warnings: string[];
  finished?: Finished;
  /** Bumped on every change (views redraw from it, caches key on it). */
  version: number;
}

/** A run from its `run_started`. */
export function startRun(id: string, start: RunStarted, ctx: ReduceCtx = {}): LiveRun {
  const runs = [...start.runs];
  const memory = start.memory_bytes;
  const bidsDir = start.bids_dir;
  const variants = start.sweep?.variants ?? [];
  const part = (deriv: string, name: string | undefined, plans: RunState["plans"]): RunState => ({
    bidsDir, outputDir: deriv, runs: [...runs], steps: [], outputs: [], warnings: [], memory, plans, variant: ctx.name?.(deriv) ?? name,
  });
  if (variants.length) {
    return { id, bidsDir, outputDir: variants[0].output_dir, runs, sweep: true, parts: variants.map((v) => part(v.output_dir, v.name, v.plans)), memory, warnings: [], version: 0 };
  }
  const outputDir = start.output_dir ?? "";
  return { id, bidsDir, outputDir, runs, sweep: false, parts: [part(outputDir, start.variant?.name ?? undefined, start.plans)], memory, warnings: [], version: 0 };
}

/** The part an event is of: its folder's, else (a plain run) the one. */
function partOf(run: LiveRun, dir: string | undefined): RunState | undefined {
  if (dir !== undefined) {
    const found = run.parts.find((p) => p.outputDir === dir);
    if (found) return found;
  }
  return run.parts.length === 1 || dir === undefined ? run.parts[0] : undefined;
}

/** The newest unfinished record of `step` of `run`. */
function open(p: RunState, run: string, step: string) {
  for (let i = p.steps.length - 1; i >= 0; i--) {
    const s = p.steps[i];
    if (s.run === run && s.step === step && s.seconds === undefined) return s;
  }
  return undefined;
}

/** Folds `e` into `run`. Returns whether anything changed. */
export function reduceRun(run: LiveRun, e: RunEvent, ctx: ReduceCtx = {}): boolean {
  if (run.finished && e.event !== "run_finished") return false;
  const p = partOf(run, e.output_dir);
  switch (e.event) {
    case "run_started":
      return false;
    case "step_started":
      if (!p) return false;
      p.steps.push({ run: e.run, step: e.step, label: e.label ?? e.what ?? e.step, what: e.what, started: e.time, short: e.short });
      break;
    case "step_cached": {
      if (!p) return false;
      const found = e.outputs ? { outputs: e.outputs, seconds: e.seconds_when_computed } : ctx.cached?.(p.outputDir, e.run, e.step) ?? { outputs: [] };
      p.steps.push({ run: e.run, step: e.step, label: e.label ?? e.step, started: e.time, cached: true, seconds: 0, was: found.seconds, short: e.short });
      for (const o of found.outputs) if (!p.outputs.some((x) => x.path === o.path)) p.outputs.push({ ...o, run: o.run || e.run });
      break;
    }
    case "step_finished": {
      if (!p) return false;
      const step = open(p, e.run, e.step);
      if (step) {
        step.seconds = e.seconds ?? e.time - step.started;
        if (e.label) step.label = e.label;
        if (e.short) step.short = e.short;
      }
      break;
    }
    case "output":
      if (!p || e.output.path.endsWith("/key.json")) return false;
      p.outputs.push(e.output);
      break;
    case "warning":
    case "error":
      run.warnings.push(e.message);
      // A sweep's message without a folder is the run's alone.
      if (p && (e.output_dir !== undefined || run.parts.length === 1)) p.warnings.push(e.message);
      break;
    case "run_memory":
      (run.peaks ??= {})[e.run] = e.peak_bytes;
      if (p) (p.peaks ??= {})[e.run] = e.peak_bytes;
      break;
    case "run_done": {
      if (!p) return false;
      (p.done ??= {})[e.run] = { ok: e.ok, error: e.error };
      p.running = p.running?.filter((r) => r !== e.run);
      for (const step of p.steps) if (step.run === e.run && step.seconds === undefined) Object.assign(step, { failed: !e.ok, seconds: 0 });
      break;
    }
    case "run_finished": {
      if (run.finished) return false;
      run.finished = { ok: e.ok, error: e.error, methods: e.methods, seconds: e.time, stopped: e.stopped };
      // A step still under way did not finish: its run failed or was stopped. Each part ends with it.
      for (const part of run.parts) {
        part.finished = { ...run.finished, methods: part === run.parts[0] ? e.methods : undefined };
        for (const step of part.steps) if (step.seconds === undefined) Object.assign(step, { failed: true, seconds: 0 });
      }
      break;
    }
  }
  run.version++;
  return true;
}

/**
 * The process ended without the run's end (`run_finished`): stopped by the user (`stopped`), or
 * killed or crashed. The run ends here as stopped, its unfinished steps with it.
 */
export function endRun(run: LiveRun, stopped: boolean): boolean {
  if (run.finished) return false;
  let last = 0;
  for (const p of run.parts) for (const x of p.steps) last = Math.max(last, x.started + (x.seconds ?? 0));
  const error = stopped ? "Stopped by you" : "It stopped";
  for (const p of run.parts) {
    for (const step of p.steps) if (step.seconds === undefined) step.stopped = true;
    for (const r of p.runs) {
      if (p.done?.[r]) continue;
      if (p.steps.some((x) => x.run === r)) (p.done ??= {})[r] = { ok: false, error };
    }
  }
  return reduceRun(run, { event: "run_finished", time: last, ok: false, stopped: true, error: stopped ? "Stopped by you" : "QSMxT stopped before the run finished" });
}

/** What a process that ran every run of `run` took (a run not split into processes). */
export function recordPeak(run: LiveRun, bytes: number): void {
  for (const r of run.runs) (run.peaks ??= {})[r] = Math.max(run.peaks[r] ?? 0, bytes);
  for (const p of run.parts) for (const r of p.runs) (p.peaks ??= {})[r] = Math.max(p.peaks[r] ?? 0, bytes);
  run.version++;
}

const cache = new WeakMap<LiveRun, { version: number; state: RunState }>();

/**
 * The run as one state (its own tab, the activity indicator, the title): a plain run's part, or a
 * sweep's parts as sections (`sources`), their steps and outputs tagged with their folder.
 */
export function liveState(run: LiveRun): RunState {
  const hit = cache.get(run);
  if (hit && hit.version === run.version) return hit.state;
  let state: RunState;
  if (!run.sweep) {
    const p = run.parts[0];
    state = { ...p, warnings: run.warnings, finished: run.finished && { ...run.finished }, peaks: run.peaks && { ...run.peaks }, memory: run.memory };
  } else {
    const done: Record<string, { ok: boolean; error?: string }> = {};
    // A sweep's run is done once every variant's is (failed if any failed).
    for (const r of run.runs) {
      const ends = run.parts.map((p) => p.done?.[r]);
      if (ends.every((e) => e)) {
        const bad = ends.find((e) => !e!.ok);
        done[r] = { ok: !bad, error: bad?.error };
      }
    }
    state = {
      bidsDir: run.bidsDir, outputDir: run.outputDir, runs: run.runs, warnings: run.warnings, memory: run.memory, peaks: run.peaks,
      finished: run.finished, done: Object.keys(done).length ? done : undefined,
      steps: run.parts.flatMap((p) => p.steps.map((x) => ({ ...x, source: p.outputDir }))),
      outputs: run.parts.flatMap((p) => p.outputs.map((o) => ({ ...o, source: p.outputDir }))),
      sources: run.parts.map((p) => ({ deriv: p.outputDir, name: p.variant ?? "", state: p })),
    };
  }
  cache.set(run, { version: run.version, state });
  return state;
}
