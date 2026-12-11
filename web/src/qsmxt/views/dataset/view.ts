/**
 * A Dataset tab (or a run's own tab): a dataset's runs and reconstructions, with any run going on
 * it, from its model in the store. This class holds the tab's elements and state and switches
 * between its parts, each in a module of its own beside it (head, Showing list, sidebar, viewer
 * stage, table, Pipeline, Analysis, menus, the top panel's modes, following the model). Its
 * members are public for those parts only; other modules use `openDetail`, `selectRun`,
 * `showSource`, `showProblems`, `openOverview`, `shown`, `niivue` and `dispose`.
 */
import { DatasetView } from "../../datasetview.ts";
import type { Plane } from "../../nifti.ts";
import { AnalysisPanel } from "../../analysis.ts";
import { MaskControl } from "../../maskcontrol.ts";
import type { View } from "../../../app/viewers.ts";
import { layeredView } from "../../volumes.ts";
import { Probe } from "../../probe.ts";
import { CompareView } from "../../compare.ts";
import { OverviewPanel } from "../../overview.ts";
import { reconsOf, type Recon } from "../../recon.ts";
import { ProcessingTable } from "../../processing.ts";
import { runLabel, type MenuEntry } from "../../runhead.ts";
import { seconds } from "../../runtabs.ts";
import { ViewerLook } from "../../viewerlook.ts";
import { QcGrid } from "../../qcgrid.ts";
import { CustomMaskButton } from "../../custommasks.ts";
import { groupKeys, keyLabel, type Output, type PlannedStep, type RunState, type Step } from "../../../model/types.ts";
import { coilOf, echoOf, nearestEcho } from "../../../model/bids.ts";
import type { Change } from "../../../store/app.ts";
import type { DatasetTab, DatasetUiState, TableTab } from "../../../store/ui.ts";
import { lastReport, rememberReport } from "../../../store/reports.ts";
import { el } from "../../../app/dom.ts";
import { NIFTI, type OutputGroup } from "./shared.ts";
import type { RunViewHost, ViewModel } from "./host.ts";
export type { RunViewHost, ViewModel } from "./host.ts";
import { furthestOutput } from "../../../model/pick.ts";
import { againstOf, differsOf, type Against } from "../../recon.ts";
import type { SettingDiff } from "../../../protocol/index.ts";
import * as modesPart from "./modes.ts";
import * as livePart from "./live.ts";
import * as headPart from "./head.ts";
import * as pipelinePart from "./pipeline.ts";
import * as sidebarPart from "./sidebar.ts";
import * as menusPart from "./menus.ts";
import * as tablePart from "./table.ts";
import * as showingPart from "./showing.ts";
import * as topviewPart from "./topview.ts";
import * as stagePart from "./stage.ts";
import * as extrasPart from "./extras.ts";
import { isExtra, type ExtraKind, type ExtraView } from "./extras.ts";
import { sidePanelSash } from "./sidepanel.ts";
import * as inoutPart from "./inoutview.ts";
import type { InOut } from "./inoutview.ts";


export { seconds };
export type { Output, PlannedStep, RunState, RunStatus, Step } from "../../../model/types.ts";
export { chiMap, runStatus } from "../../../model/types.ts";

type Tab = DatasetTab;


/**
 * One run's (or a dataset's runs') results, as they happen or read back: a compact header (the
 * dataset, the subject/run selector, how it went, Download), then tabs: Images (the viewer and the
 * steps with their outputs), Pipeline (times, warnings, the pipeline graph) and Methods.
 *
 * In Images, a click on an output shows it; a click on a mask turns it on or off over the image
 * (several at once, each in its colour); Ctrl/Shift-click puts several outputs side by side
 * (linked), and the selector's ⇆ puts another run's same output beside this one's.
 */
