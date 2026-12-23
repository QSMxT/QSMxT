/**
 * A `qsmxt run` over several runs, as a process per run: each run gets its own memory (a browser
 * gives each WebAssembly process at most 4 GB), as `qsmxt slurm` splits a job. A dry run first
 * (`--dry --events`, QSMxT's `run_plan` event) gives the runs, each one's memory estimate and
 * what the workers need; each run is then `qsmxt run … --include <key> --no-dataset-steps`, one
 * after another in one job tab, and `qsmxt aggregate` does the dataset-level steps over those that
 * succeeded, so the derivatives and methods text are what one process would have written. One run
 * view follows the whole job: the workers' events are merged into one run.
 */
import { quote } from "./guide.ts";
import type { JobScript } from "./jobs.ts";
import type { Vfs } from "./vfs.ts";
import type { ApiError } from "../protocol/index.ts";

/** QSMxT's `run_plan` event. */
export interface RunPlan {
  bids_dir: string;
  output_dir: string | null;
  derivatives_dir: string;
  runs: { key: string; memory_bytes: number }[];
  memory_limit_bytes: number | null;
  config_toml: string;
  num_echoes: number | null;
  force: boolean;
  debug: boolean;
  clean_intermediates: boolean;
  source_dicom: string | null;
  dicom_outputs: string[] | null;
  accepts: boolean;
  /** The named variant the results go to (`--variant`), null for derivatives/qsmxt. */
  variant?: { slug: string; name: string } | null;
}

/** Above this, a run is warned about before it starts (a process has 4 GB at most). */
export const MEMORY_WARN_BYTES = 3.5 * 1024 ** 3;

/** Memory as QSMxT writes it (GB of 1024³ bytes), so the page and its log agree. */
export const gb = (bytes: number) => `${(bytes / 1024 ** 3).toFixed(1)} GB`;

/** Whether `args` (without `qsmxt`) are a `qsmxt run` that could be split. */
export function splittable(args: string[]): boolean {
  return args[0] === "run" && !args.some((a) => /^--(dry-run|no-dataset-steps|help|events|sweep|sweep-file|variants)(=|$)/.test(a) || a === "-h");
}

/**
 * The plan of `qsmxt <args>` (a run), from a dry run with events; undefined when there is none.
 * `read` reads the events file back once the dry run has ended (`readBack`).
 */
export async function planOf(args: string[], quiet: (args: string[]) => Promise<{ code: number; stderr?: string }>, vfs: Pick<Vfs, "remove">, read: (path: string) => Promise<Uint8Array | undefined>, failed?: (error: string, code?: ApiError) => void): Promise<RunPlan | undefined> {
  const file = `/tmp/qsmxt-plan-${Date.now().toString(36)}.jsonl`;
  try {
    const result = await quiet([...args, "--dry", "--events", file]);
    const bytes = await read(file);
    if (result.code !== 0 || !bytes) {
      // Why it was refused: its run_finished's error, else the last line it wrote.
      let error = "";
      let code: ApiError | undefined;
      try {
        for (const line of new TextDecoder().decode(bytes).split("\n")) {
          const e = JSON.parse(line || "{}") as { event?: string; error?: string; error_code?: ApiError };
          if (e.event === "run_finished" && e.error) error = e.error;
          if (e.event === "run_finished" && e.error_code) code = e.error_code;
        }
      } catch {}
      failed?.(error || (result.stderr ?? "").trim().split("\n").pop() || "", code);
      return undefined;
    }
    const lines = new TextDecoder().decode(bytes).split("\n");
    for (const line of lines) {
      try {
        const event = JSON.parse(line) as { event?: string } & RunPlan;
        if (event.event === "run_plan") return event;
      } catch {}
    }
    return undefined;
  } finally {
    try {
      vfs.remove(file);
    } catch {}
  }
}

/** What a split job needs of the page: to follow its events as one run, and to report. */
export interface SplitHost {
  vfs: Vfs;
  /** A follower of run events (the run view): the merged events go to it. */
  follower(): { event(json: string): void; readonly emitted: boolean; ended?(stopped: boolean): void; attach?(log: string): void };
}

/**
 * The script of a split run: each run as its own process, then the aggregation over those that
 * succeeded; the events merged into one run (`run_started` with every run, each run's `run_done`,
 * one `run_finished`).
 */
