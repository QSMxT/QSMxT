/**
 * Runs, from their events: each process's follower (the store, the run's tab, the activity
 * indicator), a run's end, the results lists asked again, and what happens after a process ends.
 */
import { toast } from "../../app/ui.ts";
import type { QsmxtProcess } from "../../backend/backend.ts";
import { isTuiEvent, parseEvent } from "../../model/events.ts";
import { liveState, type LiveRun } from "../../model/reducer.ts";
import { toPage } from "../../protocol/index.ts";
import type { LiveInfo } from "../../store/app.ts";
import { sampleProcess } from "../resources.ts";
import { RunView, runStatus } from "../views/dataset/view.ts";
import { dataPath, type Page } from "./page.ts";

export type Runs = ReturnType<typeof createRuns>;

export function createRuns(page: Page) {
  const { vfs, dock, backend, app } = page;
  // A run, from its events: followed in the store (store/app.ts), shown in its dataset's tab (or a
  // tab of its own), and in the header's activity indicator. Each process's run has its own
  // follower, so runs in the main terminal and in job tabs keep apart.
  /** The ids the page gives runs whose events carry none (QSMxT before protocol v1). */
  let liveRunIds = 0;
  /** The run started last (the title's progress), and the one each process started. */
  let lastRun: LiveInfo | undefined;

  /** A run ended: a toast, and the activity indicator's list. */
  function runEnded(info: LiveInfo): void {
    const s = liveState(info.run);
    const f = s.finished;
    if (!f) return;
    const panel = info.key;
    const name = s.bidsDir.replace(/^\/data\/?/, "") || "the dataset";
    const show = () => (dock.has(panel) ? dock.focus(panel) : page.views.viewResults(s.outputDir));
    const done = s.runs.filter((r) => runStatus(s, r) === "done").length;
    const unfinished = s.runs.filter((r) => runStatus(s, r) !== "done");
    if (f.ok) {
      toast(`QSM done for ${name}`, "info", { label: "View results", run: show });
      page.activity.finished(`QSM done: ${name}`, true, show);
    } else if (f.stopped) {
      const by = f.error === "Stopped by you" ? "Stopped by you" : "QSM stopped before it finished";
      toast(`${by}: ${name}${s.runs.length > 1 ? ` (${done} of ${s.runs.length} runs done)` : ""}`, "info", { label: "Re-run", run: () => page.views.rerunRuns(s, unfinished) });
      page.activity.finished(`Stopped: ${name}`, false, show);
    } else {
      toast(`QSM failed for ${name}${s.runs.length > 1 ? ` (${done} of ${s.runs.length} runs done)` : ""}`, "error", { label: "Details", run: show });
      page.activity.finished(`QSM failed: ${name}`, false, show);
    }
  }

  // What QSMxT says of each dataset's results folders: asked again when runs end or files change
  // (at most once a second); the lists that show it follow.
  let relistTimer: ReturnType<typeof setTimeout> | undefined;
  function relistSoon(): void {
    relistTimer ??= setTimeout(() => {
      relistTimer = undefined;
      for (const bids of app.lists.keys()) void app.relist(bids);
    }, 1000);
  }
  app.listsChanged.subscribe(() => {
    page.welcome.refresh();
    page.datasets.soon();
  });
  page.recogniser.onUpdate(() => relistSoon());

  // Every change to the runs (batched per frame): the activity indicator, Welcome, and each run's end.
  let welcomeTimer: ReturnType<typeof setTimeout> | undefined;
  app.all.subscribe((changes) => {
    page.activity.update();
    // Welcome's cards: when a run starts or ends (its statuses come with the lists, above).
    if (changes.some((c) => c.kind === "started" || c.kind === "finished")) welcomeTimer ??= setTimeout(() => {
      welcomeTimer = undefined;
      page.welcome.refresh();
    }, 500);
    if (changes.some((c) => c.kind === "finished" || c.kind === "started" || (c.kind === "event" && c.event.event === "run_done"))) relistSoon();
    for (const c of changes) {
      if (c.kind !== "finished") continue;
      const info = app.runs.get(c.runId);
      if (info) runEnded(info);
    }
  });

  /** A run's own tab (a run on no dataset): `run:<n>`. */
  function openRunTab(info: LiveInfo, controls: { showLog?(): void; stop?(): void }): void {
    const view = new RunView({ ...page.views.resultsHost(), ...controls }, page.views.viewModel(info.key));
    page.files.openView(info.key, `QSM run ${info.key.slice(4)}`, view, `qsmxt run · ${info.run.outputDir}`, dock.mainPosition(), false);
  }

  function runFollower(): { event(json: string): void; readonly emitted: boolean; ended(stopped: boolean): void; attach(log: string): void; readonly run: LiveRun | undefined } {
    let id: string | undefined;
    let emitted = false;
    let log: string | undefined;
    return {
      get emitted() { return emitted; },
      get run() { return id ? app.runs.get(id)?.run : undefined; },
      attach(tab: string): void {
        log = tab;
      },
      ended(stopped: boolean): void {
        // The process ended without the run's end (stopped, its tab closed, killed or crashed).
        const info = id ? app.runs.get(id) : undefined;
        if (!info || info.run.finished) return;
        app.end(info.run.id, stopped);
        page.recogniser.recheck(info.run.bidsDir);
        page.title.showProgressInTitle();
      },
      event(json: string): void {
        let raw: unknown;
        try {
          raw = JSON.parse(json);
        } catch {
          return;
        }
        // The TUI's events (told by their tag, never by their text).
        if (isTuiEvent(raw)) return page.tui.followTui(json);
        emitted = true;
        // Data paths (protocol v1) as the page's; page paths (`/data/…`) as they are.
        const event = parseEvent(raw as Record<string, unknown>, (p) => (p.startsWith("/") ? p : toPage(p)));
        if (!event) return;
        if (event.event === "run_started") {
          // Its log: its job's tab, else the terminal.
          const logTab = log ?? "terminal";
          const showLog = () => (page.jobs.has(logTab) ? page.jobs.reveal(logTab) : dock.has(logTab) ? dock.focus(logTab) : toast("Its log has been closed.", "info"));
          const stop = logTab.startsWith("job:") ? () => page.jobs.stop(logTab) : undefined;
          const controls = { showLog, ...(stop ? { stop } : {}) };
          id = event.run_id ?? `page-${++liveRunIds}`;
          const bids = event.bids_dir;
          // A dataset's run: followed inside its Dataset tab (opened if need be), which keeps its
          // Overview. A run on no dataset: a tab of its own.
          const info = lastRun = app.start(id, event, !!bids, logTab, controls);
          if (bids) page.views.viewDataset(bids);
          else openRunTab(info, controls);
          if (dock.has(info.key)) dock.focus(info.key);
          // A run on no dataset: its log (a dock tab) below its own tab. A dataset's is in its Log tab.
          if (!bids && dock.has(info.key)) dock.logBelow(logTab, info.key);
          page.activity.update();
          return;
        }
        if (!id) return;
        app.dispatch(id, event);
        if (event.event === "run_finished") page.recogniser.recheck(app.runs.get(id)?.run.bidsDir ?? "");
      },
    };
  }

  /** After a process ends: the explorer, and the NIfTI files it wrote when no run tab shows them. */
  // What the page knows of runs going: the folders of the runs it follows, for every list's status.

  /** Each run process's own run (its follower's), for its memory samples and peak. */
  const processRuns = new WeakMap<QsmxtProcess, LiveRun>();

  function afterExit(process: QsmxtProcess, emitted: boolean): void {
    void page.files.explorer.refresh();
    // A linked folder gets the results now, not after the usual wait.
    void page.storage.linked.flush();
    page.datasets.soon();
    // A run in one process: what it took, beside its estimate (kept for calibrating the estimate).
    const own = processRuns.get(process);
    if (emitted && own && own.finished) {
      const split = own.peaks && Object.keys(own.peaks).length > 0;
      if (!split) app.peak(own.id, process.memoryBytes);
      const record = ((window as unknown as { qsmxtPeaks?: unknown[] }).qsmxtPeaks ??= []);
      record.push({ runs: own.runs, estimate: own.memory, peak: process.memoryBytes });
    }
    if (emitted) return;
    const outputs = newNifti(process.started);
    if (!outputs.length) return;
    for (const path of outputs) {
      const rel = dataPath(path);
      if (rel?.includes("/")) page.files.explorer.expand(rel.split("/").slice(0, -1).join("/"));
    }
    void page.files.explorer.refresh();
    const show = outputs.filter((p) => !/_mask|mask\.nii/.test(p)).slice(-1)[0] ?? outputs[outputs.length - 1];
    toast(`${outputs.length} NIfTI file${outputs.length === 1 ? "" : "s"} written`, "info", { label: `Open ${show.split("/").pop()}`, run: () => page.files.openFile(show) });
  }

  /** A qsmxt process on the page's file system. */
  function startProcess(args: string[], cwd: string, output: (fd: number, data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess {
    if (!page.module) throw new Error("QSMxT is still loading");
    // A run's memory over time, kept beside its outputs (resources.ts): its runs are those it
    // names (--include, as a split run's workers do), else those it starts.
    let runs: string[] = [];
    const at = args.indexOf("--include");
    if (args[0] === "run" && at >= 0) runs = args.slice(at + 1, args.findIndex((a, i) => i > at && a.startsWith("--")) >>> 0);
    // This process's run (its follower's, from its run_started): its samples and peak are its own,
    // whatever other runs start meanwhile.
    let mine: LiveRun | undefined;
    const followed = (json: string) => {
      const started = json.includes('"run_started"');
      if (!runs.length && started) {
        try {
          runs = (JSON.parse(json) as { runs?: string[] }).runs ?? [];
        } catch {}
      }
      event(json);
      if (started && !mine) {
        mine = lastRun?.run;
        if (mine) processRuns.set(process, mine);
      }
    };
    const process = backend.spawn({ args, env: { ...page.checks.environment(), PWD: cwd }, cwd, event: followed, output, size, pty: true });
    if (args[0] === "run" && !(args.includes("--dry") || args.includes("--dry-run"))) {
      sampleProcess(vfs, () => process.memoryBytes, process.exited, () => (mine ? liveState(mine) : undefined), () => runs);
      // What the run reads stays in memory while it goes (vfs.ts hold).
      const release = vfs.hold();
      void process.exited.then(release);
    }
    return process;
  }

  function newNifti(since: number): string[] {
    const found: string[] = [];
    for (const [path, node] of vfs.walk("/data")) if (node.mtime >= since && /\.nii(\.gz)?$/i.test(path)) found.push(path);
    return found;
  }
  return {
    runFollower, afterExit, startProcess,
    /** The run started last (the title's progress). */
    get lastRun(): LiveInfo | undefined { return lastRun; },
  };
}