export class RunView implements View {
  readonly element = el("div", "run-view");
  /** What it draws: its model's state now (the store's, recomputed only when it changes). */
  get state(): RunState {
    return this.model.state();
  }
  /** Its UI state (the store's: it outlives this view). */
  readonly ui: DatasetUiState;
  readonly viewer = layeredView();
  readonly head = el("div", "run-head");
  readonly tabs = el("div", "run-tabs");
  readonly panels: Record<Tab, HTMLElement> = { overview: el("div", "run-tab-panel"), images: el("div", "run-images"), pipeline: el("div", "run-tab-panel"), file: el("div", "run-extra-panel"), tui: el("div", "run-extra-panel run-tui-panel") };
  /** The header's views shown only while open (a file, the TUI): extras.ts. */
  readonly extras = new Map<ExtraKind, ExtraView>();
  get tab(): Tab {
    return this.ui.tab ?? "images";
  }
  set tab(t: Tab) {
    this.ui.tab = t;
  }
  /** The Grid tab shows every run (`grid`) or one run's images and steps (`detail`). */
  mode: "grid" | "detail" = "detail";
  readonly gridBox = el("div", "run-grid");
  /** The grid (or, a run shown, its viewer in its place) above the table. */
  readonly gridArea = el("div", "run-grid-area");
  /** "← All runs" in the top panel's corner while one run is shown. */
  readonly detailBack = el("button", "run-head-button run-detail-back", "← All runs");
  mainEl: HTMLElement = el("div");
  readonly body = el("div", "run-body");
  grid: QcGrid | undefined;
  /** What the grid was made from (runs, outputs, finished): it is made again when that changes. */
  gridSig = "";
  /** The run the Pipeline tab shows (several runs), else every run. */
  pipelineRun: string | undefined;
  /** The steps as a timeline, each with the outputs it made under it. */
  readonly timeline = el("ol", "run-timeline");
  readonly followBox = el("input");
  /** The echo picked in each group of per-echo outputs (by group key). */
  get echoes(): Map<string, number> {
    return this.ui.echoes;
  }
  get coils(): Map<string, number> {
    return this.ui.coils;
  }
  readonly caption = el("div", "run-caption");
  readonly captionText = el("span", "run-caption-text");
  readonly stage = el("div", "run-stage");
  /** In the viewer's place when there is nothing to show (a file this run does not have). */
  readonly stageNote = el("div", "run-stage-note");
  /** The masks' look over the image: shown or not, and how strongly. */
  readonly maskControl = new MaskControl("qsmxt-run-mask", { visible: true, opacity: 0.35 }, () => this.applyMask());
  readonly look = new ViewerLook(() => this.applyLook());
  readonly maskButton: CustomMaskButton | undefined;
  /** Which runs the Grid and Table show (in a run's detail: the run picker instead). */
  /** The Data view's table under the grid (its rows filter, sort and select the tiles). */
  table: DatasetView | undefined;
  tableSig = "";
  tableContent = "";
  /** The runs table's state (selection, ticks, filters, sort), kept across tables and views. */
  get tableUi() {
    return this.ui.table;
  }
  /** The runs the table shows (in its order), and those selected in it. */
  tableRuns: string[] | undefined;
  /** The runs chosen in the table (its selection is the one truth), and those the view shows. */
  get tableChosen(): string[] {
    return this.table?.selection ?? [];
  }
  viewSig = "";
  readonly dataBox = el("div", "run-data");
  readonly gridPane = el("div", "run-data-grid");
  readonly tablePane = el("div", "run-data-table");
  readonly splitter = el("div", "run-data-split");
  /** The mask layers' indices in the viewer. */
  maskLayers: number[] = [];
  /** Redraws asked for (the newest one draws). */
  redraws = 0;
  following = true;
  base: Output | undefined;
  /** The masks drawn over the image, in the order they were turned on. */
  masks: Output[] = [];
  /** Outputs side by side (Ctrl/Shift-click, or ⇆), when there are two or more. */
  compared: Output[] = [];
  compare: CompareView | undefined;
  /** Inputs & outputs shown (inoutview.ts): the run, echo and images. */
  inout: InOut | undefined;
  /** The Steps and outputs panel's Inputs & outputs button. */
  readonly inoutButton = el("button", "run-head-button run-side-inout", "Inputs & outputs");
  readonly probe: Probe | undefined;

  /** The run (subject, session, acquisition) shown, when there are several. */
  selected: string | undefined;
  /** The timeline's rows as last made, by step, with what they showed. */
  pickerStatuses = "";
  /** Under the timeline: what the selected output is (nothing when it has nothing to say). */
  readonly details = el("div", "run-details");
  /** The output picked last (or shown by the run), which the details strip explains. */
  selectedOutput: Output | undefined;

  /** A dataset's model (its results, with its runs going over it), or a run's own. */
  constructor(readonly host: RunViewHost, readonly model: ViewModel) {
    this.ui = model.ui;
    const restoredTab = this.ui.tab;
    this.selected = this.state.runs[0];
    this.element.tabIndex = -1;
    if (host.masks) {
      const masks = host.masks;
      this.maskButton = new CustomMaskButton({ ...masks, changed: () => { masks.changed?.(); this.renderHead(); } }, () => this.state.bidsDir);
    }
    // [ and ]: the previous and next run, while this view is in front and the keys are not typing.
    this.onKey = (event: KeyboardEvent) => {
      const back = (event.key === "Escape" || event.key === "Backspace" || event.key === "g") && this.mode === "detail" && this.tab === "images";
      if (event.key !== "[" && event.key !== "]" && !back) return;
      const active = document.activeElement;
      const here = active === document.body || active === null || this.element.contains(active);
      if (!here || !this.element.isConnected || !this.element.offsetParent) return;
      if ((event.target as HTMLElement).closest?.("input, select, textarea, .xterm, dialog")) return;
      event.preventDefault();
      if (back) return this.showGrid();
      this.stepRun(event.key === "]" ? 1 : -1);
    };
    document.addEventListener("keydown", this.onKey);
    this.buildImages();
    this.buildData();
    this.renderTable();
    for (const [tab, label] of [["overview", "Overview"], ["images", "Data"], ["pipeline", "Pipeline"]] as const) {
      const b = el("button", "run-tab", label);
      b.type = "button";
      b.role = "tab";
      b.dataset.tab = tab;
      b.addEventListener("click", () => this.showTab(tab));
      this.tabs.append(b);
    }
    this.tabs.role = "tablist";
    this.element.append(this.head, this.panels.overview, this.panels.images, this.panels.pipeline, this.panels.file, this.panels.tui);
    this.host.attachExtras?.(this);
    extrasPart.renderExtraTabs(this);
    if (this.viewer.niivue) {
      // A new NiiVue for the viewer (the context pool parked it): the viewer settings again.
      this.viewer.source.onAttach((nv) => {
        this.look.apply(nv);
        this.applyMask();
      });
      this.probe = new Probe(this.viewer.source, {
        units: () => this.base?.units ?? undefined,
        quantity: () => (this.base?.kind === "chi" ? "χ" : undefined),
        maskLayer: () => this.maskLayers[0],
        showMask: () => {
          const mask = this.state.outputs.filter((o) => o.kind === "mask" && o.run === this.base?.run && NIFTI.test(o.path)).pop();
          if (!this.base || !mask) return false;
          this.toggleMask(mask, true);
          return true;
        },
      });
      this.caption.append(this.probe.element);
    }
    this.caption.append(this.look.element);
    this.captionText.textContent = this.state.saved ? "" : `Running QSM on ${this.state.runs.length > 1 ? `${this.state.runs.length} runs` : runLabel(this.state.runs[0] ?? "")}: the viewer shows each output as it is written.`;
    this.renderHead();
    this.showTab("images");
    this.unsubscribe = model.feed.subscribe((changes) => this.apply(changes));
    if (host.logs) this.unsubscribeLogs = host.logs.subscribe((bids) => { if (bids === this.state.bidsDir) this.logsChanged(); });
    if (this.state.saved) {
      this.renderSteps();
      this.finish();
    }
    // Back where it was (a tab closed and opened again keeps its place); a File view went with the tab.
    if (restoredTab && restoredTab !== "images") this.showTab(isExtra(restoredTab) && !this.extras.has(restoredTab) ? this.ui.tabBefore ?? "images" : restoredTab);
    if (this.ui.comparing.length >= 2) this.compareChanged();
    // A run already going on it (its tab opened after the run started): followed from here.
    if (model.going().length) this.attached();
  }