export function splitScript(host: SplitHost, plan: RunPlan, line: string): JobScript {
  const config = `${plan.derivatives_dir}/pipeline_config.plan.toml`;
  host.vfs.writeFile(config, new TextEncoder().encode(plan.config_toml));
  const positional = [plan.bids_dir, ...(plan.output_dir ? [plan.output_dir] : [])];
  const shared = [
    "--config", config,
    ...(plan.num_echoes ? ["--num-echoes", String(plan.num_echoes)] : []),
    ...(plan.force ? ["--force"] : []), ...(plan.debug ? ["--debug"] : []),
  ];
  const workerOnly = [
    ...(plan.source_dicom ? ["--source-dicom", plan.source_dicom] : []),
    ...(plan.dicom_outputs?.length ? ["--dicom-outputs", plan.dicom_outputs.join(",")] : []),
  ];
  // A named variant: every process writes to it; only the first replaces what it held (with
  // --replace), the others find it holding these settings.
  const variant = plan.variant ? ["--variant", plan.variant.name] : [];
  const replace = /(^|\s)--replace(\s|$)/.test(line);
  const keys = plan.runs.map((r) => r.key);
  const done = new Map<string, { ok: boolean; error?: string }>();
  const inner = host.follower();
  const started = performance.now();
  let current = -1;
  let aggregated = false;
  const send = (event: Record<string, unknown>) => inner.event(JSON.stringify({ time: (performance.now() - started) / 1000, ...event }));
  send({
    event: "run_started", bids_dir: plan.bids_dir, output_dir: plan.derivatives_dir, runs: keys,
    memory_bytes: Object.fromEntries(plan.runs.map((r) => [r.key, r.memory_bytes])), split: true,
  });
  const fail = (key: string, error: string) => {
    if (done.has(key)) return;
    done.set(key, { ok: false, error });
    send({ event: "run_done", run: key, ok: false, error });
  };
  const follower = {
    get emitted() { return true; },
    event(json: string): void {
      let event: { event?: string; run?: string; ok?: boolean; error?: string };
      try {
        event = JSON.parse(json);
      } catch {
        return;
      }
      // Each worker starts and finishes its own run: the job has one start and one finish.
      if (event.event === "run_started") return;
      if (event.event === "run_finished") {
        const key = keys[current];
        if (!aggregated && key && !done.has(key)) {
          if (event.ok) done.set(key, { ok: true });
          else fail(key, event.error ?? "it stopped");
        }
        return;
      }
      if (event.event === "run_done" && event.run) done.set(event.run, { ok: !!event.ok, error: event.error });
      inner.event(json);
    },
    // The job ended (all its processes): the run view's end, if it has none yet.
    ended: (stopped: boolean) => inner.ended?.(stopped),
    attach: (log: string) => inner.attach?.(log),
  };
  return {
    follower,
    next(previous) {
      const key = keys[current];
      // How much memory the run took, beside its estimate.
      if (previous && key && !aggregated) send({ event: "run_memory", run: key, peak_bytes: previous.memory });
      if (previous && key && !aggregated && !done.has(key)) {
        if (previous.code === 0) done.set(key, { ok: true });
        else fail(key, `qsmxt stopped (exit code ${previous.code})`);
      }
      if (aggregated) return undefined;
      current++;
      if (current < keys.length) {
        return ["run", ...positional, ...shared, ...variant, ...(replace && current === 0 && variant.length ? ["--replace"] : []), ...workerOnly, "--include", keys[current], "--no-dataset-steps"];
      }
      aggregated = true;
      const ok = keys.filter((k) => done.get(k)?.ok);
      if (!ok.length) return undefined;
      return ["aggregate", ...positional, ...shared, ...variant, ...(plan.clean_intermediates ? ["--clean-intermediates"] : []),
        "--include", ...ok, "--command-line", line];
    },
    outOfMemory(args) {
      const at = args.indexOf("--include");
      const key = at >= 0 && args[0] === "run" ? args[at + 1] : undefined;
      if (key) fail(key, `ran out of memory (estimated ${gb(plan.runs.find((r) => r.key === key)?.memory_bytes ?? 0)}): try a lighter pipeline for it, or close other tabs and the Mask preview`);
    },
    done(code) {
      try {
        host.vfs.remove(config);
      } catch {}
      for (const key of keys) if (!done.has(key)) fail(key, code === undefined ? "it did not start" : "it was stopped");
      const ok = keys.filter((k) => done.get(k)?.ok).length;
      const methods = `${plan.derivatives_dir}/methods.md`;
      send({
        event: "run_finished", ok: ok === keys.length && code === 0, runs: keys, output_dir: plan.derivatives_dir,
        methods: host.vfs.exists(methods) ? methods : undefined,
        error: ok === keys.length ? (code === 0 ? undefined : `the aggregation stopped (exit code ${code})`) : `${keys.length - ok} of ${keys.length} runs failed`,
      });
    },
  };
}

/** The line a split job's tab shows: the command as given. */
export function lineOf(args: string[]): string {
  return ["qsmxt", ...args].map(quote).join(" ");
}
