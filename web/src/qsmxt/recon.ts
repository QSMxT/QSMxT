/**
 * A dataset's reconstructions (its results folders: the plain `derivatives/qsmxt`, and each named
 * variant's), as the Dataset view lists them: name, colour, pipeline kind, how many runs each has
 * finished or failed, how long they took, when they ran, and the settings that differ from QSMxT's
 * defaults (`qsmxt pipelines show <its pipeline_config.toml> --json`).
 */
import { variantOf, type RunResult } from "./datamodel.ts";
import { runStatus, type RunState } from "../model/types.ts";
import type { Vfs } from "./vfs.ts";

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
}

/** The built-in toolbox pipelines' ids (`qsmxt pipelines list`): a variant named after one. */
const BUILT_IN = new Set(["medi-toolbox", "sti-suite-ilsqr", "sti-suite-star", "qsmart", "heidi", "chi-sep-ilsqr", "chi-sep-medi", "chi-sepnet", "decompose", "uk-biobank"]);

function json<T>(vfs: Vfs, path: string): T | undefined {
  try {
    return JSON.parse(new TextDecoder().decode(vfs.readFile(path))) as T;
  } catch {
    return undefined;
  }
}

/** The reconstructions of a Dataset view's state (its `sources`), in order. */
export function reconsOf(vfs: Vfs, state: RunState, results?: (deriv: string) => Map<string, RunResult>): Recon[] {
  return (state.sources ?? []).map((src, i) => {
    const part = src.state ?? state;
    const v = json<{ base_pipeline?: string; sweep?: string; axis_values?: Record<string, unknown> }>(vfs, `${src.deriv}/variant.json`);
    const unnamed = !variantOf(src.deriv);
    const kind = unnamed ? "Unnamed" : v?.sweep ? `Sweep · ${v.sweep}` : v?.base_pipeline === "qsmxt-defaults" || v?.base_pipeline === "qsmxt" ? "Built in" : v?.base_pipeline && BUILT_IN.has(v.base_pipeline) ? "Toolbox" : "Saved";
    const axes = v?.axis_values && v.sweep ? Object.entries(v.axis_values).map(([k, x]) => `${k} = ${String(x)}`).join(", ") : undefined;
    const statuses = part.runs.map((r) => (part.steps.some((x) => x.run === r) ? runStatus(part, r) : undefined));
    const res = results?.(src.deriv);
    const ok = res ? [...res.values()].filter((x) => x === "done").length : statuses.filter((x) => x === "done").length;
    // Runs still going (results being written now) are running (runStatus), not failed.
    const failed = res ? [...res.values()].filter((x) => x === "failed").length : statuses.filter((x) => x === "failed").length;
    const running = statuses.some((x) => x === "running") || !!part.running?.length;
    const seconds = part.steps.filter((x) => !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
    return {
      deriv: src.deriv, name: unnamed ? "QSMxT results (unnamed)" : src.name, colour: RECON_COLOURS[i % RECON_COLOURS.length], state: part,
      unnamed, kind, axes, ok, failed, total: state.runs.length, seconds, running,
    };
  });
}

export interface When {
  start: number;
  end: number;
  /** From the files' times (no provenance record): roughly. */
  approx: boolean;
}

/**
 * When a reconstruction ran: its provenance's first start and last end
 * (`prov/prov-qsmxt_act.json`), else the times its runs' states were written (approx.).
 */
export async function whenRan(vfs: Vfs, deriv: string, seconds: number): Promise<When | undefined> {
  try {
    const text = new TextDecoder().decode(await vfs.load(`${deriv}/prov/prov-qsmxt_act.json`));
    const times = (key: string) => [...text.matchAll(new RegExp(`"${key}"\\s*:\\s*"([^"]+)"`, "g"))].map((m) => Date.parse(m[1])).filter(Number.isFinite);
    const starts = times("StartedAtTime");
    const ends = times("EndedAtTime");
    if (starts.length && ends.length) return { start: Math.min(...starts), end: Math.max(...ends), approx: false };
  } catch {}
  let end = 0;
  try {
    for (const [path, node] of vfs.walk(`${deriv}/workflow`)) if (path.endsWith("/.pipeline_state.json")) end = Math.max(end, node.mtime);
  } catch {}
  if (!end) return undefined;
  return { start: end - seconds * 1000, end, approx: true };
}

/** A setting a pipeline changes from QSMxT's defaults (`qsmxt pipelines show --json`). */
export interface Differs {
  path: string;
  label: string;
  from: string;
  to: string;
}

const differsCache = new Map<string, Promise<Differs[] | undefined>>();

/** The settings a reconstruction's recorded configuration changes from QSMxT's defaults. */
export function differsOf(quiet: (args: string[]) => Promise<{ code: number; stdout: string }>, vfs: Vfs, deriv: string): Promise<Differs[] | undefined> {
  const config = `${deriv}/pipeline_config.toml`;
  const mtime = vfs.lookup(config)?.mtime;
  if (mtime === undefined) return Promise.resolve(undefined);
  const key = `${config}@${mtime}`;
  let got = differsCache.get(key);
  if (!got) {
    got = quiet(["pipelines", "show", config, "--json"]).then((r) => {
      if (r.code !== 0) return undefined;
      try {
        return (JSON.parse(r.stdout) as { settings_differing_from_defaults?: Differs[] }).settings_differing_from_defaults;
      } catch {
        return undefined;
      }
    });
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
