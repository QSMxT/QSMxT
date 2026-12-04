/** What the Data tab's top panel shows (every run's tiles, one run's viewer, several side by side), from the table's selection. */
import { viewMode } from "../../selection.ts";
import { runLabel } from "../../runhead.ts";
import { QcGrid } from "../../qcgrid.ts";
import { chiMap, runStatus, type Output } from "../../../model/types.ts";
import { echoOf, nearestEcho } from "../../../model/bids.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import { NIFTI, SHOWN } from "./shared.ts";

/** Every run's tile (qcgrid.ts); a click opens that run here. */
export function showGrid(v: RunView): void {
  v.leaveAnalysis();
  v.renderTable();
  const sig = `${v.state.runs.join()}|${v.state.outputs.length}|${!!v.state.finished}|${!!v.table}`;
  if (!v.grid || sig !== v.gridSig) {
    const was = v.grid?.choice.columns[0];
    const furthest = was?.furthest ? was.source ?? "" : undefined;
    v.grid?.dispose();
    v.grid = new QcGrid({
      vfs: v.host.vfs, open: (run) => v.openRuns(v.table ? v.table.openOn(run) : [run]), slice: v.host.slice, sidebar: true, extraOutputs: (run) => v.inputsOf(run),
      sourceName: (deriv) => v.state.sources?.find((x) => x.deriv === deriv)?.name,
      runs: () => v.gridRuns(),
      hover: (run) => v.table?.highlight(run),
      context: (run, anchor, at) => v.runContext(run, anchor, at),
      status: (run) => runStatus(v.activeState(), run),
      furthest: (run, source) => v.furthestOf(run, source),
      ...(v.table ? {
        select: (run: string, mode: "only" | "toggle" | "range") => v.table?.choose(run, mode),
        selectMany: (runs: string[], add: boolean) => v.table?.selectMany(runs, add),
      } : {}),
    }, v.state);
    // Made again (other runs or outputs): still on each run's furthest output, when it was.
    if (furthest !== undefined) v.grid.setFurthest(furthest);
    v.gridSig = sig;
    v.gridArea.replaceChildren(v.grid.element);
    v.grid.markSelected(v.tableChosen);
  }
  v.mode = "grid";
  v.viewSig = "";
  v.leaveCompare();
  v.gridPane.dataset.mode = "grid";
  // Every row's tiles: none chosen (← All runs, Esc, Clear).
  v.syncGrid();
  v.gridArea.hidden = false;
  v.mainEl.hidden = true;
  v.detailBack.hidden = true;
  v.body.hidden = false;
  v.renderSteps();
  if (v.tab !== "images") v.showTab("images");
  v.renderHead();
}

/** One run's images and steps, from the grid (or a link to that run). */
export function openDetail(v: RunView, run?: string): void {
  v.leaveAnalysis();
  v.mode = "detail";
  const fromGrid = !v.gridArea.hidden;
  // One run: its viewer alone (several runs' panes, if shown, go).
  v.leaveCompare();
  v.gridPane.dataset.mode = "single";
  v.gridArea.hidden = true;
  v.mainEl.hidden = false;
  v.detailBack.hidden = v.state.runs.length < 2;
  v.body.hidden = false;
  if (v.tab !== "images") v.showTab("images");
  if (run && run !== v.selected) v.select(run);
  // The table's row: this run's alone.
  const shown = run ?? v.selected;
  v.viewSig = shown ?? "";
  if (v.table && shown && (v.tableChosen.length !== 1 || v.tableChosen[0] !== shown)) v.table.choose(shown, "only", true);
  // From the grid: what its tiles showed, of this run.
  const col = fromGrid ? v.grid?.choice.columns[0] : undefined;
  const target = run ?? v.selected;
  if (col?.furthest && target && !v.picking) {
    const o = v.furthestOf(target, col.source);
    if (o) v.show(o);
  } else if (col?.label && target && !v.picking) {
    const o = nearestEcho([...v.inputsOf(target), ...v.state.outputs].filter((x) => x.run === target && x.label === col.label && NIFTI.test(x.path) && (x.input || !col.source || v.srcOf(x) === col.source)), col.echo);
    if (o) v.show(o);
  }
  v.renderHead();
  v.renderSteps();
  v.shown();
}

/**
 * Runs `runs` (several rows chosen in the table) side by side above it: each a viewer of the
 * same output (`like`, else what the grid showed, else χ), crosshairs linked, one window.
 */
