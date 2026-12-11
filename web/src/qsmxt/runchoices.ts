/**
 * What the Run modal (runmodal.ts) lists, apart from the page for its tests: the QSM pipelines
 * (QSMxT's defaults, the saved ones, the toolbox reproductions this dataset's runs can run) and
 * the building blocks `compose.offers` gives, each with why it cannot run when it cannot; and
 * the `qsmxt run` arguments of a pipeline.
 */
import type { Offer } from "../protocol/index.ts";

/** A saved pipeline as `pipelines.list` gives it (pipelines.ts). */
export interface SavedRef {
  slug: string;
  name: string;
  description: string;
}

/** One run's toolbox pipelines, as `qsmxt validate` reports them. */
export interface RunPipelines {
  key: string;
  pipelines: { id: string; name: string; ok: boolean; reason?: string }[];
}

/** A QSM pipeline to run on the target's runs. */
export interface PipelineChoice {
  kind: "pipeline";
  key: string;
  section: "QSM pipelines";
  /** Its `--pipeline` argument; none for QSMxT's defaults. */
  arg?: string;
  name: string;
  /** The list's label (a toolbox pipeline's short name; a dataset's own, tagged). */
  label: string;
  description: string;
  available: boolean;
  reason?: string;
}

/** A building block (`compose.offers`). */
export interface BlockChoice {
  kind: "block";
  key: string;
  section: "Building blocks";
  label: string;
  offer: Offer;
  available: boolean;
  reason?: string;
}

export type RunChoice = PipelineChoice | BlockChoice;

/** QSMxT's defaults: the plain results (derivatives/qsmxt), unless a name is given. */
export const DEFAULTS_KEY = "qsm:";

/** Whether run `key` is one of `includes` (`--include` patterns: run keys, or `sub-1_*`). */
export function included(key: string, includes: string[]): boolean {
  if (!includes.length) return true;
  return includes.some((p) => new RegExp(`^${p.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".")}$`).test(key));
}

/**
 * The toolbox pipelines of the runs targeted (`includes`; every run when none matches): one
 * that any of them can run is available, else greyed with the first run's reason.
 */
export function toolboxOf(runs: RunPipelines[], includes: string[]): Map<string, { name: string; ok: boolean; reason?: string }> {
  const on = runs.filter((r) => included(r.key, includes));
  const out = new Map<string, { name: string; ok: boolean; reason?: string }>();
  for (const r of on.length ? on : runs) {
    for (const p of r.pipelines) {
      if (p.name === "QSMxT defaults") continue;
      const was = out.get(p.id);
      out.set(p.id, { name: p.name, ok: p.ok || !!was?.ok, reason: p.ok || was?.ok ? undefined : was?.reason ?? p.reason });
    }
  }
  return out;
}

/**
 * The QSM pipelines, in the order the list shows them: QSMxT's defaults, the library's saved
 * pipelines, the dataset's own, then the toolbox pipelines (short names where several share a toolbox).
 */
export function pipelineChoices(library: SavedRef[], own: SavedRef[], toolbox: Map<string, { name: string; ok: boolean; reason?: string }>, short: (names: string[]) => Map<string, string>): PipelineChoice[] {
  const section = "QSM pipelines" as const;
  const out: PipelineChoice[] = [{ kind: "pipeline", key: DEFAULTS_KEY, section, name: "QSMxT defaults", label: "QSMxT defaults", description: "QSMxT's own settings.", available: true }];
  for (const p of library) out.push({ kind: "pipeline", key: `qsm:${p.slug}`, section, arg: p.slug, name: p.name, label: p.name, description: p.description, available: true });
  for (const p of own) out.push({ kind: "pipeline", key: `qsm:dataset:${p.slug}`, section, arg: p.slug, name: p.name, label: `${p.name} · this dataset`, description: p.description, available: true });
  const names = short([...toolbox.values()].map((b) => b.name));
  for (const [id, b] of toolbox) {
    out.push({ kind: "pipeline", key: `qsm:${id}`, section, arg: id, name: b.name, label: names.get(b.name) ?? b.name, description: b.name, available: b.ok, reason: b.ok ? undefined : b.reason });
  }
  return out;
}

/** The building blocks, as `compose.offers` gives them. */
export function blockChoices(offers: Offer[]): BlockChoice[] {
  return offers.map((o) => ({ kind: "block", key: `block:${o.pipeline}`, section: "Building blocks", label: o.label, offer: o, available: o.available, reason: o.reason ?? undefined }));
}

/**
 * A pipeline's `qsmxt run` arguments. Its results go in a variant named `name` (`--variant`
 * alone when that is the pipeline's own name); QSMxT's defaults with no name, the plain results.
 */
export function pipelineArgs(bids: string, choice: PipelineChoice, name: string, runs: string[]): string[] {
  const args = ["run", bids];
  if (choice.arg) args.push("--pipeline", choice.arg);
  const named = name.trim();
  if (choice.arg && (!named || named === choice.name)) args.push("--variant");
  else if (named && !(choice.key === DEFAULTS_KEY && named === choice.name)) args.push("--variant", named);
  if (runs.length) args.push("--include", ...runs);
  return args;
}

/** The choice to start on: `wanted` when it is listed, else the first available of `prefer`'s section, else the first available. */
export function startChoice(choices: RunChoice[], wanted?: string, prefer?: RunChoice["section"]): RunChoice | undefined {
  return choices.find((c) => c.key === wanted)
    ?? (prefer ? choices.find((c) => c.section === prefer && c.available) : undefined)
    ?? choices.find((c) => c.available) ?? choices[0];
}

/** The next choice from `at` in direction `step` (±1), wrapping; every choice can be picked (an unavailable one says why). */
export function nextChoice(choices: RunChoice[], at: number, step: 1 | -1): number {
  if (!choices.length) return -1;
  return (at + step + choices.length) % choices.length;
}
