/** The Data tab's lower half: the runs table (Metadata) and each run's steps (Processing), with the splitter between it and the images. */
import { failuresOf, openFailures } from "./failures.ts";
import { DatasetView } from "../../datasetview.ts";
import { runResultsOf } from "../../recon.ts";
import { seconds } from "../../runtabs.ts";
import { groupKeys, groupMembers, runStatus, statusText } from "../../../model/types.ts";
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import type { RunLog } from "../../jobs.ts";
import type { TableTab } from "../../../store/ui.ts";
import { pillPick } from "../../../model/pick.ts";
import { isPhone } from "../../wiring/phone.ts";

/** The Data view: the grid above, the table below, a splitter between (dragged, remembered). */
export function buildData(v: RunView): void {
  // The table is docked to the bottom, as tall as its rows (at most 40%) until the splitter is
  // dragged (then that share, remembered); the grid takes the rest. Either can fold away.
  const KEY = "qsmxt-data-table";
  const FOLD_KEY = "qsmxt-data-table-folded";
  let share: number | undefined;
  let folded: "grid" | "table" | undefined;
  try {
    share = Number(localStorage.getItem(KEY)) || undefined;
    const kept = localStorage.getItem(FOLD_KEY);
    // On a phone the images have the room: the panel starts folded away (unless chosen before).
    folded = kept === null ? (isPhone() ? "table" : undefined) : kept === "table" ? "table" : undefined;
  } catch {
    folded = isPhone() ? "table" : undefined;
  }
  // The runs panel's tab on the sash (as the sidebar's on its edge): hides the panel, and shows it again.
  const edgeTab = el("button", "run-data-edge-tab");
  edgeTab.type = "button";
  const apply = () => {
    v.tablePane.style.height = share !== undefined && !folded ? `${share}%` : "";
    v.tablePane.style.maxHeight = share !== undefined || folded ? "none" : "";
    v.dataBox.classList.toggle("grid-closed", folded === "grid");
    v.dataBox.classList.toggle("table-closed", folded === "table");
    edgeTab.textContent = folded === "table" ? "▴" : "▾";
    edgeTab.title = folded === "table" ? "Show the runs panel" : "Hide the runs panel";
    edgeTab.setAttribute("aria-label", edgeTab.title);
    edgeTab.setAttribute("aria-expanded", String(folded !== "table"));
    try {
      if (share === undefined) localStorage.removeItem(KEY);
      else localStorage.setItem(KEY, String(share));
      localStorage.setItem(FOLD_KEY, folded === "table" ? "table" : "");
    } catch {}
  };
  edgeTab.addEventListener("pointerdown", (e) => e.stopPropagation());
  edgeTab.addEventListener("dblclick", (e) => e.stopPropagation());
  edgeTab.addEventListener("click", (e) => {
    e.stopPropagation();
    folded = folded === "table" ? undefined : "table";
    apply();
  });
  // A run starting (or Show log): the panel shows again (at the height it had).
  v.unfoldTable = () => {
    if (folded !== "table") return;
    folded = undefined;
    apply();
  };
  v.splitter.title = "Drag: resize the images and the runs panel · double-click: the panel as tall as its rows";
  v.splitter.append(edgeTab);
  v.splitter.addEventListener("dblclick", () => {
    share = undefined;
    folded = undefined;
    apply();
  });
  v.splitter.addEventListener("pointerdown", (e) => {
    if ((e.target as HTMLElement).closest("button")) return;
    e.preventDefault();
    v.splitter.setPointerCapture(e.pointerId);
    const box = v.dataBox.getBoundingClientRect();
    const move = (ev: PointerEvent) => {
      const below = ((box.bottom - ev.clientY) / box.height) * 100;
      folded = below < 5 ? "table" : below > 95 ? "grid" : undefined;
      share = Math.round(Math.min(95, Math.max(5, below)));
      apply();
    };
    const up = () => {
      v.splitter.removeEventListener("pointermove", move);
      v.splitter.removeEventListener("pointerup", up);
    };
    v.splitter.addEventListener("pointermove", move);
    v.splitter.addEventListener("pointerup", up);
  });
  // "/" in the runs panel (not typing): its search.
  v.tablePane.addEventListener("keydown", (e) => {
    if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey || v.tableTab !== "metadata") return;
    if ((e.target as HTMLElement).closest("input, textarea, select, [contenteditable]")) return;
    e.preventDefault();
    v.table?.openSearch();
  });
  v.detailBack.type = "button";
  v.detailBack.title = "Every run's tile (Esc)";
  v.detailBack.hidden = true;
  v.detailBack.addEventListener("click", () => v.showGrid());
  // A click between the tiles (not on one, nor a control): no run chosen, every run's tile.
  v.gridArea.addEventListener("click", (e) => {
    if (!v.tableChosen.length) return;
    if ((e.target as HTMLElement).closest(".qc-tile, button, input, select, label, .qc-controls, .qc-windows, .qc-colourbars")) return;
    v.table?.clearSelection();
  });
  v.analysisBox.hidden = true;
  v.viewSwitch.hidden = true;
  v.gridPane.append(v.viewSwitch, v.gridArea, v.mainEl, v.analysisBox);
  v.caption.prepend(v.detailBack);
  v.dataBox.append(v.gridPane, v.splitter, v.tablePane);
  v.gridBox.append(v.dataBox);
  apply();
}

