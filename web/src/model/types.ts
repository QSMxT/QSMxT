/**
 * The page's model of QSMxT runs: a results folder's runs, their steps and outputs, as followed
 * from a run's events (reducer.ts) or read back from disk (qsmxt/results.ts). Pure data, no DOM.
 */

export interface Output {
  run: string;
  step: string | null;
  path: string;
  kind: string;
  label: string;
  units: string | null;
  published: boolean;
  /** One of the run's input images (the BIDS files), listed under Load. */
  input?: boolean;
  /** The results folder (pipeline) it is from, in a view of several (else the state's). */
  source?: string;
}

export interface Step {
  run: string;
  step: string;
  label: string;
  started: number;
  seconds?: number;
  cached?: boolean;
  /** It never finished: its run failed or stopped. */
  failed?: boolean;
  /** It never finished because the run was stopped. */
  stopped?: boolean;
  /** A cached step: how long it took when it ran, if known. */
  was?: number;
  /** The results folder (pipeline) it is from, in a view of several (else the state's). */
  source?: string;
  /** What it is doing, while it runs ("Rescaling phase to radians"). */
  what?: string;
  /** Its pill's names (QSMxT's `short`, when the event carries it). */
  short?: { name: string; abbrev: string };
}

/** A step a run will take, from its plan (`run_started`'s `plans`). */
export interface PlannedStep {
  step: string;
  label: string;
  /** A step the scan's header decides: when it runs. */
  only_when?: string | null;
  short?: { name: string; abbrev: string };
}

export interface Finished {
  ok: boolean;
  error?: string;
  methods?: string;
  seconds: number;
  stopped?: boolean;
}

/** How a run ended: a failed one's error, the step it stopped at, and when (Unix seconds). */
export interface RunEnd {
  ok: boolean;
  error?: string;
  step?: string;
  label?: string;
  at?: number;
}

export interface RunState {
  bidsDir: string;
  outputDir: string;
  runs: string[];
  steps: Step[];
  outputs: Output[];
  warnings: string[];
  finished?: Finished;
  /** Read back from a derivatives folder (results.ts) rather than followed as a run. */
  saved?: boolean;
  /** Each run's end (`run_done`, or its status read back), by run. */
  done?: Record<string, RunEnd>;
  /** Each run's steps to come (`run_started`), by run: a run going shows them all from its start. */
  plans?: Record<string, PlannedStep[]>;
  /** Each run's estimated peak memory (`run_started`), and what it took, by run. */
  memory?: Record<string, number>;
  peaks?: Record<string, number>;
  /** Each run's memory over time and its steps' times (QSMxT's `resources.json`, resolved). */
  resources?: Record<string, { interval_s: number; samples: { t: number; rss_bytes: number | null; cpu_cores: number | null }[]; steps: { name: string; start: number; end: number }[] }>;
  /** Runs still running (results read back while `qsmxt run` writes them): not failed. */
  running?: string[];
  /**
   * Which variant of the pipeline these results are (a sweep's), when there are several: results
   * are keyed by dataset, variant and run. Undefined for a plain run.
   */
  variant?: string;
  /**
   * A dataset's results sets shown together (the Dataset view): each folder and its pipeline's
   * name, the steps and outputs tagged with theirs (`source`). Undefined: one, `outputDir`.
   */
  sources?: { deriv: string; name: string; state?: RunState }[];
  /**
   * The multi-orientation groups among these results (COSMOS or STI over several runs), by key.
   * Never in `runs`: a group is no input, never run on its own, and not counted as a run; its
   * steps and outputs are in `steps` and `outputs` under its key.
   */
  groups?: Record<string, GroupOf>;
}

/** A multi-orientation group (QSMxT's `GroupInfo`): how it was made, and from which runs. */
export interface GroupOf {
  method: "cosmos" | "sti";
  /** Its member runs, by key, the reference orientation first. */
  members: string[];
}

/** The groups of `state`, by key order. */
export function groupKeys(state: RunState): string[] {
  return Object.keys(state.groups ?? {}).sort();
}