export function showRuns(v: RunView, runs: string[], like?: Output): void {
  v.leaveAnalysis();
  const fromGrid = !v.gridArea.hidden;
  const col = fromGrid ? v.grid?.choice.columns[0] : undefined;
  const fromCol = (run: string) => col?.label ? nearestEcho([...v.inputsOf(run), ...v.state.outputs].filter((x) => x.run === run && x.label === col.label && NIFTI.test(x.path) && (x.input || !col.source || v.srcOf(x) === col.source)), col.echo) : undefined;
  const ref = like ?? fromCol(runs[0]) ?? v.base ?? chiMap(v.activeState(), runs[0]);
  const outputs = runs.map((r) => (ref && r !== ref.run ? v.sameIn(r, ref) : ref?.run === r ? ref : undefined) ?? fromCol(r) ?? chiMap(v.activeState(), r)).filter((o): o is Output => !!o);
  v.mode = "detail";
  v.viewSig = runs.join();
  v.gridPane.dataset.mode = "multi";
  v.gridArea.hidden = true;
  v.mainEl.hidden = false;
  v.detailBack.hidden = false;
  if (v.tab !== "images") v.showTab("images");
  v.selected = runs[0];
  if (outputs[0]) {
    v.base = outputs[0];
    v.selectedOutput = outputs[0];
  }
  v.compared = outputs;
  if (outputs.length >= 2) v.showCompared();
  else if (outputs[0]) v.show(outputs[0]);
  v.captionText.textContent = `${outputs.length} of ${runs.length} runs side by side${outputs.length < runs.length ? " (the others have no such output)" : ""} · Esc: every run's tiles`;
  v.renderHead();
  v.renderSteps();
}

/**
 * Shows run `run`, with the same kind of output as before (the same step and name, and echo),
 * and the same masks over it, so runs can be flicked through to compare.
 */
export function select(v: RunView, run: string): void {
  if (run === v.selected) return;
  const base = v.sameIn(run, v.base);
  const masks = v.masks.map((m) => v.sameIn(run, m)).filter((m): m is Output => !!m);
  v.selected = run;
  // The table follows (its row alone), while one run is shown above it.
  if (v.table && v.mode === "detail" && (v.tableChosen.length !== 1 || v.tableChosen[0] !== run)) {
    v.viewSig = run;
    v.table.choose(run, "only", true);
  }
  v.following = false;
  v.followBox.checked = false;
  v.leaveCompare();
  v.base = base;
  v.masks = masks;
  const shown = base ?? chiMap(v.state, run) ?? [...v.state.outputs].reverse().find((o) => o.run === run && NIFTI.test(o.path) && SHOWN.has(o.kind));
  // A Processing pill chose the run: the pill says what shows (pillPick), nothing here.
  if (v.picking) {}
  else if (shown) v.show(shown);
  else {
    // Nothing of this run yet: the viewer shows nothing rather than another run's image.
    v.base = v.selectedOutput = undefined;
    v.masks = [];
    v.maskLayers = [];
    v.maskControl.element.hidden = true;
    v.viewer.set([]);
    // Waiting to start: only a run of the run going that has not started yet.
    const waiting = v.liveRunKeys.has(run) && runStatus(v.activeState(), run) === "queued";
    v.captionText.textContent = `${runLabel(run)}: ${waiting ? "waiting to start" : "nothing to show for this run"}.`;
    v.viewer.element.hidden = true;
    v.stageNote.hidden = false;
    v.stageNote.replaceChildren(el("span", "", waiting ? "Waiting to start." : "Nothing to show for this run: choose an output in the sidebar."));
  }
  v.renderHead();
  if (v.tab === "pipeline") v.showTab("pipeline");
  v.renderSteps();
}

/** [ and ]: the previous or next run of those the table shows (its row chosen). */
export function stepRun(v: RunView, delta: number): void {
  const runs = v.tableRuns ?? v.state.runs;
  if (!runs.length) return;
  const at = runs.indexOf(v.selected ?? "");
  const next = runs[(at + delta + runs.length) % runs.length];
  // Selected; a run open, the next one opens in its place.
  if (v.table) v.table.choose(next, "only");
  if (v.mode === "detail") v.openDetail(next);
  else if (!v.table) v.select(next);
}

/**
 * The table's selection (the one truth): one run, its viewer above; several, theirs side by side;
 * none, every row's tiles. Comparing reconstructions: their runs × reconstructions. In Analysis:
 * the statistics focus on them.
 */
