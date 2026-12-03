/**
 * A dataset's reconstructions (its results folders: the plain `derivatives/qsmxt`, and each named
 * variant's), as the Dataset view lists them: name, colour, pipeline kind, how many runs each has
 * finished or failed, how long they took, when they ran (QSMxT's `results.list`), and the settings
 * that differ from QSMxT's defaults (`pipelines.diff`).
 */
import { runStatus, type RunState } from "../model/types.ts";
import { fromPage, toPage, type ReconKind, type Reconstruction, type ResultsList, type SettingDiff } from "../protocol/index.ts";

/** One colour per reconstruction, in their order (dots, plots, compare columns). */
export const RECON_COLOURS = ["#9d6bff", "#4cc38a", "#5aa9ff", "#f5c46b", "#ff8fa3", "#66d9e8", "#c3a6ff", "#a3e635"];

export interface Recon {
  deriv: string;
  name: string;
  colour: string;
  state: RunState;
  /** The plain `derivatives/qsmxt`, which has no name yet. */
  unnamed: boolean;
  /** Built in, Toolbox, Saved, Sweep · <name>, or Unnamed. */
  kind: string;
  /** A sweep variant's axis values ("inversion.alpha = 0.1"). */
  axes?: string;
  ok: number;
  failed: number;
  /** The runs it has results for, of the dataset's. */
  total: number;
  /** The runs' computing time, summed (cached steps not counted). */
  seconds: number;
  /** Some of its runs are going now. */
  running: boolean;
  /** What QSMxT says of it (undefined for a folder a run has only just made). */
  info?: Reconstruction;
}

const KIND: Record<ReconKind, string> = { unnamed: "Unnamed", built_in: "Built in", toolbox: "Toolbox", saved: "Saved", sweep: "Sweep" };

/** A reconstruction's kind in words. */
export function kindText(r: Reconstruction): string {
  return r.kind === "sweep" && r.sweep ? `Sweep · ${r.sweep}` : KIND[r.kind];
}

/** A reconstruction's runs in a few words: "4/4 ✓", "2/4 · running", "0/4 · 2 ✗" (one wording). */
export function reconProgress(r: Reconstruction, total: number): { text: string; ok: number; failed: number; running: boolean } {
  const c = r.status.counts;
  const ok = c.done;
  const running = c.running + c.queued > 0;
  const failed = running ? 0 : c.failed + c.interrupted;
  const n = total || r.status.runs.length;
  return { text: `${ok}/${n}${running ? " · running" : failed ? ` · ${failed} ✗` : ok === n && n ? " ✓" : ""}`, ok, failed, running };
}

/** The reconstructions of a Dataset view's state (its `sources`), in order, with what QSMxT says of each. */
export function reconsOf(state: RunState, list: ResultsList | undefined): Recon[] {
  return (state.sources ?? []).map((src, i) => {
    const part = src.state ?? state;
    const info = list?.reconstructions.find((r) => toPage(r.folder) === src.deriv);
    const unnamed = info ? info.slug === null : !/\/qsmxt-variants\//.test(src.deriv);
    const kind = info ? kindText(info) : unnamed ? KIND.unnamed : "Saved";
    const axes = info?.axes.length ? info.axes.map((a) => `${a.key} = ${typeof a.value === "string" ? a.value : JSON.stringify(a.value)}`).join(", ") : undefined;
    // Counts from the state (QSMxT's, with a run going laid over it).
    const statuses = part.runs.map((r) => (part.steps.some((x) => x.run === r) ? runStatus(part, r) : undefined));
    const ok = statuses.filter((x) => x === "done").length;
    const failed = statuses.filter((x) => x === "failed").length;
    const running = statuses.some((x) => x === "running") || !!part.running?.length;
    const seconds = part.steps.filter((x) => !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
    return {
      deriv: src.deriv, name: unnamed ? "QSMxT results (unnamed)" : info?.name ?? src.name, colour: RECON_COLOURS[i % RECON_COLOURS.length], state: part,
      unnamed, kind, axes, ok, failed, total: state.runs.length, seconds, running, info,
    };
  });
}

export interface When {
  start: number;
  end: number;
  /** From the files' times (no provenance record): roughly. */
  approx: boolean;
}

/** When a reconstruction ran: its provenance's first start and last end (QSMxT's). */
export function whenRan(r: Recon): When | undefined {
  const i = r.info;
  if (!i?.finished && !i?.started) return undefined;
  const end = (i.finished ?? i.started!) * 1000;
  const start = i.started ? i.started * 1000 : end - r.seconds * 1000;
  return { start, end, approx: false };
}

/** A setting a pipeline changes from QSMxT's defaults. */
export type Differs = SettingDiff;

const differsCache = new Map<string, Promise<Differs[] | undefined>>();

/**
 * The settings a reconstruction's recorded configuration changes from QSMxT's defaults
 * (`pipelines.diff`), kept per configuration and its time.
 */
export function differsOf(diff: (config: string) => Promise<SettingDiff[]>, r: Recon, mtime?: number): Promise<Differs[] | undefined> {
  const config = r.info?.config;
  if (!config) return Promise.resolve(undefined);
  const key = `${config}@${mtime ?? ""}`;
  let got = differsCache.get(key);
  if (!got) {
    got = diff(toPage(fromPage(config))).catch(() => undefined);
    differsCache.set(key, got);
  }
  return got;
}

/** A time of day ("18:04"), or a date with it when not today. */
export function clock(t: number): string {
  const d = new Date(t);
  const hm = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? hm : `${d.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${hm}`;
}

/** Each run's result in results folder `deriv` (of `list`), by run key: done, or failed (QSMxT's status). */
export function runResultsOf(list: ResultsList | undefined, deriv: string): Map<string, "done" | "failed"> {
  const out = new Map<string, "done" | "failed">();
  const r = list?.reconstructions.find((x) => toPage(x.folder) === deriv);
  for (const run of r?.status.runs ?? []) {
    if (run.state === "done") out.set(run.key, "done");
    else if (run.state === "failed" || run.state === "interrupted") out.set(run.key, "failed");
  }
  return out;
}
