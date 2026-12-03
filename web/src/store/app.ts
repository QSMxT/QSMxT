/**
 * The page's state: the runs going (by run id), each dataset's model (its results on disk with its
 * runs over it), and each Dataset tab's UI state, which outlives the tab. Run followers dispatch
 * events here; views subscribe to their model's feed and draw from `state(key)`.
 *
 * Keys: a dataset's model is `dataset:<bids>` (its tab's id); a run on no dataset is `run:<n>`.
 */
import { datasetState, type DatasetModel } from "../model/dataset.ts";
import type { RunEvent, RunStarted } from "../model/events.ts";
import { endRun, liveState, recordPeak, reduceRun, startRun, type LiveRun, type ReduceCtx } from "../model/reducer.ts";
import type { RunState } from "../model/types.ts";
import { Feed } from "./store.ts";
import { datasetUi, type DatasetUiState } from "./ui.ts";

export interface LiveControls {
  /** Shows the run's log (its job's tab, or the terminal). */
  showLog?(): void;
  /** Stops the run (its job). */
  stop?(): void;
}

export interface LiveInfo {
  run: LiveRun;
  /** The model it is shown in (its tab's id). */
  key: string;
  /** Its log's tab. */
  logTab: string;
  controls: LiveControls;
}

export type Change =
  | { kind: "started"; runId: string }
  | { kind: "event"; runId: string; event: RunEvent }
  | { kind: "finished"; runId: string }
  | { kind: "reloaded"; derivs?: string[] };

export interface DiskSource {
  /** A dataset's results on disk (`running`: whether a folder is written by a run going). */
  dataset(bids: string, running: (deriv: string) => boolean): RunState;
  /** One results folder on disk, undefined when it holds none. */
  folder(deriv: string): RunState | undefined;
}

/** How long after a run's end its folders are read back (its last files arriving first). */
const RELOAD_MS = 1500;

export class AppStore {
  readonly runs = new Map<string, LiveInfo>();
  readonly datasets = new Map<string, DatasetModel>();
  readonly ui = new Map<string, DatasetUiState>();
  /** Every change, with its model's key (the activity indicator, Welcome, the title). */
  readonly all = new Feed<Change & { key: string }>();
  private readonly feeds = new Map<string, Feed<Change>>();
  private soloCount = 0;

  constructor(private readonly ctx: ReduceCtx, private readonly disk: DiskSource) {}

  static datasetKey(bids: string): string {
    return `dataset:${bids}`;
  }

  feed(key: string): Feed<Change> {
    let f = this.feeds.get(key);
    if (!f) this.feeds.set(key, (f = new Feed<Change>()));
    return f;
  }

  private emit(key: string, change: Change): void {
    this.feed(key).emit(change);
    this.all.emit({ ...change, key });
  }

  /** A Dataset tab's UI state (made on first use, kept for the session). */
  uiOf(key: string): DatasetUiState {
    let u = this.ui.get(key);
    if (!u) this.ui.set(key, (u = datasetUi()));
    return u;
  }

  /** Whether a run going now writes `deriv`. */
  writing(deriv: string): boolean {
    for (const info of this.runs.values()) if (!info.run.finished && info.run.parts.some((p) => p.outputDir === deriv)) return true;
    return false;
  }

  /** The runs going now (not finished), oldest first. */
  going(): LiveInfo[] {
    return [...this.runs.values()].filter((i) => !i.run.finished);
  }

  /** The dataset's model, read from disk the first time. */
  dataset(bids: string): DatasetModel {
    let m = this.datasets.get(bids);
    if (!m) {
      m = { bids, saved: this.disk.dataset(bids, (d) => this.writing(d)), live: [], version: 0 };
      this.datasets.set(bids, m);
    }
    return m;
  }

  /** The dataset read again from disk (its folders changed); its runs going stay over it. */
  refresh(bids: string): void {
    const m = this.datasets.get(bids);
    if (!m) return;
    m.saved = this.disk.dataset(bids, (d) => this.writing(d));
    m.version++;
    this.emit(AppStore.datasetKey(bids), { kind: "reloaded" });
  }

