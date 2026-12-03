/**
 * A Dataset tab's UI state, kept in the store by its key so it outlives the tab's view: the tab
 * shown, the top panel's view, the table's tab, the active reconstruction, the compare set, the
 * runs table's selection, ticks, filters and sort. A view made again reads it back.
 */
import { Selection } from "../qsmxt/selection.ts";

/** The runs table's own state (datasetview.ts). */
export interface TableUi {
  picked: Selection;
  ticked: Set<string>;
  columnFilters: Map<string, string>;
  shownColumns: Map<string, boolean>;
  sort: { column: string; up: boolean };
  filter: string;
}

export function tableUi(): TableUi {
  return { picked: new Selection(), ticked: new Set(), columnFilters: new Map(), shownColumns: new Map(), sort: { column: "Subject", up: true }, filter: "" };
}

export type DatasetTab = "overview" | "images" | "pipeline";

export interface DatasetUiState {
  /** Undefined until the view first chooses. */
  tab?: DatasetTab;
  topView: "images" | "analysis";
  tableTab?: "metadata" | "processing";
  /** The reconstruction shown (its folder; "" the inputs). */
  activeSource?: string;
  /** Reconstructions compared (two or more ⇄). */
  comparing: string[];
  diffColumn: boolean;
  /** Reconstructions whose runs were asked to be shown all (Show all). */
  showAllRuns: Set<string>;
  table: TableUi;
  /** The echo chosen in each per-echo output group. */
  echoes: Map<string, number>;
}

export function datasetUi(): DatasetUiState {
  return { topView: "images", comparing: [], diffColumn: false, showAllRuns: new Set(), table: tableUi(), echoes: new Map() };
}
