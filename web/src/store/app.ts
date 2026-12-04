/**
 * The page's state: the runs going (by run id), each dataset's model (its results on disk with its
 * runs over it), and each Dataset tab's UI state, which outlives the tab. Run followers dispatch
 * events here; views subscribe to their model's feed and draw from `state(key)`.
 *
 * Keys: a dataset's model is `dataset:<bids>` (its tab's id); a run on no dataset is `run:<n>`.
 */
import { datasetState, type DatasetModel } from "../model/dataset.ts";
import type { RunEvent, RunStarted } from "../model/events.ts";
import { endRun, liveState, recordPeak, reduceRun, startRun, type LiveRun } from "../model/reducer.ts";
import type { RunState } from "../model/types.ts";
import type { ResultsList } from "../protocol/index.ts";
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
  /** A dataset's results as QSMxT reports them (`results.list`, `results.get`), and the list. */
  dataset(bids: string): Promise<{ state: RunState; list?: ResultsList }>;
  /** One results folder's, undefined when it holds none. */
  folder(deriv: string, bids: string): Promise<RunState | undefined>;
  /** A dataset's results folders and their status alone (`results.list`). */
  list(bids: string): Promise<ResultsList | undefined>;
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

  constructor(private readonly disk: DiskSource) {}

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

  /** Each dataset's results folders and their status (`results.list`), as last asked. */
  readonly lists = new Map<string, ResultsList>();
  private readonly listing = new Map<string, Promise<ResultsList | undefined>>();

  /** The dataset's results folders, as last known (asked again in the background, `fresh`). */
  listOf(bids: string, fresh = false): ResultsList | undefined {
    if (fresh || !this.lists.has(bids)) void this.relist(bids);
    return this.lists.get(bids);
  }

  /** `results.list` again; its listeners (Welcome, the Datasets tab) told when it changed. */
  relist(bids: string): Promise<ResultsList | undefined> {
    const going = this.listing.get(bids);
    if (going) return going;
    const p = this.disk.list(bids).then((list) => {
      this.listing.delete(bids);
      const before = JSON.stringify(this.lists.get(bids) ?? null);
      if (list) this.lists.set(bids, list);
      else this.lists.delete(bids);
      if (JSON.stringify(list ?? null) !== before) this.listsChanged.emit({ bids });
      return list;
    }, () => {
      this.listing.delete(bids);
      return undefined;
    });
    this.listing.set(bids, p);
    return p;
  }

  /** A dataset's list of results folders changed. */
  readonly listsChanged = new Feed<{ bids: string }>();

  /** The dataset's model (empty until it has been read: `load`). */
  dataset(bids: string): DatasetModel {
    let m = this.datasets.get(bids);
    if (!m) {
      m = { bids, saved: { bidsDir: bids, outputDir: `${bids}/derivatives/qsmxt`, runs: [], steps: [], outputs: [], warnings: [], saved: true, sources: [] }, live: [], version: 0 };
      this.datasets.set(bids, m);
    }
    return m;
  }

  private readonly loading = new Map<string, Promise<void>>();

  /** The dataset's model, read from QSMxT (once; `refresh` reads it again). */
  async load(bids: string): Promise<DatasetModel> {
    const known = this.datasets.get(bids);
    if (known && this.loaded.has(bids)) return known;
    await this.refresh(bids);
    return this.dataset(bids);
  }

  /** Datasets read from QSMxT at least once. */
  readonly loaded = new Set<string>();

  /** The dataset read again (its folders changed); its runs going stay over it. */
  refresh(bids: string): Promise<void> {
    const going = this.loading.get(bids);
    if (going) return going;
    const p = this.disk.dataset(bids).then(({ state, list }) => {
      this.loading.delete(bids);
      const m = this.dataset(bids);
      m.saved = state;
      m.version++;
      this.loaded.add(bids);
      if (list) this.lists.set(bids, list);
      this.listsChanged.emit({ bids });
      this.emit(AppStore.datasetKey(bids), { kind: "reloaded" });
    }, (error) => {
      this.loading.delete(bids);
      console.warn("results of", bids, error);
    });
    this.loading.set(bids, p);
    return p;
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
    const run = startRun(runId, start);
    const key = onDataset ? AppStore.datasetKey(start.bids_dir) : `run:${++this.soloCount}`;
    const info: LiveInfo = { run, key, logTab, controls };
    this.runs.set(runId, info);
    if (onDataset) {
      if (!this.loaded.has(start.bids_dir)) void this.refresh(start.bids_dir);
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
    if (!reduceRun(info.run, event)) return;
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
  private async settle(info: LiveInfo): Promise<void> {
    const run = info.run;
    const m = this.datasets.get(run.bidsDir);
    this.runs.delete(run.id);
    if (!m) return;
    const f = run.finished;
    const why = f?.stopped ? (f.error === "Stopped by you" ? "Stopped by you" : "It stopped") : undefined;
    const derivs = run.parts.map((p) => p.outputDir);
    const sources = (m.saved.sources ??= []);
    const fresh = await Promise.all(run.parts.map((p) => this.disk.folder(p.outputDir, run.bidsDir).catch(() => undefined)));
    for (const [i, part] of run.parts.entries()) {
      const deriv = part.outputDir;
      const got = fresh[i];
      if (!got) continue;
      // The run has ended: its unfinished runs are not running any more (QSMxT's status may not
      // have caught up yet).
      for (const r of got.running ?? []) (got.done ??= {})[r] = { ok: false, error: why ?? "It did not finish" };
      got.running = undefined;
      const src = sources.find((x) => x.deriv === deriv);
      const name = src?.name ?? part.variant ?? "QSMxT defaults";
      const state = { ...got, saved: true, variant: name };
      if (src) src.state = state;
      else sources.push({ deriv, name, state });
      for (const r of got.runs) if (!m.saved.runs.includes(r)) m.saved.runs.push(r);
      if (got.groups) m.saved.groups = { ...m.saved.groups, ...got.groups };
    }
    m.live = m.live.filter((id) => id !== run.id);
    m.version++;
    void this.relist(run.bidsDir);
    this.emit(AppStore.datasetKey(run.bidsDir), { kind: "reloaded", derivs });
  }
}
