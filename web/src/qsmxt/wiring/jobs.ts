/**
 * The page's qsmxt commands, each in a job tab of its own (jobs.ts): `qsmxt run` planned first
 * and split over processes (split.ts), a variant's clash asked about, and what a command writes.
 */
import { askChoice, toast } from "../../app/ui.ts";
import { readBack } from "../../backend/backend.ts";
import type { ApiError } from "../../protocol/index.ts";
import { quote } from "../guide.ts";
import type { Recogniser } from "../recognise.ts";
import { words } from "../shell.ts";
import { gb, MEMORY_WARN_BYTES, planOf, splitScript, splittable } from "../split.ts";
import type { Page } from "./page.ts";

export type Commands = ReturnType<typeof createCommands>;

export function createCommands(page: Page) {
  const { vfs, backend } = page;
  /** Runs `line` (a qsmxt command) in a job tab of its own; its exit code, or undefined when it did not run. */
  async function command(line: string): Promise<number | undefined> {
    if (!page.module) {
      toast("QSMxT is still loading.", "info");
      return undefined;
    }
    const args = words(line);
    if (args[0] === "qsmxt") args.shift();
    const activity = writing(args);
    try {
      if (splittable(args)) return await runQsmJob(args, line);
      return await page.jobs.run(line);
    } finally {
      activity?.done();
    }
  }

  /**
   * `qsmxt run`: planned first (each run's memory estimate), warned about when a run may not fit,
   * and over several runs, a process per run with one run view (split.ts).
   */
  async function runQsmJob(args: string[], line: string): Promise<number | undefined> {
    let refused: ApiError | undefined;
    const plan = await planOf(args, page.checks.quiet, vfs, (path) => readBack(backend, vfs, path), (_error, code) => { refused = code; });
    // A named variant holding results made with other settings: replace them, or keep both
    // (QSMxT's error code says so, and the next free name).
    const clash = refused as ApiError | undefined;
    if (!plan && clash?.code === "variant_settings_differ") return variantClash(args, clash);
    if (!plan) return page.jobs.run(line);
    // Natively, QSMxT runs the runs itself, several at once as memory allows: one process.
    if (backend.runsAsJobs) return page.jobs.run(line);
    const heavy = plan.runs.filter((r) => r.memory_bytes > MEMORY_WARN_BYTES);
    if (heavy.length) {
      const what = heavy.length === 1 ? `${heavy[0].key.replace(/_/g, " · ")} is estimated to need ${gb(heavy[0].memory_bytes)}`
        : `${heavy.length} runs are estimated to need up to ${gb(Math.max(...heavy.map((r) => r.memory_bytes)))}`;
      const go = await askChoice(`${what}; the browser gives each QSMxT process at most 4 GB, so it may run out of memory.`,
        [{ label: "Run anyway", value: "run" as const }], "Cancel");
      if (go !== "run") return undefined;
    }
    // One run, or settings the split cannot carry (accepted recommendations): one process.
    if (plan.runs.length < 2 || plan.accepts) return page.jobs.run(line);
    const script = splitScript({ vfs, follower: page.runs.runFollower }, plan, line);
    return page.jobs.run(line, script, `QSM run: ${plan.runs.length} runs`);
  }

  /**
   * `qsmxt run … --variant` refused: the variant holds results made with other settings. As the
   * TUI asks: Replace results (`--replace`), Keep both (a new variant "<name> (2)", the next free
   * number), or Cancel.
   */
  async function variantClash(args: string[], clash: Extract<ApiError, { code: "variant_settings_differ" }>): Promise<number | undefined> {
    const name = clash.name;
    const differs = clash.differences.map((d) => `${d.label}: ${d.from} → ${d.to}`).join("; ");
    const choice = await askChoice(`${name}'s results were made with different settings${differs ? ` (${differs})` : ""}.`, [
      { label: "Replace results", value: "replace" as const, danger: true },
      { label: "Keep both", value: "both" as const },
    ], "Cancel");
    if (!choice) return undefined;
    // The arguments without --variant [name] and --replace.
    const rest: string[] = [];
    for (let i = 0; i < args.length; i++) {
      if (args[i] === "--replace") continue;
      if (args[i] === "--variant") {
        if (args[i + 1] !== undefined && !args[i + 1].startsWith("-")) i++;
        continue;
      }
      if (args[i].startsWith("--variant=")) continue;
      rest.push(args[i]);
    }
    const variant = choice === "both" ? clash.next_free.name : name;
    const next = ["qsmxt", ...rest, "--variant", variant, ...(choice === "replace" ? ["--replace"] : [])];
    return command(next.map((w) => quote(w)).join(" "));
  }

  /**
   * The activity of a qsmxt command that writes files under /data (a conversion, a run): what it
   * writes is looked at once it has finished. The TUI, help and checks write nothing.
   */
  function writing(args: string[]): ReturnType<Recogniser["activity"]> | undefined {
    const [sub] = args;
    if (!sub || /^(tui|validate|help|--help|-h|--version|news|recommend)$/.test(sub)) return undefined;
    // It holds back only the folder it writes: its last /data path that is not a file already
    // (a conversion's or run's output); unknown, everything.
    const out = args.slice(1).filter((a) => a.startsWith("/data") && vfs.lookup(a)?.kind !== "file").pop();
    return page.recogniser.activity(`qsmxt ${sub} is writing files…`, "Being written…", undefined, out);
  }
  return { command, writing };
}