  readonly unsubscribe: () => void;

  /** The Images tab: the viewer with its caption, and the steps with their outputs. */
  buildImages(): void {
    const side = el("div", "run-side");
    const head = el("div", "run-side-head");
    const follow = el("label", "run-follow");
    follow.title = "Show each output as the run writes it";
    this.followBox.type = "checkbox";
    this.followBox.checked = true;
    this.followBox.addEventListener("change", () => { this.following = this.followBox.checked; });
    follow.append(this.followBox, el("span", "switch"), el("span", "", "Follow the run"));
    this.inoutButton.type = "button";
    this.inoutButton.title = "Compare this run's inputs and outputs side by side: magnitude, phase, field and χ, crosshairs linked";
    this.inoutButton.addEventListener("click", () => (this.inout ? this.showOne() : this.showInOut()));
    head.append(el("h3", "", "Steps and outputs"), this.inoutButton, follow);
    if (this.state.saved) follow.hidden = true;
    this.details.hidden = true;
    side.append(this.showingBox, head, this.timeline, this.details);
    const main = el("div", "run-main");
    this.maskControl.element.hidden = true;
    this.caption.append(this.captionText, this.maskControl.element);
    this.stageNote.hidden = true;
    this.stage.append(this.viewer.element, this.stageNote);
    main.append(this.caption, this.stage);
    // The viewer's Maximise: the viewer with its caption (layout, value, masks) fills the window.
    this.viewer.maximiser.target = main;
    // The grid takes the viewer's place; the steps sidebar stays (it chooses what the tiles show).
    this.mainEl = main;
    // A sash between: drags to resize the panel, and its tab hides it (sidepanel.ts).
    this.body.append(this.gridBox, sidePanelSash(this.body, side), side);
    this.compareBar.hidden = true;
    this.panels.images.append(this.compareBar, this.body);
    this.gridArea.hidden = true;
  }

  /** Every run's tile (qcgrid.ts); a click opens that run here. */
  showGrid(): void { modesPart.showGrid(this); }

  /** The grid on what the Showing list shows (modes.ts gridColumn: the one rule). */
  applyGridColumn(): void { modesPart.applyGridColumn(this); }

  /**
   * The Pipeline tab, for the active reconstruction: its header (name, kind, when, how long, QSMxT's
   * version, the run it is planned on), its graph (as the run drew it, else as planned), its
   * settings against QSMxT's defaults, its methods text (provisional while it runs), and the
   * steps' times and memory. With the inputs active: QSMxT defaults' planned pipeline.
   */
  renderPipeline(): void { pipelinePart.renderPipeline(this); }

  pipelineToken = 0;

  /** One run's images and steps, from the grid (or a link to that run). */
  openDetail(run?: string): void { modesPart.openDetail(this, run); }

  showTab(tab: Tab): void {
    if (isExtra(tab) && !this.extras.has(tab)) return;
    // No reconstruction chosen (the inputs): no pipeline to show.
    if (tab === "pipeline" && !this.hasPipeline()) tab = "images";
    if (!isExtra(tab)) this.ui.tabBefore = tab;
    this.tab = tab;
    for (const b of this.tabs.querySelectorAll<HTMLButtonElement>(".run-tab")) {
      const on = b.dataset.tab === tab;
      b.classList.toggle("on", on);
      b.setAttribute("aria-selected", String(on));
    }
    for (const [name, panel] of Object.entries(this.panels)) panel.hidden = name !== tab;
    this.renderHead();
    if (tab === "pipeline") this.renderPipeline();
    if (tab === "overview") this.renderOverview();
    if (isExtra(tab)) extrasPart.showExtra(this, tab);
    if (tab === "images" && this.comparing.length >= 2 && this.topView === "images" && !this.viewSig.startsWith("cmp:")) this.showCompareImages();
    if (tab === "images") {
      // The grid on what the Showing list shows (it may have changed while another tab showed).
      if (this.mode === "grid") return modesPart.applyGridColumn(this);
      else this.shown();
    }
  }

