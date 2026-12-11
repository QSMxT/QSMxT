/**
 * A Dataset tab's UI state, kept in the store by its key so it outlives the tab's view: the tab
 * shown, the top panel's view, the table's tab, the active reconstruction, the compare set, the
 * runs table's selection, ticks, filters and sort. A view made again reads it back.
 */
import { Selection } from "../qsmxt/selection.ts";

/** The runs table's own state (datasetview.ts). */
export interface TableUi {
  picked: Selection;
  columnFilters: Map<string, string>;
  shownColumns: Map<string, boolean>;
  sort: { column: string; up: boolean };
  filter: string;
}

export function tableUi(): TableUi {
  return { picked: new Selection(), columnFilters: new Map(), shownColumns: new Map(), sort: { column: "Subject", up: true }, filter: "" };
}

/** The table panel's tabs: the acquisitions, each run's steps, a run's output. */
export type TableTab = "metadata" | "processing" | "log";

export type DatasetTab = "overview" | "images" | "pipeline" | "file" | "tui";

export interface DatasetUiState {
  /** Undefined until the view first chooses. */
  tab?: DatasetTab;
  /** The tab shown before a File or TUI view opened: back there when it closes. */
  tabBefore?: "overview" | "images" | "pipeline";
  /** A saved pipeline of the dataset's shown in its Pipeline view (the Pipelines sidebar), in place of a reconstruction's. */
  savedPipeline?: { key: string; arg: string; name: string; actions?: (anchor: HTMLElement) => import("../qsmxt/runhead.ts").MenuEntry[] };
  topView: "images" | "analysis";
  tableTab?: TableTab;
  /** The run log the Log tab shows (its job's id); else the newest. */
  logId?: string;
  /** The reconstruction shown (its folder; "" the inputs). */
  activeSource?: string;
  /** Reconstructions compared (two or more ⇄). */
  comparing: string[];
  diffColumn: boolean;
  /** Reconstructions whose runs were asked to be shown all (Show all). */
  showAllRuns: Set<string>;
  table: TableUi;
  /**
   * The output chosen last in each source the Showing list offers ("" the inputs, else a results
   * folder): the grid, a run's viewer and All runs all show it while that source is shown (none: its
   * default, views/dataset/modes.ts gridColumn).
   */
  picks: Map<string, { label: string; echo?: number; coil?: number }>;
  /** The echo chosen in each per-echo output group. */
  echoes: Map<string, number>;
  /** The receive coil chosen in each per-coil output group (uncombined coils' images). */
  coils: Map<string, number>;
}

export function datasetUi(): DatasetUiState {
  return { topView: "images", comparing: [], diffColumn: false, showAllRuns: new Set(), table: tableUi(), echoes: new Map(), coils: new Map(), picks: new Map() };
}