export function applySelection(v: RunView, runs: string[]): void {
  v.grid?.markSelected(runs);
  v.renderProcessing(true);
  v.analysis?.setScope(v.scope());
  if (v.topView === "analysis") return;
  if (v.comparing.length >= 2) return v.showCompareImages();
}

/** Opens runs (a double-click, Enter, the menu's Open): one run's viewer, or several side by side. */
export function openRuns(v: RunView, runs: string[]): void {
  const mode = viewMode(runs);
  if (mode === "single") return v.openDetail(runs[0]);
  if (mode === "multi") return v.showRuns(runs);
}

/** Back from comparing: what the selection shows. */
export function applySelectionAfterCompare(v: RunView): void {
  v.viewSig = "";
  v.showGrid();
}

/**
 * The runs the table (and so the grid and Processing) shows: a run going, its runs; a
 * reconstruction active, the runs it has results for ("2 of 4 runs have results · Show all");
 * the inputs, every run.
 */
export function applyRunsFilter(v: RunView): void {
  const table = v.table;
  if (!table) return;
  const s = v.state;
  const only = (runs: string[]) => `Showing the ${runs.length} run${runs.length === 1 ? "" : "s"} in this run`;
  // A run's own tab (no dataset's sections): the runs going.
  if (!s.sources) {
    const runs = [...v.liveRunKeys];
    return table.restrictTo(runs.length && runs.length < s.runs.length ? runs : undefined, only(runs));
  }
  // The inputs: every run, always.
  const deriv = v.activeSource;
  if (!deriv || v.showAllRuns.has(deriv)) return table.restrictTo(undefined);
  const part = v.activeState();
  // The reconstruction a run is writing (followed here, or QSMxT's status says so): the runs in
  // that run alone, never the others' old results or empty squares.
  const live = new Set(part.running ?? []);
  for (const info of v.model.going()) if (info.run.parts.some((x) => x.outputDir === deriv)) for (const r of info.run.runs) live.add(r);
  const cleared = () => v.showAllRuns.add(deriv);
  const inRun = s.runs.filter((r) => live.has(r));
  if (inRun.length) return table.restrictTo(inRun.length < s.runs.length ? inRun : undefined, only(inRun), cleared);
  // Else the runs it has an image for ("2 of 4 runs have results"): no "not computed" squares.
  const have = s.runs.filter((r) => part.outputs.some((o) => o.run === r));
  if (!have.length || have.length === s.runs.length) return table.restrictTo(undefined);
  table.restrictTo(have, `${have.length} of ${s.runs.length} runs have results`, cleared);
}

/** The tiles (every filtered row's, in the table's order), their marks and the Clear pill. */
export function syncGrid(v: RunView): void {
  v.grid?.rebuildTiles();
  v.grid?.markSelected(v.tableChosen);
}

/** The Data tab on a reconstruction ("": the inputs). */
export function viewSource(v: RunView, deriv: string, toTab = true): void {
  if (toTab && v.tab !== "images") v.showTab("images");
  if (v.mode !== "grid" && !v.viewSig.startsWith("cmp:") && v.topView === "images" && !v.tableChosen.length) v.showGrid();
  v.showSource(deriv);
  v.renderShowing();
}

/** Opens the section of results folder `deriv` (View results), on its χ map. */
export function showSource(v: RunView, deriv: string): void {
  if (deriv !== "" && !v.state.sources?.some((x) => x.deriv === deriv)) return;
  v.setActive(deriv);
  if (deriv === "") {
    // The inputs: the last echo's magnitude on every tile (or the viewer).
    const run = v.selected ?? v.state.runs[0];
    const magnitude = run ? v.inputsOf(run).filter((o) => o.label === "Magnitude (input)").pop() : undefined;
    if (v.mode === "grid" && v.grid && magnitude) v.grid.setOutput(magnitude.label, echoOf(magnitude.path), "");
    else if (magnitude) v.show(magnitude);
    v.renderSteps();
    return;
  }
  // A reconstruction: each tile on its run's output furthest along the pipeline (χ once computed);
  // one run shown, its own.
  const furthest = v.selected ? v.furthestOf(v.selected, deriv) : undefined;
  if (v.mode === "grid" && v.grid) v.grid.setFurthest(deriv);
  else if (furthest) v.show(furthest);
  v.renderSteps();
}