  /** The header: the dataset, the run selector, how it went, Download. */
  /** Whether the Pipeline tab has something to show: a reconstruction chosen, or a saved pipeline opened. */
  hasPipeline(): boolean {
    return this.activeSource !== "" || !!this.ui.savedPipeline;
  }

  /** The Pipeline tab greyed while there is no pipeline to show; off it if it was on. */
  private syncPipelineTab(): void {
    const b = this.tabs.querySelector<HTMLButtonElement>('.run-tab[data-tab="pipeline"]');
    if (!b) return;
    const ok = this.hasPipeline();
    b.disabled = !ok;
    b.title = ok ? "" : "No reconstruction chosen: choose one in the Data tab's Showing list to see its pipeline";
    if (!ok && this.tab === "pipeline") this.showTab("images");
  }

  renderHead(): void {
    this.syncPipelineTab();
    headPart.renderHead(this);
  }

  /**
   * Shows run `run`, with the same kind of output as before (the same step and name, and echo),
   * and the same masks over it, so runs can be flicked through to compare.
   */
  select(run: string): void { modesPart.select(this, run); }

  /** Reconstructions whose runs the user asked to see all of (Show all). */
  get showAllRuns(): Set<string> {
    return this.ui.showAllRuns;
  }

  /**
   * The runs the table (and so the grid and Processing) shows: a run going, its runs; a
   * reconstruction active, the runs it has results for ("2 of 4 runs have results · Show all");
   * the inputs, every run.
   */
  applyRunsFilter(): void { modesPart.applyRunsFilter(this); }

  /** [ and ]: the previous or next run of those the table shows (its row chosen). */
  stepRun(delta: number): void { modesPart.stepRun(this, delta); }

  /** Opens the section of results folder `deriv` (View results), on its χ map. */
  showSource(deriv: string): void { modesPart.showSource(this, deriv); }

  /** Every run's tiles, the table on the runs with problems (a dataset's Details). */
  showProblems(): void {
    if (this.mode !== "grid") this.showGrid();
    this.showTab("images");
    this.table?.showProblems();
  }

  /** Shows run `run`'s images and steps (from outside: the Datasets tab, a link to a run). */
  selectRun(run: string): void {
    if (this.state.runs.includes(run)) this.openDetail(run);
  }

  /** The output of run `run` like `o` (the same step, name, echo, coil and units). */
  sameIn(run: string, o: Output | undefined): Output | undefined {
    if (!o) return undefined;
    const like = o.input
      ? this.inputsOf(run).filter((x) => x.label === o.label)
      : this.state.outputs.filter((x) => x.run === run && x.step === o.step && x.label === o.label && x.units === o.units && this.srcOf(x) === this.srcOf(o));
    return nearestEcho(like, echoOf(o.path), coilOf(o.path));
  }

  get niivue(): View["niivue"] {
    return this.viewer.niivue;
  }

  /** The output shown (or picked last). */
  get current(): Output | undefined {
    return this.base ?? this.selectedOutput;
  }

  shown(): void {
    this.viewer.shown?.();
    this.compare?.shown();
  }

  readonly onKey: (event: KeyboardEvent) => void;
  tabTimer: ReturnType<typeof setTimeout> | undefined;
  overview: OverviewPanel | undefined;

  /** Puts a File or TUI view in the header (undefined: takes it away); shown unless `show` is false. */
  setExtra(kind: ExtraKind, view: ExtraView | undefined, show = true): void { extrasPart.setExtra(this, kind, view, show); }

  /** The extras' tabs again (a label or its unsaved mark changed). */
  renderExtraTabs(): void { extrasPart.renderExtraTabs(this); }

  /**
   * Shows the dataset's file `path` in the Data view's viewer, on its run and its source (an input
   * or a reconstruction's output); false when the model has no such image.
   */
  openPath(path: string): boolean {
    const s = this.state;
    let o = s.outputs.find((x) => x.path === path);
    let source = o ? this.srcOf(o) : undefined;
    if (!o) {
      for (const run of s.runs) {
        o = this.inputsOf(run).find((x) => x.path === path);
        if (o) {
          source = "";
          break;
        }
      }
    }
    if (!o) return false;
    this.leaveAnalysis();
    if (s.sources && source !== undefined && source !== this.activeSource) {
      this.setActive(source);
      this.renderShowing();
    }
    this.openDetail(o.run);
    this.show(o);
    return true;
  }

  /** `path` over `base` in the Data view's viewer (both images of this dataset); false when either is not. */
  overlay(path: string, base: string): boolean {
    const s = this.state;
    const top = s.outputs.find((x) => x.path === path) ?? s.runs.flatMap((r) => this.inputsOf(r)).find((x) => x.path === path);
    if (!top || !this.openPath(base)) return false;
    this.toggleMask(top, true);
    return true;
  }

