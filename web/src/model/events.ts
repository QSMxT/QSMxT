/**
 * QSMxT's run events (`qsmxt_io::events`), parsed once into a typed union. Both shapes are read:
 * today's (page paths, no `run_id`) and protocol v1's envelope (`run_id`, `folder`, `short` on
 * steps, `outputs` on `step_cached`, DataPaths; crates/qsmxt-protocol/PROTOCOL.md §4.2), with
 * paths turned into page paths (`/data/…`) by the caller's `toPage`.
 */
import type { Output, PlannedStep } from "./types.ts";

interface Base {
  time: number;
  /** The invocation's id (v1); else the follower gives one. */
  run_id?: string;
  /** The results folder this event is of (a sweep's variant's), when it says. */
  output_dir?: string;
}

export interface SweepVariant {
  slug: string;
  name: string;
  output_dir: string;
  plans?: Record<string, PlannedStep[]>;
}

export interface RunStarted extends Base {
  event: "run_started";
  bids_dir: string;
  runs: string[];
  memory_bytes?: Record<string, number>;
  plans?: Record<string, PlannedStep[]>;
  variant?: { slug?: string; name?: string } | null;
  sweep?: { name?: string; variants?: SweepVariant[] } | null;
}

type StepShort = { name: string; abbrev: string };

export interface StepStarted extends Base { event: "step_started"; run: string; step: string; label?: string; what?: string; short?: StepShort }
export interface StepCached extends Base { event: "step_cached"; run: string; step: string; label?: string; short?: StepShort; outputs?: Output[]; seconds_when_computed?: number }
export interface StepFinished extends Base { event: "step_finished"; run: string; step: string; label?: string; seconds?: number; short?: StepShort }
export interface OutputEvent extends Base { event: "output"; output: Output }
export interface Message extends Base { event: "warning" | "error"; message: string; run?: string }
export interface RunMemory extends Base { event: "run_memory"; run: string; peak_bytes: number }
export interface RunDone extends Base { event: "run_done"; run: string; ok: boolean; error?: string }
export interface RunFinished extends Base { event: "run_finished"; ok: boolean; error?: string; error_code?: { code: string; [k: string]: unknown }; methods?: string; stopped?: boolean }

export type RunEvent = RunStarted | StepStarted | StepCached | StepFinished | OutputEvent | Message | RunMemory | RunDone | RunFinished;

const str = (v: unknown): string | undefined => (typeof v === "string" ? v : typeof v === "number" ? String(v) : undefined);
const num = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) ? v : undefined);
const short = (v: unknown): StepShort | undefined => {
  const o = v as { name?: unknown; abbrev?: unknown } | null | undefined;
  return o && typeof o.name === "string" && typeof o.abbrev === "string" ? { name: o.name, abbrev: o.abbrev } : undefined;
};

/** Whether a decoded event is one of the TUI's (`tui_*`), told by its tag, never its text. */
export function isTuiEvent(e: unknown): boolean {
  const tag = (e as { event?: unknown } | null)?.event;
  return typeof tag === "string" && tag.startsWith("tui_");
}

/** Identity: paths are page paths already (today's events). */
const same = (p: string) => p;

function outputOf(o: Record<string, unknown>, toPage: (p: string) => string, run?: string, step?: string | null): Output | undefined {
  const path = str(o.path);
  if (!path) return undefined;
  return {
    run: str(o.run) ?? run ?? "",
    step: str(o.step) ?? step ?? null,
    path: toPage(path),
    kind: str(o.kind) ?? "other",
    label: str(o.label) ?? path.split("/").pop()!,
    units: str(o.units) ?? null,
    published: o.published === true,
  };
}

function plansOf(v: unknown): Record<string, PlannedStep[]> | undefined {
  if (!v || typeof v !== "object") return undefined;
  const out: Record<string, PlannedStep[]> = {};
  for (const [run, list] of Object.entries(v as Record<string, unknown>)) {
    if (!Array.isArray(list)) continue;
    out[run] = list.flatMap((p) => {
      const step = str((p as { step?: unknown }).step);
      if (!step) return [];
      const label = str((p as { label?: unknown }).label) ?? step;
      const when = (p as { only_when?: unknown }).only_when;
      return [{ step, label, only_when: typeof when === "string" ? when : null, short: short((p as { short?: unknown }).short) }];
    });
  }
  return out;
}

