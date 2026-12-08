/** What a Dataset tab needs: its model in the store, and the page's services (main.ts). */
import type { NativeSlice } from "../../native.ts";
import type { Plane } from "../../nifti.ts";
import type { Vfs } from "../../vfs.ts";
import { type CustomMaskHost } from "../../custommasks.ts";
import { type RunState } from "../../../model/types.ts";
import type { Change, LiveInfo } from "../../../store/app.ts";
import { type Offers, type PipelineDetail, type PipelineRef, type ResultsList, type SettingDiff , type PipelineSummary } from "../../../protocol/index.ts";
import { type Call } from "../../../backend/api.ts";
import type { Feed } from "../../../store/store.ts";
import type { DatasetUiState } from "../../../store/ui.ts";

/** What a Dataset tab (or a run's own tab) draws: its state in the store, and its feed of changes. */
export interface ViewModel {
  /** Its key in the store (its tab's id). */
  readonly key: string;
  state(): RunState;
  /** The runs going on it now, laid over it (a dataset's). */
  going(): LiveInfo[];
  readonly feed: Feed<Change>;
  /** Its UI state, kept in the store: it outlives the view. */
  readonly ui: DatasetUiState;
}


export interface RunViewHost {
  vfs: Vfs;
  /** Opens a file: text in the editor, or (`"view"`) rendered. */
  openFile(path: string, mode?: "view"): void;
  download(dir: string): void;
  /** Downloads one run's outputs and records (of several). */
  downloadRun?(state: RunState, run: string): void;
  /** Edits the run's mask in the TUI (its configuration loaded) with the Mask preview on the run. */
  tuneMask?(state: RunState, run: string): void;
  /** Opens the TUI on a Reconstruction section (by its name in the TUI's sidebar). */
  tuiSection?(section: string, bids?: string): void;
  /** A short note for the user. */
  note?(text: string): void;
  /** Runs `runs` of these results again, with the same settings, a process per run. */
  rerun?(state: RunState, runs: string[]): void;
  /** What the custom masks' list needs (custommasks.ts). */
  masks?: CustomMaskHost;
  /** Shows a folder in the Files list. */
  reveal?(path: string): void;
  /** The dataset's runs (`qsmxt validate`), for the Table tab. */
  report?(bids: string): import("../../recognise.ts").ValidateReport | undefined;
  /** A tile's slice cut elsewhere (qsmxt web): the grid reads no volumes. */
  slice?(path: string, plane: Plane, fraction: number, mask?: string, outline?: boolean): Promise<NativeSlice>;
  /** Saves bytes as a file (the Analysis tab's exports); refused when downloads are off. */
  save?(bytes: Uint8Array, name: string, type: string): void;
  /** Shows the run's log (its job's tab, or the terminal), while it is followed. */
  /** Run pipeline… on runs `runs` of dataset `bids` (the table's ticked rows), its menu at `anchor`. */
  runOn?(bids: string, runs: string[], anchor: HTMLElement): void;
  /** `pipelines.show` (the Pipeline tab: the one in front first, `urgent`). */
  show?(pipeline: PipelineRef, dataset: string | undefined, run: string | undefined, urgent?: boolean): Promise<PipelineDetail>;
  /** `pipelines.diff`: the settings `b` changes from `a` (a reconstruction's against the pipeline it was run with). */
  diff?(a: PipelineRef, b: PipelineRef, dataset?: string): Promise<SettingDiff[]>;
  /** `pipelines.list` on dataset `bids`: the pipelines' ids and display names. */
  pipelines?(bids: string): Promise<PipelineSummary[]>;
  /** A protocol v1 request (renaming a reconstruction). */
  call?: Call;
  /** What QSMxT says of the dataset's results folders (`results.list`), as last asked. */
  results?(bids: string): ResultsList | undefined;
  /** A note with an action ("Re-run compare"). */
  noteAction?(text: string, label: string, run: () => void): void;
  /**
   * `compose.offers`: what can run on these results sets (their slugs) of dataset `bids`, or on
   * a run's inputs alone (no sets), worked out on the first of `runs` when given.
   */
  offers?(bids: string, sets: string[], runs?: string[]): Promise<Offers>;
  /** Runs a qsmxt command line in a job tab; its exit code. */
  command?(line: string): Promise<number | undefined>;
  /** Deletes a results folder (a reconstruction), asking first. */
  deleteData?(path: string): void;
  /** The dataset's view made again (its reconstructions changed). */
  refresh?(bids: string): void;
  /** The TUI on dataset `bids`, its run filter on `runs`. */
  tuiOn?(bids: string, runs: string[]): void;
  /** Deletes run `run`'s results in `deriv`, asking first. */
  deleteRunResults?(deriv: string, run: string): Promise<void>;
  /** The dataset's dicompare report card (the Overview). */
  dicompare?(bids: string): HTMLElement;
  /** Whether files may be written (the server's policy): the README tab's Edit. */
  canWrite?: boolean;
  /** A run's own tab: stops the run (its job), asked first. */
  stop?(): void;
  /** A run's own tab: shows the run's log (its job's tab, or the terminal). */
  showLog?(): void;
  /** The logs of the commands on a dataset (its Log tab), and a listener told when they change. */
  logs?: {
    of(bids: string): import("../../jobs.ts").RunLog[];
    subscribe(listener: (bids: string) => void): () => void;
  };
  /** View dataset on run `run`'s inputs. */
  viewInputs?(bids: string, run: string): void;
  /** A file in a panel of its own, even one of a dataset's (the sidebar's ↗). */
  openOwnTab?(path: string): void;
  /** The view is made: the page's views of this dataset that live outside it (its TUI) go in. */
  attachExtras?(view: import("./view.ts").RunView): void;
  /** The view is going. */
  detachExtras?(view: import("./view.ts").RunView): void;
}