  dispose(): void {
    for (const [kind, x] of this.extras) if (kind === "file") x.dispose?.();
    this.host.detachExtras?.(this);
    this.unsubscribe();
    this.unsubscribeLogs();
    clearTimeout(this.tabTimer);
    clearTimeout(this.overviewTimer);
    clearTimeout(this.processingTimer);
    this.table?.dispose();
    document.removeEventListener("keydown", this.onKey);
    this.probe?.dispose();
    this.grid?.dispose();
    this.compare?.dispose();
    this.overview?.dispose();
    this.viewer.dispose?.();
  }

  /**
   * What changed in the model since the last frame (store.ts batches them): a run started on it,
   * its events, its end, its folders read again. The state is already the new one; this follows
   * the run (each step's newest image, a pill's awaited output) and draws once.
   */
  apply(changes: Change[]): void { livePart.apply(this, changes); }

  /** A step finished: a pill clicked while it ran shows its output; following, its newest image. */
  stepFinished(run: string, step: string, dir: string | undefined): void { stagePart.stepFinished(this, run, step, dir); }

  /**
   * Shows `output`: an image as the base (the masks that are on stay over it), a mask turned on
   * or off over the image.
   */
  show(output: Output, followed = false): void { stagePart.show(this, output, followed); }

  /** Turns mask `m` on or off over the image (`on`: on). */
  toggleMask(m: Output, on?: boolean): void { stagePart.toggleMask(this, m, on); }

  /** The image, the masks over it, and the caption. */
  redraw(): void { stagePart.redraw(this); }

  /** The mask control's setting on every mask drawn over the image. */
  applyMask(): void { stagePart.applyMask(this); }

  /** The viewer settings on every viewer shown. */
  applyLook(): void { stagePart.applyLook(this); }

  /** Several runs side by side: their panes in the grid's plane alone (else every pane as set). */
  paneplane(): "axial" | "coronal" | "sagittal" | undefined { return stagePart.paneplane(this); }

  /** Ctrl/Shift-click: `o` in or out of the outputs shown side by side. */
  toggleCompared(o: Output): void { stagePart.toggleCompared(this, o); }

  showCompared(): void { stagePart.showCompared(this); }

  /** Removes the side-by-side panes (viewers disposed, DOM gone), and any stray ones. */
  dropPanes(): void { stagePart.dropPanes(this); }

  /** Back to one image. */
  leaveCompare(): void { stagePart.leaveCompare(this); }

  /** Run `run`'s inputs and outputs side by side (inoutview.ts); else the run shown's. */
  showInOut(run?: string): void { inoutPart.showInOut(this, run); }

  /** Back to one image (out of a comparison). */
  showOne(): void {
    this.leaveCompare();
    this.redraw();
  }

  /** A click on an output: shows it (a mask on or off); with Ctrl or Shift, side by side. */
  pick(output: Output, event?: MouseEvent): void { stagePart.pick(this, output, event); }

  /**
   * Runs `runs` (several rows chosen in the table) side by side above it: each a viewer of the
   * same output (`like`, else what the grid showed, else χ), crosshairs linked, one window.
   */
  showRuns(runs: string[], like?: Output): void { modesPart.showRuns(this, runs, like); }

  /**
   * The dataset's check (its runs' acquisitions). While a run writes into the dataset QSMxT checks
   * it again, and until that is done there is no report: the last one known stands in (a run does
   * not change the acquisitions), so the table, Processing and Log stay through the run, and
   * after a reload during it (the last one is kept across reloads: store/reports.ts).
   */
  report(): import("../../recognise.ts").ValidateReport | undefined {
    const bids = this.state.bidsDir;
    const now = this.host.report?.(bids);
    if (now) rememberReport(bids, now);
    return now ?? lastReport(bids);
  }

  /** The steps, each with the outputs it made (per-echo ones as one row with echo chips). */
  /** The results sets this view shows (one, its own, unless the dataset view gave several). */
  sources(): { deriv: string; name: string }[] {
    return this.state.sources ?? [{ deriv: this.state.outputDir, name: this.state.variant ?? "QSMxT defaults" }];
  }

  /** The results folder a step or output is from. */
  srcOf(x: { source?: string; path?: string }): string {
    if (x.source !== undefined) return x.source;
    // An output of a reconstruction's own state (untagged): the folder it is in.
    const path = x.path;
    const own = path ? this.state.sources?.find((src) => path.startsWith(`${src.deriv}/`)) : undefined;
    return own?.deriv ?? this.state.outputDir;
  }

  /** The section shown in Pipeline, Analysis and Methods: the selected output's (else the first). */
  get activeSource(): string | undefined {
    // Nothing chosen and no reconstruction yet (none on disk, none being written): the inputs.
    if (this.ui.activeSource === undefined && this.state.sources && !this.state.sources.length && !this.liveParts.size) return "";
    return this.ui.activeSource;
  }
  set activeSource(v: string | undefined) {
    this.ui.activeSource = v;
  }

  /**
   * The sidebar: the inputs on top, then a section per pipeline with results (the active one open,
   * the others closed until opened), each its steps and outputs; in the grid, every run's at once
   * (a step once with its median time, an output once with how many runs have it).
   */
  renderSteps(): void { sidebarPart.renderSteps(this); }