/** Whether `key` is a multi-orientation group of `state`. */
export function isGroup(state: RunState, key: string): boolean {
  return !!state.groups?.[key];
}

/** A group's name as people read it: "COSMOS · sub-1 ses-1 (2 runs)". */
export function groupLabel(key: string, g: GroupOf): string {
  const parts = key.split("_");
  const where = parts.slice(0, -1).join(" ");
  const n = g.members.length;
  return `${g.method === "sti" ? "STI" : "COSMOS"} · ${where || key}${n ? ` (${n} runs)` : ""}`;
}

/** A group's members as people read them: what tells each apart ("acq-a, acq-b"), else their keys. */
export function groupMembers(key: string, g: GroupOf): string {
  const shared = new Set(key.split("_"));
  return g.members.map((m) => m.split("_").filter((t) => !shared.has(t)).join(" ") || m).join(", ");
}

/** A run's or a group's name in `state`: a group's label, else the run's (`sub-1 · MEGRE`). */
export function keyLabel(state: RunState | undefined, key: string): string {
  const g = state?.groups?.[key];
  return g ? groupLabel(key, g) : key.replace(/_/g, " · ");
}

/** Where one run of several stands. */
export type RunStatus = "queued" | "running" | "done" | "failed";

/** Where `run` stands in `state`: from its `run_done`, else from its steps. */
export function runStatus(state: RunState, run: string): RunStatus {
  if (state.running?.includes(run)) return "running";
  const done = state.done?.[run];
  if (done) return done.ok ? "done" : "failed";
  let any = false;
  for (const s of state.steps) {
    if (s.run !== run) continue;
    any = true;
    if (s.failed) return "failed";
  }
  // No steps: a run that ended without starting failed; one with no results on disk was not run.
  if (!any) return state.finished && !state.saved ? "failed" : "queued";
  if (state.finished || state.saved) return "done";
  return "running";
}

/**
 * A run's status in words, one wording for every list (the runs table, Processing): "running ·
 * Inversion", "done ✓", "failed ✗", "queued", "interrupted", "— not in this run".
 */
export function statusText(status: RunStatus | "interrupted" | "outside" | "none", step?: string, form: "table" | "plain" = "table"): string {
  switch (status) {
    case "running": return `running · ${step ?? "starting"}`;
    case "done": return form === "table" ? "done ✓" : "done";
    case "failed": return form === "table" ? "failed ✗" : "failed";
    case "interrupted": return "interrupted";
    case "outside": return form === "table" ? "— not in this run" : "not in this run";
    case "none": return form === "table" ? "—" : "no results";
    default: return "queued";
  }
}

const NIFTI = /\.nii(\.gz)?$/i;

/** The χ map among a run's outputs: the published one, else the last. */
export function chiMap(state: RunState, run?: string): Output | undefined {
  const chis = state.outputs.filter((o) => o.kind === "chi" && NIFTI.test(o.path) && (!run || o.run === run));
  return chis.filter((o) => o.published).pop() ?? chis.pop();
}

/**
 * Per-run indexes of a state's steps, built once per render (the Processing table, the runs table):
 * each run's steps in order, its last record of each step, the step under way.
 */
export interface StepIndex {
  steps(run: string): Step[];
  last(run: string, step: string): Step | undefined;
  going(run: string): Step | undefined;
}

export function indexSteps(state: RunState): StepIndex {
  const byRun = new Map<string, Step[]>();
  const last = new Map<string, Map<string, Step>>();
  for (const s of state.steps) {
    let list = byRun.get(s.run);
    if (!list) byRun.set(s.run, (list = []));
    list.push(s);
    let m = last.get(s.run);
    if (!m) last.set(s.run, (m = new Map()));
    m.set(s.step, s);
  }
  return {
    steps: (run) => byRun.get(run) ?? [],
    last: (run, step) => last.get(run)?.get(step),
    going: (run) => {
      const list = byRun.get(run) ?? [];
      for (let i = list.length - 1; i >= 0; i--) if (list[i].seconds === undefined && !list[i].failed) return list[i];
      return undefined;
    },
  };
}
