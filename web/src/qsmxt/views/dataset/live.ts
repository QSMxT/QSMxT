/** The Dataset tab following its model: a run's events, a run started on it, its folders read again. */
import { runStatus } from "../../../model/types.ts";
import type { Change } from "../../../store/app.ts";
import type { RunView } from "./view.ts";
import { gridColumn, outputOf } from "./modes.ts";

/**
 * What changed in the model since the last frame (store.ts batches them): a run started on it,
 * its events, its end, its folders read again. The state is already the new one; this follows
 * the run (each step's newest image, a pill's awaited output) and draws once.
 */
export function apply(v: RunView, changes: Change[]): void {
  let ended = false;
  let reloaded = false;
  let started = false;
  let runsEnded = false;
  let stepsMoved = false;
  for (const c of changes) {
    if (c.kind === "started") started = true;
    else if (c.kind === "finished") ended = true;
    else if (c.kind === "reloaded") reloaded = true;
    else {
      const e = c.event;
      if (e.event === "step_finished") v.stepFinished(e.run, e.step, e.output_dir);
      if (e.event === "run_done" || e.event === "run_finished") runsEnded = true;
      if (e.event === "run_done" || e.event === "step_finished") stepsMoved = true;
    }
  }
  const s = v.state;
  if (started) v.attached();
  // The selector's marks follow each run's state (queued → running → done).
  const statuses = s.runs.map((r) => runStatus(s, r)).join();
  if (statuses !== v.pickerStatuses || ended) {
    v.pickerStatuses = statuses;
    v.renderHead();
  } else if (changes.some((c) => c.kind === "event" && c.event.event === "run_memory")) v.renderHead();
  // Pipeline and Methods: QSMxT rewrites the graph and methods text as runs finish (read again
  // once the new files have arrived).
  if (runsEnded && v.tab === "pipeline") {
    clearTimeout(v.tabTimer);
    v.tabTimer = setTimeout(() => { if (v.tab === "pipeline") v.showTab(v.tab); }, 1000);
  }
  if (ended) {
    // A run's own tab: it lands on its χ map. A dataset's: its runs going are fewer.
    if (!s.sources || !s.saved) v.finish();
    else {
      v.applyRunsFilter();
      v.renderHead();
      v.renderShowing();
    }
  }
  if (reloaded) return v.reloaded();
  // Tiles on each run's furthest output: a step done moves them on.
  if (stepsMoved && v.mode === "grid" && v.grid?.choice.columns[0]?.furthest) v.grid.rebuildTiles();
  v.renderSteps();
  // The Data view's table: each run's status as it goes.
  if (!s.saved || v.liveParts.size) v.renderTable();
  v.renderProcessing(true);
  if (stepsMoved && v.tab === "overview" && v.overviewTimer === undefined) {
    v.overviewTimer = setTimeout(() => {
      v.overviewTimer = undefined;
      if (v.tab === "overview") v.renderOverview();
    }, 1500);
  }
}

/**
 * A run started on this dataset: its reconstruction (or a sweep's, each) followed here, live,
 * beside the others, on Processing, its runs alone until Show all.
 */
export function attached(v: RunView): void {
  const newest = v.model.going().pop();
  if (!newest) return;
  // A new run: its reconstruction shows the runs in it, whatever Show all was clicked before.
  // Its tiles on each run's furthest output of it (gridColumn's default), as its steps finish.
  for (const part of newest.run.parts) {
    v.showAllRuns.delete(part.outputDir);
    v.ui.picks.delete(part.outputDir);
  }
  v.following = true;
  v.followBox.checked = true;
  v.setActive(newest.run.parts[0].outputDir);
  v.applyGridColumn();
  v.renderTable();
  v.switchTableTab?.("processing");
  v.applyRunsFilter();
  v.renderHead();
  v.renderSteps();
  if (v.tab === "overview") v.renderOverview();
}

/** The dataset's folders were read again (a run ended, folders came or went): drawn again. */
export function reloaded(v: RunView): void {
  const s = v.state;
  // A reconstruction renamed or deleted: the active one and the compare set keep what is left.
  if (v.activeSource && !v.liveParts.has(v.activeSource) && !s.sources?.some((x) => x.deriv === v.activeSource)) v.activeSource = s.sources?.length ? s.outputDir : undefined;
  const kept = v.comparing.filter((d) => s.sources?.some((x) => x.deriv === d));
  if (kept.length !== v.comparing.length) {
    v.comparing = kept;
    v.compareChanged();
  }
  v.inputs.clear();
  // An image shown that is gone (its reconstruction deleted): never kept as the base or the
  // details' subject; a run's viewer goes to what the Showing list shows of it.
  const there = (o: { path: string; run: string } | undefined) => !o || s.outputs.some((x) => x.path === o.path) || v.inputsOf(o.run).some((x) => x.path === o.path);
  const stale = !there(v.base) || !there(v.selectedOutput);
  if (stale) {
    v.base = v.selectedOutput = undefined;
    v.masks = v.masks.filter((m) => there(m));
  }
  v.applyRunsFilter();
  v.renderTable();
  v.renderSteps();
  v.renderHead();
  v.renderShowing();
  if (v.tab === "overview") v.renderOverview();
  if (v.tab === "pipeline") v.renderPipeline();
  if (v.mode === "grid" && v.tab === "images" && v.topView === "images") v.showGrid();
  else {
    // Shown later (from Overview, or ← All runs): the grid on the Showing list's output now, not a deleted one's.
    v.applyGridColumn();
    if (v.mode !== "grid" && stale && v.selected) {
      const o = outputOf(v, v.selected, gridColumn(v));
      if (o) v.show(o);
    }
  }
}