  /**
   * A run's right-click menu (a table row or a tile): on the selected runs when it is one
   * of them ("on N runs"), else on it alone.
   */
  runContext(run: string, anchor: HTMLElement, at?: MouseEvent): void { menusPart.runContext(this, run, anchor, at); }

  /** A step to come (or skipped, the run over): its name dimmed, no outputs yet. */
  plannedItem(p: PlannedStep, part: RunState, run: string | undefined, passed = false): HTMLElement {
    return sidebarPart.plannedItem(p, part, run, passed);
  }

  /** The grid's steps of one pipeline: a step once (median time), an output once with its count. */
  gridItems(byStep: Map<string, Output[]>, source: string, mark: (o: Output[]) => Set<string>, compared: Set<string>): HTMLElement[] { return sidebarPart.gridItems(this, byStep, source, mark, compared); }

  /** Run `run`'s input images, as outputs of its Load step: magnitude and phase per echo, and
   * the maps it was given (a mask edited by hand, a T1w image). Read once. */
  inputsOf(run: string): Output[] { return sidebarPart.inputsOf(this, run); }

  readonly inputs = new Map<string, Output[]>();
  detailsToken: number | undefined;

  /** The runs the grid shows: those selected in the table, else every row it shows, in its order. */
  gridRuns(): string[] {
    return [...(this.tableRuns ?? this.state.runs), ...this.groupsShown()];
  }

  /**
   * The multi-orientation groups shown beside the runs (their own tile, row and steps): the active
   * reconstruction's (none for the inputs: a group has none), those with a member among the rows
   * the table shows.
   */
  groupsShown(): string[] {
    if (this.state.sources && this.activeSource === "") return [];
    const st = this.activeState();
    const rows = new Set(this.tableRuns ?? this.state.runs);
    return groupKeys(st).filter((k) => {
      const members = st.groups![k].members;
      return !members.length || members.some((m) => rows.has(m));
    });
  }

  /** Whether `key` is a multi-orientation group of these results (not a run). */
  isGroup(key: string): boolean {
    return !!this.state.groups?.[key] || !!this.activeState().groups?.[key];
  }

  /** A run's name, or a group's ("COSMOS · sub-1 ses-1 (2 runs)"). */
  keyLabel(key: string): string {
    return keyLabel(this.state.groups?.[key] ? this.state : this.activeState(), key);
  }

  /** The tiles (every filtered row's, in the table's order), their marks and the Clear pill. */
  syncGrid(): void { modesPart.syncGrid(this); }

  /** The Data view: the grid above, the table below, a splitter between (dragged, remembered). */
  buildData(): void { tablePart.buildData(this); }

  /**
   * The Data view's table: every run's acquisition (datasetview.ts) and, from these results, its
   * status, time and peak memory. Its filters, sort and selection choose the tiles.
   */
  renderTable(): void { tablePart.renderTable(this); }

  /** The table panel's tab: the acquisitions (Metadata) or each run's steps (Processing). */
  get tableTab(): TableTab | undefined {
    return this.ui.tableTab;
  }
  set tableTab(v: TableTab | undefined) {
    this.ui.tableTab = v;
  }
  processingBox: HTMLElement | undefined;
  processingTimer: ReturnType<typeof setTimeout> | undefined;

  /** The Processing tab, made again (at most every 200 ms) while it is shown. */
  /** A step's output asked for before it was made (a pill of a step under way): shown when it is. */
  awaiting: { run: string; step: string; label: string; source: string } | undefined;
  /** Run `run`'s output furthest along the pipeline in results folder `source` (model/pick.ts), tagged with it. */
  furthestOf(run: string, source: string | undefined): Output | undefined {
    const s = this.state;
    const part = s.sources ? s.sources.find((x) => x.deriv === (source ?? this.activeSource))?.state : s;
    const o = part && furthestOutput(part, run);
    return o && (s.sources ? { ...o, source: part.outputDir } : o);
  }

  /** A Processing pill's click choosing its run: nothing of the run's shows on its own (the pill's pick does). */
  picking = false;

  readonly processing = new ProcessingTable();

  renderProcessing(soon = false): void { tablePart.renderProcessing(this, soon); }

  /** The grid: an output chosen in the sidebar is what every tile shows; a mask, their outline. */
  gridPick(output: Output, echo?: number, event?: MouseEvent): void { sidebarPart.gridPick(this, output, echo, event); }



  // The runs going on this dataset (the store's, laid over its results): each keeps to its own
  // folders and runs, and ends on its own.

  /** The results folders the runs going now write. */
  get liveParts(): Set<string> {
    return new Set(this.model.going().flatMap((i) => i.run.parts.map((p) => p.outputDir)));
  }

  /** The runs of the runs going now. */
  get liveRunKeys(): Set<string> {
    return new Set(this.model.going().flatMap((i) => i.run.runs));
  }

  /** The newest run's Show log and Stop. */
  get liveControls(): { showLog?(): void; stop?(): void } | undefined {
    return this.model.going().pop()?.controls;
  }
  switchTableTab: ((which: TableTab) => void) | undefined;
  /** Shows the runs panel again if it was folded away (buildData). */
  unfoldTable: (() => void) | undefined;
  /** The Log tab's panel. */
  logBox: HTMLElement | undefined;
  /** The Log tab's process picker, in the panel's bar. */
  logTools: HTMLElement | undefined;