/**
 * The Data view's table: every run's acquisition (datasetview.ts) and, from these results, its
 * status, time and peak memory. Its filters, sort and selection choose the tiles.
 */
export function renderTable(v: RunView): void {
  const report = v.report();
  const s = v.state;
  // Made once per dataset (its runs and report): what its columns show changes in place, the
  // rows refreshed (a run going) or the table drawn again (other results, another reconstruction).
  const sig = `${s.runs.join()}|${report ? s.bidsDir : ""}`;
  const content = s.saved && !v.liveParts.size ? `${s.steps.length}|${s.outputs.length}|${v.activeSource}|${v.model.going().length}` : "";
  if (sig === v.tableSig && v.table) {
    if (content !== v.tableContent) {
      v.tableContent = content;
      v.table.rerender();
    } else v.table.refresh();
    gateProcessing(v);
    return;
  }
  v.tableSig = sig;
  v.tableContent = content;
  // A dataset's table even with one run (its Metadata, Processing and Log as with many).
  if (!report || !s.runs.length || (!s.sources && s.runs.length < 2)) {
    v.table = undefined;
    v.tablePane.replaceChildren();
    v.dataBox.classList.add("no-table");
    return;
  }
  v.dataBox.classList.remove("no-table");
  const numbers = new Map<string, Record<string, number>>();
  const values = (run: string): Record<string, string> => {
    const s = v.state;
    const active = v.activeState();
    if (!s.runs.includes(run) && !v.isGroup(run)) return { Status: "—" };
    // The active pipeline's: its status, time and memory ("—": no results of it).
    const has = active.steps.some((x) => x.run === run);
    const time = active.steps.filter((x) => x.run === run && !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
    // A run going: queued, or running with its current step.
    if (!active.saved && !active.finished) {
      const going = [...active.steps].reverse().find((x) => x.run === run && x.seconds === undefined);
      const status = runStatus(active, run);
      numbers.set(run, { "Run time": time, "Peak memory": NaN });
      const live = v.liveRunKeys;
      return {
        Status: live.size && v.liveParts.has(active.outputDir) && !live.has(run) ? statusText("outside") : statusText(status, going?.label),
        "Run time": time ? seconds(time) : "", "Peak memory": "",
      };
    }
    const peak = has ? active.peaks?.[run] : undefined;
    const error = active.done?.[run]?.error;
    numbers.set(run, { "Run time": time, "Peak memory": peak ?? NaN });
    return {
      Status: !has ? statusText("none") : error?.startsWith("interrupted") ? "interrupted" : runStatus(active, run), "Run time": time ? seconds(time) : "", "Peak memory": peak ? `${(peak / 1e9).toFixed(2)} GB` : "",
    };
  };
  // The old table goes (its observers); what it remembered (selection, ticks, filters) stays.
  const first = !v.table;
  v.table?.dispose();
  v.table = new DatasetView({
    ui: v.tableUi,
    results: () => runResultsOf(v.host.results?.(v.state.bidsDir), `${v.state.bidsDir}/derivatives/qsmxt`),
    vfs: v.host.vfs, openFile: (path) => v.host.openFile(path),
    extra: {
      columns: ["Status", "Run time", "Peak memory"], values,
      sortKey: (run, c) => {
        if (!numbers.has(run)) values(run);
        return numbers.get(run)?.[c];
      },
    },
    onRows: (runs) => {
      const changed = runs.join() !== (v.tableRuns ?? []).join();
      v.tableRuns = runs;
      if (changed) v.syncGrid();
      if (changed) v.renderProcessing(true);
      if (changed) v.analysis?.setScope(v.scope());
    },
    // The table's selection (the one truth): one run, its viewer above; several, theirs side by
    // side; none, every row's tiles. The view changes only when the selection does.
    onSelect: (runs) => v.applySelection(runs),
    open: (runs) => v.openRuns(runs),
    hover: (run) => v.grid?.highlight(run),
    context: (run: string, anchor: HTMLElement, at: MouseEvent) => v.runContext(run, anchor, at),
    // The active reconstruction's multi-orientation groups (the inputs: none), below the runs.
    groups: () => {
      if (v.state.sources && v.activeSource === "") return [];
      const st = v.activeState();
      return groupKeys(st).map((key) => {
        const g = st.groups![key];
        return { key, label: v.keyLabel(key), memberKeys: g.members, members: groupMembers(key, g), method: g.method };
      });
    },
    ...(v.host.runOn ? { runOn: (runs: string[], anchor: HTMLElement) => v.host.runOn?.(v.state.bidsDir, runs, anchor) } : {}),
  }, s.bidsDir, report);
  // Two tabs: Metadata (the acquisition table) and Processing (each run's steps); a run going
  // opens on Processing.
  const going = (!s.saved && !s.finished) || !!s.running?.length;
  v.tableTab ??= going ? "processing" : "metadata";
  // A run going when the dataset opens (a reload): its panel shown, even if folded away before.
  if (first && going) v.unfoldTable?.();
  // One row: the tabs, then the shown tab's own controls (Metadata's search, filters, Run
  // pipeline… and Columns; Log's process picker).
  const bar = el("div", "run-table-bar");
  const tabs = el("div", "run-table-tabs");
  tabs.role = "tablist";
  const metaTools = v.table.tools();
  const logTools = el("div", "run-table-tools run-log-pick");
  v.logTools = logTools;
  bar.append(tabs, metaTools, logTools);
  const meta = el("div", "run-table-panel");
  meta.append(v.table.tableOnly());
  const proc = el("div", "run-table-panel");
  v.processingBox = proc;
  // Log: the output of the commands on this dataset (runs, checks, masks, conversions into it), each
  // its own terminal.
  const log = el("div", "run-table-panel run-log-panel");
  v.logBox = log;
  // Asked for a run's steps or output (a run starting, Show log): the panel shown if folded away.
  v.switchTableTab = (which) => {
    if (which !== "metadata") v.unfoldTable?.();
    show(which);
  };
  const show = (which: TableTab) => {
    if (which === "log" && !logsOf(v).length) which = "metadata";
    v.tableTab = which;
    for (const b of tabs.querySelectorAll<HTMLButtonElement>("button")) {
      const on = b.dataset.tab === which;
      b.classList.toggle("on", on);
      b.setAttribute("aria-selected", String(on));
    }
    meta.hidden = metaTools.hidden = which !== "metadata";
    logTools.hidden = which !== "log";
    proc.hidden = which !== "processing";
    log.hidden = which !== "log";
    if (which === "processing") v.renderProcessing();
    if (which === "log") v.renderLog();
  };
  for (const [id, label] of [["metadata", "Metadata"], ["processing", "Processing"], ["log", "Log"]] as const) {
    const b = el("button", "run-table-tab", label);
    b.type = "button";
    b.role = "tab";
    b.dataset.tab = id;
    b.addEventListener("click", () => show(id));
    tabs.append(b);
  }
  v.tablePane.replaceChildren(bar, meta, proc, log);
  v.applyRunsFilter();
  show(v.tableTab);
  gateProcessing(v);
  gateLog(v);
  // The grid's tiles select rows now: made again.
  v.gridSig = "";
}

/**
 * The inputs active (no reconstruction chosen): Processing has nothing to show, so its tab is
 * greyed out (saying why) and the table shows Metadata.
 */
function gateProcessing(v: RunView): void {
  const b = v.tablePane.querySelector<HTMLButtonElement>('.run-table-tab[data-tab="processing"]');
  if (!b) return;
  const off = v.activeSource === "" && !!v.state.sources;
  b.disabled = off;
  b.title = off ? "Choose a reconstruction to see its processing" : "";
  if (off && v.tableTab === "processing") v.switchTableTab?.("metadata");
}

function logsOf(v: RunView): RunLog[] {
  return v.host.logs?.of(v.state.bidsDir) ?? [];
}

/** No run's output this session: the Log tab greyed out (saying why). A live run's marked. */
function gateLog(v: RunView): void {
  const b = v.tablePane.querySelector<HTMLButtonElement>('.run-table-tab[data-tab="log"]');
  if (!b) return;
  const logs = logsOf(v);
  b.hidden = !v.host.logs;
  b.disabled = !logs.length;
  b.title = logs.length ? "The output of what ran on this dataset" : "The output of runs, checks and other commands on this dataset shows here";
  b.classList.toggle("live", logs.some((l) => l.live));
}

/** The run logs changed (one came or went, or its state moved). */
export function logsChanged(v: RunView): void {
  gateLog(v);
  if (v.tableTab === "log") {
    if (!logsOf(v).length) v.switchTableTab?.("metadata");
    else v.renderLog();
  }
}

/** The Log tab: the chosen log (else the newest), and a picker of every process on the dataset when there are several. */
export function renderLog(v: RunView): void {
  const box = v.logBox;
  if (!box || box.hidden) return;
  const logs = logsOf(v);
  const shown = logs.find((l) => l.id === v.ui.logId) ?? logs[logs.length - 1];
  if (!shown) return box.replaceChildren();
  // Several processes: which one, picked in the panel's bar.
  const pickBar = v.logTools;
  if (pickBar) {
    pickBar.replaceChildren();
    if (logs.length > 1) {
      const pick = el("select");
      pick.title = "Which process's output";
      pick.setAttribute("aria-label", pick.title);
      for (const l of [...logs].reverse()) {
        const o = el("option", "", `${new Date(l.started).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })} · ${l.title} · ${l.statusText || (l.live ? "Running…" : "")}`);
        o.value = l.id;
        o.selected = l === shown;
        pick.append(o);
      }
      pick.addEventListener("change", () => {
        v.ui.logId = pick.value;
        v.renderLog();
      });
      const live = logs.filter((l) => l.live).length;
      pickBar.append(el("span", "muted", `${logs.length} processes${live ? ` (${live} going)` : ""}:`), pick);
    }
  }
  // Moved only when it changes (moving the terminal loses nothing, but redraws it).
  if (box.lastElementChild !== shown.element || box.childElementCount !== 1) box.replaceChildren(shown.element);
  requestAnimationFrame(() => shown.shown());
}

export function renderProcessing(v: RunView, soon = false): void {
  const box = v.processingBox;
  if (!box || box.hidden) return;
  if (soon) {
    if (v.processingTimer === undefined) v.processingTimer = setTimeout(() => { v.processingTimer = undefined; v.renderProcessing(); }, 200);
    return;
  }
  const st = v.activeState();
  if (v.processing.element.parentElement !== box) box.replaceChildren(v.processing.element);
  const going = v.liveRunKeys;
  const liveParts = v.liveParts;
  v.processing.update(st, {
    // The runs shown, then their groups (a COSMOS or STI step of their own).
    runs: [...(v.tableRuns ?? st.runs).filter((r) => st.runs.includes(r)), ...v.groupsShown()],
    label: (run) => v.keyLabel(run),
    chosen: v.tableChosen,
    peak: (run) => st.peaks?.[run],
    failure: (run, step, anchor) => openFailures(v, anchor, failuresOf(v, run, step)),
    ...(v.table ? { selectMany: (runs: string[]) => v.table?.selectMany(runs.filter((r) => !v.isGroup(r))) } : {}),
    choose: (run, mode) => (v.isGroup(run) ? v.openDetail(run) : v.table ? v.table.choose(run, mode) : v.openDetail(run)),
    open: (run, _output, step) => {
      // The reconstruction stays the active one (a live one's too): its output, of that run, or
      // its step awaited; never another reconstruction's (pillPick).
      const pick = pillPick(v.state.sources ? v.state : st, st.outputDir, run, step.step);
      const source = pick.source;
      v.awaiting = undefined;
      v.picking = true;
      try {
        if (v.table && (v.tableChosen.length !== 1 || v.tableChosen[0] !== run)) v.table.choose(run, "only");
        else if (v.mode !== "detail") v.openDetail(run);
      } finally {
        v.picking = false;
      }
      if (pick.output) return v.show(v.state.sources ? pick.output : { ...pick.output, source: undefined });
      // Not made yet: said so, and shown when its step finishes.
      v.awaiting = { run, step: step.step, label: step.label, source };
      // An image still being read for the viewer (the run's, as it opened) does not come back.
      ++v.redraws;
      v.base = v.selectedOutput = undefined;
      v.masks = [];
      v.viewer.element.hidden = true;
      v.stageNote.hidden = false;
      v.stageNote.replaceChildren(el("span", "", `${step.label} is still being made for ${v.keyLabel(run)}… it shows here when it is done.`));
      v.captionText.textContent = `${v.keyLabel(run)}: ${step.label}, under way`;
      v.maskControl.element.hidden = true;
      v.renderSteps();
    },
    ...(going.size ? { inRun: (run: string) => going.has(run) || !liveParts.has(st.outputDir) } : {}),
  });
}