/**
 * One event from QSMxT's JSON: typed and checked, its paths page paths. Undefined when it is not a
 * run event this page follows (a TUI event, a run plan, malformed text).
 */
export function parseEvent(input: string | Record<string, unknown>, toPage: (p: string) => string = same): RunEvent | undefined {
  let e: Record<string, unknown>;
  if (typeof input === "string") {
    try {
      e = JSON.parse(input) as Record<string, unknown>;
    } catch {
      return undefined;
    }
  } else e = input;
  if (!e || typeof e !== "object" || typeof e.event !== "string" || isTuiEvent(e)) return undefined;
  // v1: the envelope's fields beside the event's own.
  const base: Base = { time: num(e.time) ?? 0 };
  const runId = str(e.run_id);
  if (runId) base.run_id = runId;
  const dir = str(e.output_dir);
  if (dir) base.output_dir = toPage(dir);
  const run = str(e.run) ?? "";
  const step = str(e.step) ?? "";
  switch (e.event) {
    case "run_started": {
      const sweep = e.sweep as { name?: unknown; variants?: unknown } | null | undefined;
      const variants = Array.isArray(sweep?.variants)
        ? (sweep!.variants as Record<string, unknown>[]).map((v) => ({ slug: str(v.slug) ?? "", name: str(v.name) ?? str(v.slug) ?? "", output_dir: toPage(str(v.output_dir) ?? ""), plans: plansOf(v.plans) }))
        : undefined;
      const variant = e.variant as { slug?: unknown; name?: unknown } | null | undefined;
      return {
        ...base, event: "run_started", bids_dir: toPage(str(e.bids_dir) ?? ""),
        runs: Array.isArray(e.runs) ? (e.runs as unknown[]).map(String) : [],
        memory_bytes: e.memory_bytes && typeof e.memory_bytes === "object" ? (e.memory_bytes as Record<string, number>) : undefined,
        plans: plansOf(e.plans),
        variant: variant ? { slug: str(variant.slug), name: str(variant.name) } : null,
        sweep: variants ? { name: str(sweep?.name), variants } : null,
      };
    }
    case "step_started":
      return { ...base, event: "step_started", run, step, label: str(e.label), what: str(e.what), short: short(e.short) };
    case "step_cached": {
      const outputs = Array.isArray(e.outputs) ? (e.outputs as Record<string, unknown>[]).map((o) => outputOf(o, toPage, run, step)).filter((o): o is Output => !!o) : undefined;
      return { ...base, event: "step_cached", run, step, label: str(e.label), short: short(e.short), outputs, seconds_when_computed: num(e.seconds_when_computed) };
    }
    case "step_finished":
      return { ...base, event: "step_finished", run, step, label: str(e.label), seconds: num(e.seconds), short: short(e.short) };
    case "output": {
      const output = outputOf(e, toPage);
      return output ? { ...base, event: "output", output } : undefined;
    }
    case "warning":
    case "error":
      return { ...base, event: e.event, message: str(e.message) ?? "", run: str(e.run) };
    case "run_memory":
      return { ...base, event: "run_memory", run, peak_bytes: num(e.peak_bytes) ?? 0 };
    case "run_done":
      return { ...base, event: "run_done", run, ok: e.ok === true, error: str(e.error) };
    case "run_finished": {
      const code = e.error_code as { code?: unknown } | undefined;
      return {
        ...base, event: "run_finished", ok: e.ok === true, error: str(e.error), methods: str(e.methods) ? toPage(str(e.methods)!) : undefined,
        stopped: e.stopped === true ? true : undefined,
        error_code: code && typeof code.code === "string" ? (code as { code: string }) : undefined,
      };
    }
    default:
      return undefined;
  }
}