  /** The Log tab: run log `id` (else the newest) of this dataset's runs. */
  renderLog(): void { tablePart.renderLog(this); }

  /** Shows run log `id` in the Log tab, on the Data tab. */
  showLog(id?: string): void {
    if (id) this.ui.logId = id;
    if (this.tab !== "images") this.showTab("images");
    this.switchTableTab?.("log");
  }

  /** The run logs changed: the Log tab's state, and what it shows. */
  logsChanged(): void { tablePart.logsChanged(this); }
  private readonly unsubscribeLogs: () => void = () => {};
  overviewTimer: ReturnType<typeof setTimeout> | undefined;

  /**
   * A run started on this dataset: its reconstruction (or a sweep's, each) followed here, live,
   * beside the others, on Processing, its runs alone until Show all.
   */
  attached(): void { livePart.attached(this); }

  /** The dataset's folders were read again (a run ended, folders came or went): drawn again. */
  reloaded(): void { livePart.reloaded(this); }

  // The Dataset view: its reconstructions, the Overview, the Showing list, comparing, Analysis.

  /** The reconstructions (results folders) this view shows, in order, each with its colour. */
  recons(): Recon[] {
    return reconsOf(this.state, this.host.results?.(this.state.bidsDir));
  }

  /** What the runs table says: the runs it shows, and those chosen. */
  scope(): { runs: string[]; chosen: string[] } {
    return { runs: this.tableRuns ?? this.state.runs, chosen: this.tableChosen };
  }

  /**
   * The table's selection (the one truth): one run, its viewer above; several, theirs side by side;
   * none, every row's tiles. Comparing reconstructions: their runs × reconstructions. In Analysis:
   * the statistics focus on them.
   */
  applySelection(runs: string[]): void { modesPart.applySelection(this, runs); }

  /** The pipeline reconstruction `r` was run with (recon.ts againstOf), its display name from `pipelines.list`. */
  async againstFor(r: Recon): Promise<Against | undefined> {
    this.pipelineNames ??= (this.host.pipelines?.(this.state.bidsDir) ?? Promise.resolve([])).then((l) => new Map(l.map((p) => [p.id, p.name])), () => new Map());
    return againstOf(r, await this.pipelineNames);
  }

  /** The pipelines' display names by id, asked once. */
  pipelineNames: Promise<Map<string, string>> | undefined;

  /** What reconstruction `r` changes from the pipeline it was run with (undefined: unknown, or not here). */
  async settingsOf(r: Recon): Promise<{ against: Against; differs: SettingDiff[] } | undefined> {
    const diff = this.host.diff;
    const against = await this.againstFor(r);
    if (!diff || !against) return undefined;
    const differs = await differsOf(diff, r, against, this.state.bidsDir);
    return differs && { against, differs };
  }

  /** The Overview tab. */
  renderOverview(): void {
    this.overview?.dispose();
    const s = this.state;
    const h = this.host;
    this.overview = new OverviewPanel({
      vfs: h.vfs, settings: (r) => this.settingsOf(r), note: (t) => h.note?.(t), canWrite: h.canWrite ?? true,
      view: (deriv) => this.viewSource(deriv),
      details: (deriv) => {
        this.setActive(deriv);
        this.showTab("pipeline");
      },
      compared: (deriv) => this.comparing.includes(deriv),
      toggleCompare: (deriv) => {
        this.toggleCompare(deriv);
        this.renderOverview();
      },
      showProblems: () => this.showProblems(),
      ...(h.runOn ? { runPipeline: (anchor: HTMLElement) => h.runOn?.(s.bidsDir, [], anchor) } : {}),
      menu: (r, anchor) => this.reconMenu(r, anchor),
      popup: (r, anchor, at) => this.openReconMenu(r, anchor, at),
      ...(h.dicompare ? { dicompare: h.dicompare } : {}),
    }, s.bidsDir, this.report(), this.recons());
    this.panels.overview.replaceChildren(this.overview.element);
  }

  /** Opens the Overview (a dataset opened by View dataset). */
  openOverview(): void {
    if (this.state.sources && this.state.saved) this.showTab("overview");
  }

  /** The Data tab on a reconstruction ("": the inputs). */
  viewSource(deriv: string, toTab = true): void { modesPart.viewSource(this, deriv, toTab); }

  /** A reconstruction's menu: re-run (all, or the failed), download, rename or name, delete. */
  reconMenu(r: Recon, anchor: HTMLElement): MenuEntry[] { return menusPart.reconMenu(this, r, anchor); }

  /** A reconstruction's menu shown, with its "Run on this…" entries. */
  openReconMenu(r: Recon, anchor: HTMLElement, at?: MouseEvent): void { menusPart.openReconMenu(this, r, anchor, at); }

  /**
   * Renames a reconstruction (`qsmxt variants rename`): its new name asked, what moves shown first
   * (`--dry`), then done, and the dataset's lists made again. A variant recorded as running (a run
   * that stopped before finishing) is renamed only when asked again (`--force`).
   */
  async renameRecon(r: Recon): Promise<void> { return menusPart.renameRecon(this, r); }

  /** The Showing list: the inputs and each reconstruction (click: show it; ⇄: compare it). */
  readonly showingBox = el("div", "run-showing");

  renderShowing(): void { showingPart.renderShowing(this); }