  /** What model `key` draws: a dataset's state, or a run's own. */
  state(key: string): RunState | undefined {
    if (key.startsWith("dataset:")) {
      const m = this.datasets.get(key.slice("dataset:".length));
      return m && datasetState(m, (id) => this.runs.get(id)?.run);
    }
    const info = [...this.runs.values()].find((i) => i.key === key);
    return info && liveState(info.run);
  }

  /** The runs going on model `key` (laid over a dataset), oldest first. */
  goingOn(key: string): LiveInfo[] {
    if (!key.startsWith("dataset:")) return [];
    const m = this.datasets.get(key.slice("dataset:".length));
    return (m?.live ?? []).map((id) => this.runs.get(id)).filter((i): i is LiveInfo => !!i && !i.run.finished);
  }

  /**
   * A run started (its `run_started`): followed in its dataset's model (`onDataset`), or in a model
   * of its own (a run on no dataset). Returns its key.
   */
  start(runId: string, start: RunStarted, onDataset: boolean, logTab: string, controls: LiveControls): LiveInfo {
    const run = startRun(runId, start, this.ctx);
    const key = onDataset ? AppStore.datasetKey(start.bids_dir) : `run:${++this.soloCount}`;
    const info: LiveInfo = { run, key, logTab, controls };
    this.runs.set(runId, info);
    if (onDataset) {
      const m = this.dataset(start.bids_dir);
      m.live.push(runId);
      m.version++;
    }
    this.emit(key, { kind: "started", runId });
    return info;
  }

  dispatch(runId: string, event: RunEvent): void {
    const info = this.runs.get(runId);
    if (!info) return;
    const was = !!info.run.finished;
    if (!reduceRun(info.run, event, this.ctx)) return;
    this.emit(info.key, { kind: "event", runId, event });
    if (!was && info.run.finished) this.finished(info);
  }

  /** The run's process ended without its end (`stopped`: by the user). */
  end(runId: string, stopped: boolean): void {
    const info = this.runs.get(runId);
    if (!info || !endRun(info.run, stopped)) return;
    this.emit(info.key, { kind: "event", runId, event: { event: "run_finished", time: info.run.finished!.seconds, ok: false, stopped: true, error: info.run.finished!.error } });
    this.finished(info);
  }

  /** What a process that ran every run of `runId` took. */
  peak(runId: string, bytes: number): void {
    const info = this.runs.get(runId);
    if (!info) return;
    recordPeak(info.run, bytes);
    this.emit(info.key, { kind: "event", runId, event: { event: "run_memory", time: 0, run: "", peak_bytes: bytes } });
  }

  private finished(info: LiveInfo): void {
    this.emit(info.key, { kind: "finished", runId: info.run.id });
    if (!info.key.startsWith("dataset:")) return;
    // Its folders read back from disk once its last files have arrived: its records, as any results'.
    setTimeout(() => this.settle(info), RELOAD_MS);
  }

  /** A dataset's run ended a moment ago: its folders read again, and it is taken off the model. */
  private settle(info: LiveInfo): void {
    const run = info.run;
    const m = this.datasets.get(run.bidsDir);
    this.runs.delete(run.id);
    if (!m) return;
    const f = run.finished;
    const why = f?.stopped ? (f.error === "Stopped by you" ? "Stopped by you" : "It stopped") : undefined;
    const derivs = run.parts.map((p) => p.outputDir);
    const sources = (m.saved.sources ??= []);
    for (const part of run.parts) {
      const deriv = part.outputDir;
      const fresh = this.disk.folder(deriv);
      if (!fresh) continue;
      // The run has ended: its unfinished runs are not running any more (whatever the files' times say).
      for (const r of fresh.running ?? []) (fresh.done ??= {})[r] = { ok: false, error: why ?? "It did not finish" };
      fresh.running = undefined;
      const src = sources.find((x) => x.deriv === deriv);
      const name = src?.name ?? part.variant ?? "QSMxT defaults";
      const state = { ...fresh, saved: true, variant: name };
      if (src) src.state = state;
      else sources.push({ deriv, name, state });
      for (const r of fresh.runs) if (!m.saved.runs.includes(r)) m.saved.runs.push(r);
    }
    m.live = m.live.filter((id) => id !== run.id);
    m.version++;
    this.emit(AppStore.datasetKey(run.bidsDir), { kind: "reloaded", derivs });
  }
}