  /** Comparing: the settings the compared reconstructions set differently, and the report. */
  differPanel(): HTMLElement { return showingPart.differPanel(this); }

  /** The newest `report.html` QSMxT wrote comparing this dataset's variants (qsmxt compare, sweeps). */
  reportHtml(): string | undefined { return showingPart.reportHtml(this); }

  /** Reconstructions side by side (two or more ⇄). */
  get comparing(): string[] {
    return this.ui.comparing;
  }
  set comparing(v: string[]) {
    this.ui.comparing = v;
  }
  /** Comparing: a column of the first two's difference (A − B). */
  get diffColumn(): boolean {
    return this.ui.diffColumn;
  }
  set diffColumn(v: boolean) {
    this.ui.diffColumn = v;
  }
  readonly compareBar = el("div", "compare-mode-bar");

  toggleCompare(deriv: string): void {
    this.comparing = this.comparing.includes(deriv) ? this.comparing.filter((d) => d !== deriv) : [...this.comparing, deriv];
    this.compareChanged();
  }

  compareChanged(): void {
    this.renderCompareBar();
    this.renderShowing();
    this.renderViewSwitch();
    if (this.topView === "analysis") this.renderAnalysis();
    else if (this.comparing.length >= 2) {
      if (this.tab === "images") this.showCompareImages();
    } else if (this.viewSig.startsWith("cmp:")) this.applySelectionAfterCompare();
  }

  /** Opens runs (a double-click, Enter, the menu's Open): one run's viewer, or several side by side. */
  openRuns(runs: string[]): void { modesPart.openRuns(this, runs); }

  /** Back from comparing (or Analysis): every run's tiles. */
  applySelectionAfterCompare(): void { modesPart.applySelectionAfterCompare(this); }

  renderCompareBar(): void { showingPart.renderCompareBar(this); }

  /** Comparing, Images: rows = runs (the chosen, else every run the table shows), columns = reconstructions. */
  showCompareImages(): void { showingPart.showCompareImages(this); }

  /** A slice of `o` as a small canvas (cut on the server), for an off-screen comparison pane. */
  async sliceCanvas(o: Output, plane: Plane): Promise<HTMLCanvasElement | undefined> { return showingPart.sliceCanvas(this, o, plane); }

  /** The top area's Images | Analysis switch (Analysis: with per-structure statistics). */
  get topView(): "images" | "analysis" {
    return this.ui.topView;
  }
  set topView(v: "images" | "analysis") {
    this.ui.topView = v;
  }
  readonly viewSwitch = el("div", "run-view-switch");
  readonly analysisBox = el("div", "run-analysis-box");
  analysis: AnalysisPanel | undefined;

  /** The reconstructions Analysis shows: the compared ones, else the active one. */
  statsRecons(): Recon[] { return topviewPart.statsRecons(this); }

  renderViewSwitch(): void { topviewPart.renderViewSwitch(this); }

  setTopView(view: "images" | "analysis"): void { topviewPart.setTopView(this, view); }

  /** Back to Images (a run opened from elsewhere while Analysis showed). */
  leaveAnalysis(): void { topviewPart.leaveAnalysis(this); }

  renderAnalysis(): void { topviewPart.renderAnalysis(this); }

  /** The pipeline Pipeline, Analysis and Methods show. */
  setActive(source: string): void {
    if (source === this.activeSource) return;
    this.activeSource = source;
    // The Pipeline view follows the reconstruction chosen (a saved pipeline shown there goes).
    this.ui.savedPipeline = undefined;
    if (this.tab !== "images") this.showTab(this.tab);
    this.renderProcessing(true);
    this.renderViewSwitch();
    // The table's columns (status, time, memory) are the active reconstruction's: made again.
    this.renderTable();
    this.applyRunsFilter();
    // The grid on the new source's output (its pick, else its default): never the last source's.
    modesPart.applyGridColumn(this);
    this.grid?.rebuildTiles();
    this.renderHead();
  }

  /** The state of the active pipeline alone (for Pipeline, Analysis and Methods). */
  activeState(): RunState {
    const s = this.state;
    if (!s.sources) return s;
    // The inputs: no results.
    if (this.activeSource === "") return { ...s, outputDir: "", steps: [], outputs: [], sources: undefined, variant: undefined, plans: undefined, done: undefined, peaks: undefined, running: undefined };
    const src = this.activeSource ?? s.sources[0]?.deriv;
    const part = s.sources.find((x) => x.deriv === src);
    if (part?.state) return part.state;
    return { ...s, outputDir: src ?? s.outputDir, variant: part?.name, steps: s.steps.filter((x) => this.srcOf(x) === src), outputs: s.outputs.filter((o) => this.srcOf(o) === src), sources: undefined };
  }

  renderDetails(): void { sidebarPart.renderDetails(this); }

  stepItem(step: Step | undefined, outputs: Output[], shown: Set<string | undefined>, compared: Set<string>): HTMLElement { return sidebarPart.stepItem(this, step, outputs, shown, compared); }

  /** One output (or one per-echo group) as a row: icon, name, echo chips, badges, actions. */
  outputRow(group: OutputGroup, shown: Set<string | undefined>, compared: Set<string>): HTMLElement { return sidebarPart.outputRow(this, group, shown, compared); }

  finish(): void { stagePart.finish(this); }
}
