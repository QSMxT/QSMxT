/**
 * A QSMxT run as it happens, from `qsmxt run`'s events (`qsmxt_io::events`, sent to the page
 * through the `qsmxt.event` host import): the steps with their times, each output as it is
 * written, shown in a NiiVue viewer that follows the run, and at the end a summary with the
 * methods text QSMxT wrote.
 */
import { DatasetView, tableUi } from "./datasetview.ts";
import { ask, askText } from "../app/ui.ts";
import { quote } from "./guide.ts";
import type { Candidate } from "./compare.ts";
import { shownPaths } from "../app/paths.ts";
import { peakBytes, readResources } from "./resources.ts";
import type { NativeSlice } from "./native.ts";
import type { Plane } from "./nifti.ts";
import { AnalysisPanel, hasStats } from "./analysis.ts";
import { acquisitionFacts, runFiles } from "./datasetview.ts";
import { cachedStep, resultsFromDisk } from "./results.ts";
import { MaskControl } from "./maskcontrol.ts";
import type { View } from "../app/viewers.ts";
import type { Vfs } from "./vfs.ts";
import { layeredView, layerStyle, type Layer } from "./volumes.ts";
import { Probe } from "./probe.ts";
import { gb } from "./split.ts";
import { CompareView } from "./compare.ts";
import { OverviewPanel } from "./overview.ts";
import { PipelineView } from "./pipelineview.ts";
import { clock, differsOf, reconsOf, whenRan, type Recon } from "./recon.ts";
import { processingTable, runSteps, stepOutput } from "./processing.ts";
import { viewMode } from "./selection.ts";
import { popupMenu, runLabel, type MenuEntry } from "./runhead.ts";
import { graphBox, methodsPanel, pipelinePanel, seconds, stepsSide } from "./runtabs.ts";
import { ViewerLook } from "./viewerlook.ts";
import { paintTile, percentileWindow, QcGrid } from "./qcgrid.ts";
import { CustomMaskButton, type CustomMaskHost } from "./custommasks.ts";
import { customMasks, variantName, variantOf } from "./datamodel.ts";
import { el } from "../app/dom.ts";

export { seconds };

export interface RunEvent {
  event: string;
  time: number;
  [field: string]: unknown;
}

export interface Output {
  run: string;
  step: string | null;
  path: string;
  kind: string;
  label: string;
  units: string | null;
  published: boolean;
  /** One of the run's input images (the BIDS files), listed under Load. */
  input?: boolean;
  /** The results folder (pipeline) it is from, in a view of several (else the state's). */
  source?: string;
}

export interface Step {
  run: string;
  step: string;
  label: string;
  started: number;
  seconds?: number;
  cached?: boolean;
  /** It never finished: its run failed or stopped. */
  failed?: boolean;
  /** It never finished because the run was stopped. */
  stopped?: boolean;
  /** A cached step: how long it took when it ran, if known. */
  was?: number;
  /** The results folder (pipeline) it is from, in a view of several (else the state's). */
  source?: string;
  /** What it is doing, while it runs ("Rescaling phase to radians"). */
  what?: string;
}

/** Where one run of several stands. */
export type RunStatus = "queued" | "running" | "done" | "failed";

/** Where `run` stands in `state`: from its `run_done`, else from its steps. */
export function runStatus(state: RunState, run: string): RunStatus {
  if (state.running?.includes(run)) return "running";
  const done = state.done?.[run];
  if (done) return done.ok ? "done" : "failed";
  const steps = state.steps.filter((s) => s.run === run);
  // No steps: a run that ended without starting failed; one with no results on disk was not run.
  if (!steps.length) return state.finished && !state.saved ? "failed" : "queued";
  if (steps.some((s) => s.failed)) return "failed";
  if (state.finished || state.saved) return "done";
  return "running";
}

/** A sweep's variants as the run_started event lists them. */
interface SweepVariant {
  slug: string;
  name: string;
  output_dir: string;
  plans?: Record<string, PlannedStep[]>;
}

/**
 * A run followed from its `run_started`: one results folder, or a sweep's variants as sections
 * (each its own state, its events told apart by `output_dir`).
 */
function liveState(vfs: Vfs, start: RunEvent): RunState {
  const runs = (start.runs as string[]) ?? [];
  const memory = (start.memory_bytes as Record<string, number> | undefined) ?? undefined;
  const bidsDir = String(start.bids_dir ?? "");
  const variants = (start.sweep as { variants?: SweepVariant[] } | undefined)?.variants ?? [];
  const plans = (start.plans as Record<string, PlannedStep[]> | undefined) ?? undefined;
  if (variants.length) {
    const part = (v: SweepVariant): RunState => ({ bidsDir, outputDir: v.output_dir, runs: [...runs], steps: [], outputs: [], warnings: [], memory, variant: v.name, plans: v.plans });
    return {
      bidsDir, outputDir: variants[0].output_dir, runs, steps: [], outputs: [], warnings: [], memory,
      sources: variants.map((v) => ({ deriv: v.output_dir, name: v.name, state: part(v) })),
    };
  }
  const outputDir = String(start.output_dir ?? "");
  // A variant's run: its pipeline's name (the section's).
  return { bidsDir, outputDir, runs, steps: [], outputs: [], warnings: [], memory, variant: variantName(vfs, outputDir), plans };
}

/** A sweep variant's own state, from an event of its folder (the view's combined state apart). */
function applyPart(vfs: Vfs, p: RunState, event: RunEvent): void {
  const run = String(event.run ?? "");
  switch (event.event) {
    case "step_started":
      p.steps.push({ run, step: String(event.step), label: String(event.label ?? event.what ?? event.step), what: event.what ? String(event.what) : undefined, started: event.time });
      break;
    case "step_cached": {
      const found = cachedStep(vfs, p.outputDir, run, String(event.step));
      p.steps.push({ run, step: String(event.step), label: String(event.label ?? event.step), started: event.time, cached: true, seconds: 0, was: found.seconds });
      for (const o of found.outputs) if (!p.outputs.some((x) => x.path === o.path)) p.outputs.push(o);
      break;
    }
    case "step_finished": {
      const step = [...p.steps].reverse().find((x) => x.run === run && x.step === event.step && x.seconds === undefined);
      if (step) {
        step.seconds = Number(event.seconds ?? event.time - step.started);
        step.label = String(event.label ?? step.label);
      }
      break;
    }
    case "output":
      p.outputs.push(event as unknown as Output);
      break;
    case "run_done":
      (p.done ??= {})[run] = { ok: Boolean(event.ok), error: event.error ? String(event.error) : undefined };
      p.running = p.running?.filter((r) => r !== run);
      for (const step of p.steps) if (step.run === run && step.seconds === undefined) Object.assign(step, { failed: !event.ok, seconds: 0 });
      break;
  }
}

/** A step a run will take, from its plan (`run_started`'s `plans`). */
export interface PlannedStep {
  step: string;
  label: string;
  /** A step the scan's header decides: when it runs. */
  only_when?: string | null;
}

export interface RunState {
  bidsDir: string;
  outputDir: string;
  runs: string[];
  steps: Step[];
  outputs: Output[];
  warnings: string[];
  finished?: { ok: boolean; error?: string; methods?: string; seconds: number; stopped?: boolean };
  /** Read back from a derivatives folder (results.ts) rather than followed as a run. */
  saved?: boolean;
  /** Each run's end (`run_done`), by run. */
  done?: Record<string, { ok: boolean; error?: string }>;
  /** Each run's steps to come (`run_started`), by run: a run going shows them all from its start. */
  plans?: Record<string, PlannedStep[]>;
  /** Each run's estimated peak memory (`run_started`), and what it took, by run. */
  memory?: Record<string, number>;
  peaks?: Record<string, number>;
  /** Runs still running (results read back while `qsmxt run` writes them): not failed. */
  running?: string[];
  /**
   * Which variant of the pipeline these results are (a sweep's), when there are several: results
   * are keyed by dataset, variant and run. Undefined for a plain run.
   */
  variant?: string;
  /**
   * A dataset's results sets shown together (the Dataset view): each folder and its pipeline's
   * name, the steps and outputs tagged with theirs (`source`). Undefined: one, `outputDir`.
   */
  sources?: { deriv: string; name: string; state?: RunState }[];
}

/** Outputs a viewer shows as the run goes. */
const SHOWN = new Set(["magnitude", "mask", "field", "chi", "phase", "relaxometry", "swi"]);

export interface RunViewHost {
  vfs: Vfs;
  /** Opens a file: text in the editor, or (`"view"`) rendered. */
  openFile(path: string, mode?: "view"): void;
  download(dir: string): void;
  /** Downloads one run's outputs and records (of several). */
  downloadRun?(state: RunState, run: string): void;
  /** The run's state changed (for the activity indicator and the end-of-run toast). */
  changed(state: RunState): void;
  /** Edits the run's mask in the TUI (its configuration loaded) with the Mask preview on the run. */
  tuneMask?(state: RunState, run: string): void;
  /** Opens the TUI on a Reconstruction section (by its name in the TUI's sidebar). */
  tuiSection?(section: string): void;
  /** A short note for the user. */
  note?(text: string): void;
  /** Runs `runs` of these results again, with the same settings, a process per run. */
  rerun?(state: RunState, runs: string[]): void;
  /** What the custom masks' list needs (custommasks.ts). */
  masks?: CustomMaskHost;
  /** Shows a folder in the Files list. */
  reveal?(path: string): void;
  /** The dataset's runs (`qsmxt validate`), for the Table tab. */
  report?(bids: string): import("./recognise.ts").ValidateReport | undefined;
  /** A tile's slice cut elsewhere (qsmxt web): the grid reads no volumes. */
  slice?(path: string, plane: Plane, fraction: number, mask?: string, outline?: boolean): Promise<NativeSlice>;
  /** Saves bytes as a file (the Analysis tab's exports); refused when downloads are off. */
  save?(bytes: Uint8Array, name: string, type: string): void;
  /** Shows the run's log (its job's tab, or the terminal), while it is followed. */
  /** Run pipeline… on runs `runs` of dataset `bids` (the table's ticked rows), its menu at `anchor`. */
  runOn?(bids: string, runs: string[], anchor: HTMLElement): void;
  /** Each event this (followed) run handles, passed on (to its Dataset tab, which follows it too). */
  mirror?(event: RunEvent): void;
  /** Never shown (its Dataset tab shows the run): it keeps the run's state, reads no images. */
  offscreen?: boolean;
  /** `qsmxt <args>`, quietly (pipelines show, for the Overview and Pipeline tabs). */
  quiet?(args: string[], urgent?: boolean): Promise<{ code: number; stdout: string; stderr?: string }>;
  /** `qsmxt <args>` quietly, uncached (a command that changes something). */
  quietOnce?(args: string[]): Promise<{ code: number; stdout: string; stderr?: string }>;
  /** A note with an action ("Re-run compare"). */
  noteAction?(text: string, label: string, run: () => void): void;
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
  /** Whether files may be written (the server's policy): the README tab's Edit. */
  canWrite?: boolean;
  /** Stops the run (its job), asked first. */
  stop?(): void;
  showLog?(): void;
  /** View dataset on run `run`'s inputs. */
  viewInputs?(bids: string, run: string): void;
}

/**
 * What an output is, for the details strip under the timeline while it is selected: a sentence,
 * and the TUI section whose settings shape it. Masks a later step makes from the brain mask say
 * so; the brain mask itself is the Masking step's, which its Tune button edits.
 */
function explain(o: Output): [string, string | undefined] | undefined {
  const by: Record<string, Record<string, [string, string | undefined]>> = {
    mask: {
      mask: ["The brain mask, made by the Masking settings (Tune edits them, with a live preview).", "Masking"],
      unwrap: ["The brain mask, less the voxels whose phase could not be fitted reliably.", "Field map"],
      bgremove: ["The brain mask, eroded by background-field removal.", "Background"],
      invert: ["Where χ is computed: background-field removal's mask.", "Background"],
      reference: ["Where χ is computed: background-field removal's mask.", "Background"],
    },
    phase: { scale_phase: ["Each echo's phase, scaled to radians.", undefined] },
    magnitude: {
      scale_phase: ["Each echo's magnitude, as acquired.", undefined],
      inhomog: ["Each echo's magnitude, corrected for receive-coil inhomogeneity (used for masking).", "Masking"],
      magnitude: ["The echoes' magnitudes combined (root sum of squares).", "Magnitude"],
      unwrap: ["The magnitude the field map was fitted with.", "Field map"],
    },
    field: {
      unwrap: [o.units === "Hz" ? "The total field (Hz): every echo's phase combined, unwrapped." : "The total field in ppm of the main field.", "Field map"],
      bgremove: ["The local field: the total field less the background field from outside the brain mask.", "Background"],
    },
    chi: {
      invert: ["Susceptibility from dipole inversion, before referencing.", "Inversion"],
      reference: ["The susceptibility (χ) map, referenced: QSMxT's main result.", "Reference"],
    },
  };
  return by[o.kind]?.[o.step ?? ""];
}

const NIFTI = /\.nii(\.gz)?$/i;


/** The χ map among a run's outputs: the published one, else the last. */
export function chiMap(state: RunState, run?: string): Output | undefined {
  const chis = state.outputs.filter((o) => o.kind === "chi" && NIFTI.test(o.path) && (!run || o.run === run));
  return chis.filter((o) => o.published).pop() ?? chis.pop();
}

/** Outputs shown as one row: one file, or one per echo. */
interface OutputGroup {
  key: string;
  label: string;
  outputs: Output[];
}

/** The echo a file is of (`_echo-3_`), if any. */
function echoOf(path: string): number | undefined {
  const m = path.split("/").pop()!.match(/_echo-(\d+)/);
  return m ? Number(m[1]) : undefined;
}

/**
 * Of one output's files (one per echo, or one), the one of echo `echo`; a run with fewer echoes:
 * its nearest (past its last: its last). Exported for the grid's tiles (qcgrid.ts).
 */
export function nearestEcho(files: Output[], echo: number | undefined): Output | undefined {
  const echoed = files.filter((o) => echoOf(o.path) !== undefined).sort((a, b) => echoOf(a.path)! - echoOf(b.path)!);
  if (!echoed.length) return files[0];
  const want = echo ?? 1;
  return echoed.reduce((best, o) => (Math.abs(echoOf(o.path)! - want) < Math.abs(echoOf(best.path)! - want) ? o : best));
}

/**
 * A step's outputs as rows: the files of one label that differ only by echo become one row; other
 * files sharing a label are told apart (by units, then by the file's `desc-`), so no label shows
 * twice.
 */
function groupOutputs(outputs: Output[]): OutputGroup[] {
  const byLabel = new Map<string, Output[]>();
  for (const o of outputs) byLabel.set(o.label, [...(byLabel.get(o.label) ?? []), o]);
  const groups: OutputGroup[] = [];
  for (const [label, list] of byLabel) {
    const echoes = list.map((o) => echoOf(o.path));
    if (list.length === 1 || echoes.every((e) => e !== undefined)) {
      list.sort((a, b) => (echoOf(a.path) ?? 0) - (echoOf(b.path) ?? 0));
      groups.push({ key: `${list[0].step}:${label}`, label, outputs: list });
      continue;
    }
    const units = new Set(list.map((o) => o.units ?? ""));
    for (const o of list) {
      const desc = o.path.split("/").pop()!.match(/_desc-([A-Za-z0-9]+)/)?.[1];
      const tell = units.size === list.length && o.units ? o.units : desc ?? o.path.split("/").pop()!.replace(/\.nii(\.gz)?$/, "");
      groups.push({ key: `${o.step}:${o.path}`, label: `${label} (${tell})`, outputs: [o] });
    }
  }
  return groups;
}

/** The colours of the masks drawn over an image, in the order they are turned on. */
const MASK_COLOURS = ["red", "green", "blue", "violet", "warm"];

type Tab = "overview" | "images" | "pipeline";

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
  readonly state: RunState;
  private readonly viewer = layeredView();
  private readonly head = el("div", "run-head");
  private readonly errors = el("div", "run-errors");
  private readonly tabs = el("div", "run-tabs");
  private readonly panels: Record<Tab, HTMLElement> = { overview: el("div", "run-tab-panel"), images: el("div", "run-images"), pipeline: el("div", "run-tab-panel") };
  private tab: Tab = "images";
  /** The Grid tab shows every run (`grid`) or one run's images and steps (`detail`). */
  private mode: "grid" | "detail" = "detail";
  private readonly gridBox = el("div", "run-grid");
  /** The grid (or, a run shown, its viewer in its place) above the table. */
  private readonly gridArea = el("div", "run-grid-area");
  /** "← All runs" in the top panel's corner while one run is shown. */
  private readonly detailBack = el("button", "run-head-button run-detail-back", "← All runs");
  private mainEl: HTMLElement = el("div");
  private readonly body = el("div", "run-body");
  private grid: QcGrid | undefined;
  /** What the grid was made from (runs, outputs, finished): it is made again when that changes. */
  private gridSig = "";
  /** The run the Pipeline tab shows (several runs), else every run. */
  private pipelineRun: string | undefined;
  /** The steps as a timeline, each with the outputs it made under it. */
  private readonly timeline = el("ol", "run-timeline");
  private readonly followBox = el("input");
  /** The echo picked in each group of per-echo outputs (by group key). */
  private readonly echoes = new Map<string, number>();
  private readonly caption = el("div", "run-caption");
  private readonly captionText = el("span", "run-caption-text");
  private readonly stage = el("div", "run-stage");
  /** In the viewer's place when there is nothing to show (a file this run does not have). */
  private readonly stageNote = el("div", "run-stage-note");
  /** The masks' look over the image: shown or not, and how strongly. */
  private readonly maskControl = new MaskControl("qsmxt-run-mask", { visible: true, opacity: 0.35 }, () => this.applyMask());
  private readonly look = new ViewerLook(() => this.applyLook());
  private readonly maskButton: CustomMaskButton | undefined;
  /** Which runs the Grid and Table show (in a run's detail: the run picker instead). */
  /** The Data view's table under the grid (its rows filter, sort and select the tiles). */
  private table: DatasetView | undefined;
  private tableSig = "";
  /** The runs table's state (selection, ticks, filters, sort), kept across tables. */
  private readonly tableUi = tableUi();
  /** The runs the table shows (in its order), and those selected in it. */
  private tableRuns: string[] | undefined;
  /** The runs chosen in the table (its selection is the one truth), and those the view shows. */
  private get tableChosen(): string[] {
    return this.table?.selection ?? [];
  }
  private viewSig = "";
  private readonly dataBox = el("div", "run-data");
  private readonly gridPane = el("div", "run-data-grid");
  private readonly tablePane = el("div", "run-data-table");
  private readonly splitter = el("div", "run-data-split");
  private readonly chosenNote = el("div", "run-data-chosen");
  /** The mask layers' indices in the viewer. */
  private maskLayers: number[] = [];
  /** Redraws asked for (the newest one draws). */
  private redraws = 0;
  private following = true;
  private base: Output | undefined;
  /** The masks drawn over the image, in the order they were turned on. */
  private masks: Output[] = [];
  /** Outputs side by side (Ctrl/Shift-click, or ⇆), when there are two or more. */
  private compared: Output[] = [];
  private compare: CompareView | undefined;
  private readonly probe: Probe | undefined;

  /** The run (subject, session, acquisition) shown, when there are several. */
  private selected: string | undefined;
  /** The timeline's rows as last made, by step, with what they showed. */
  private pickerStatuses = "";
  /** Under the timeline: what the selected output is (nothing when it has nothing to say). */
  private readonly details = el("div", "run-details");
  /** The output picked last (or shown by the run), which the details strip explains. */
  private selectedOutput: Output | undefined;

  /** A run as it happens (its `run_started` event), or results read back from disk (results.ts). */
  constructor(private readonly host: RunViewHost, start: RunEvent | RunState) {
    this.state = "event" in start ? liveState(host.vfs, start) : start;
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
    this.errors.hidden = true;
    this.element.append(this.head, this.errors, this.panels.overview, this.panels.images, this.panels.pipeline);
    if (this.viewer.niivue) {
      this.probe = new Probe(this.viewer.niivue, {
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
    if (this.state.saved) {
      this.renderSteps();
      this.finish();
    }
  }

  /** The Images tab: the viewer with its caption, and the steps with their outputs. */
  private buildImages(): void {
    const side = el("div", "run-side");
    const head = el("div", "run-side-head");
    const follow = el("label", "run-follow");
    follow.title = "Show each output as the run writes it";
    this.followBox.type = "checkbox";
    this.followBox.checked = true;
    this.followBox.addEventListener("change", () => { this.following = this.followBox.checked; });
    follow.append(this.followBox, el("span", "switch"), el("span", "", "Follow the run"));
    head.append(el("h3", "", "Steps and outputs"), follow);
    if (this.state.saved) follow.hidden = true;
    this.details.hidden = true;
    side.append(this.showingBox, head, this.timeline, this.details);
    const main = el("div", "run-main");
    this.maskControl.element.hidden = true;
    this.caption.append(this.captionText, this.maskControl.element);
    this.stageNote.hidden = true;
    this.stage.append(this.viewer.element, this.stageNote);
    main.append(this.caption, this.stage);
    // The grid takes the viewer's place; the steps sidebar stays (it chooses what the tiles show).
    this.mainEl = main;
    this.body.append(this.gridBox, side);
    this.compareBar.hidden = true;
    this.panels.images.append(this.compareBar, this.body);
    this.gridArea.hidden = true;
  }

  /** Every run's tile (qcgrid.ts); a click opens that run here. */
  private showGrid(): void {
    this.leaveAnalysis();
    this.renderTable();
    const sig = `${this.state.runs.join()}|${this.state.outputs.length}|${!!this.state.finished}|${!!this.table}`;
    if (!this.grid || sig !== this.gridSig) {
      this.grid?.dispose();
      this.grid = new QcGrid({
        vfs: this.host.vfs, open: (run) => this.openDetail(run), slice: this.host.slice, sidebar: true, extraOutputs: (run) => this.inputsOf(run),
        sourceName: (deriv) => this.state.sources?.find((x) => x.deriv === deriv)?.name,
        runs: () => this.gridRuns(),
        hover: (run) => this.table?.highlight(run),
        context: (run, anchor, at) => this.runContext(run, anchor, at),
        status: (run) => runStatus(this.activeState(), run),
        ...(this.table ? { select: (run: string, mode: "only" | "toggle" | "range") => this.table?.choose(run, mode) } : {}),
      }, this.state);
      this.gridSig = sig;
      this.gridArea.replaceChildren(this.grid.element, this.chosenNote);
      this.grid.markSelected(this.tableChosen);
    }
    this.mode = "grid";
    this.viewSig = "";
    this.leaveCompare();
    this.gridPane.dataset.mode = "grid";
    // Every row's tiles: none chosen (← All runs, Esc, Clear).
    if (this.tableChosen.length > 0) this.table?.clearSelection();
    this.syncGrid();
    this.gridArea.hidden = false;
    this.mainEl.hidden = true;
    this.detailBack.hidden = true;
    this.body.hidden = false;
    this.renderSteps();
    if (this.tab !== "images") this.showTab("images");
    this.renderHead();
  }

  /**
   * The Pipeline tab, for the active reconstruction: its header (name, kind, when, how long, QSMxT's
   * version, the run it is planned on), its graph (as the run drew it, else as planned), its
   * settings against QSMxT's defaults, its methods text (provisional while it runs), and the
   * steps' times and memory. With the inputs active: QSMxT defaults' planned pipeline.
   */
  private renderPipeline(): void {
    const token = ++this.pipelineToken;
    const s = this.state;
    const st = this.activeState();
    const run = this.pipelineRun ?? (this.tableChosen.length === 1 ? this.tableChosen[0] : undefined) ?? this.selected ?? s.runs[0];
    const note = (t: string) => this.host.note?.(t);
    const quiet = this.host.quiet;
    const going = !st.saved && !st.finished;
    const config = `${st.outputDir}/pipeline_config.toml`;
    // Without `qsmxt pipelines show` (or a recorded configuration): the run's own files alone.
    if (!quiet || (this.activeSource !== "" && !this.host.vfs.exists(config))) {
      const box = el("div", "run-pipeline-tab");
      box.append(pipelinePanel(this.host.vfs, st, s.runs.length > 1 ? run : undefined), methodsPanel(this.host.vfs, st, note));
      this.panels.pipeline.replaceChildren(box);
      return;
    }
    // The tab in front: its answer ahead of the Overview's background ones.
    const host = { quiet: (args: string[]) => quiet(args, true), note: (t: string) => note(t), actions: () => [] as MenuEntry[] };
    if (this.activeSource === "") {
      const view = new PipelineView(host, "qsmxt-defaults", s.bidsDir, undefined, { run, note: `No reconstruction chosen (Inputs): QSMxT defaults' pipeline, planned on ${runLabel(run ?? "")}. Choose a reconstruction in the Data tab's Showing list to see its own.` });
      this.panels.pipeline.replaceChildren(view.element);
      return;
    }
    const recon = this.recons().find((r) => r.deriv === st.outputDir);
    const steps = stepsSide(this.host.vfs, st, s.runs.length > 1 ? run : undefined);
    const extra = el("section", "pipeline-view-steps");
    extra.append(el("h3", "", "Steps and memory"), steps);
    const version = (() => {
      try {
        const d = JSON.parse(new TextDecoder().decode(this.host.vfs.readFile(`${st.outputDir}/dataset_description.json`))) as { GeneratedBy?: { Name?: string; Version?: string }[] };
        return d.GeneratedBy?.find((g) => /qsmxt/i.test(g.Name ?? ""))?.Version;
      } catch {
        return undefined;
      }
    })();
    void whenRan(this.host.vfs, st.outputDir, recon?.seconds ?? 0).then((w) => {
      if (token !== this.pipelineToken) return;
      const when = going ? "running now" : w ? `ran ${clock(w.start)}${w.approx ? " (approx.)" : ""}` : "";
      const facts = [[when, recon?.seconds ? seconds(recon.seconds) : "", version ? `QSMxT ${version}` : "", run ? `planned on ${runLabel(run)}` : ""].filter(Boolean).join(" · ")];
      const view = new PipelineView(host, config, s.bidsDir, undefined, {
        run, title: recon?.name ?? st.variant ?? "QSMxT results", kind: recon?.kind, facts,
        graph: graphBox(this.host.vfs, st, s.runs.length > 1 ? run : undefined),
        methods: methodsPanel(this.host.vfs, st, note), extra,
      });
      this.panels.pipeline.replaceChildren(view.element);
    });
  }

  private pipelineToken = 0;

  /** One run's images and steps, from the grid (or a link to that run). */
  openDetail(run?: string): void {
    this.leaveAnalysis();
    this.mode = "detail";
    const fromGrid = !this.gridArea.hidden;
    // One run: its viewer alone (several runs' panes, if shown, go).
    this.leaveCompare();
    this.gridPane.dataset.mode = "single";
    this.gridArea.hidden = true;
    this.mainEl.hidden = false;
    this.detailBack.hidden = this.state.runs.length < 2;
    this.body.hidden = false;
    if (this.tab !== "images") this.showTab("images");
    if (run && run !== this.selected) this.select(run);
    // The table's row: this run's alone.
    const shown = run ?? this.selected;
    this.viewSig = shown ?? "";
    if (this.table && shown && (this.tableChosen.length !== 1 || this.tableChosen[0] !== shown)) this.table.choose(shown, "only", true);
    // From the grid: what its tiles showed, of this run.
    const col = fromGrid ? this.grid?.choice.columns[0] : undefined;
    const target = run ?? this.selected;
    if (col?.label && target) {
      const o = nearestEcho([...this.inputsOf(target), ...this.state.outputs].filter((x) => x.run === target && x.label === col.label && NIFTI.test(x.path) && (x.input || !col.source || this.srcOf(x) === col.source)), col.echo);
      if (o) this.show(o);
    }
    this.renderHead();
    this.renderSteps();
    this.shown();
  }

  private showTab(tab: Tab): void {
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
    if (tab === "images" && this.comparing.length >= 2 && this.topView === "images" && !this.viewSig.startsWith("cmp:")) this.showCompareImages();
    if (tab === "images") {
      if (this.mode === "grid") return;
      else this.shown();
    }
  }

  /** The header: the dataset, the run selector, how it went, Download. */
  private renderHead(): void {
    const s = this.state;
    const path = s.bidsDir || s.outputDir;
    const name = el("button", "run-head-name", path.replace(/^\/data\/?/, "").split("/").pop() || path);
    name.type = "button";
    name.title = `${shownPaths(path)}\nClick: copy the path, or show it in Files`;
    name.addEventListener("click", () => popupMenu(name, [
      ["Copy the path", () => void navigator.clipboard?.writeText(shownPaths(path)).then(() => this.host.note?.("Path copied"), () => this.host.note?.("Could not copy"))],
      ...(this.host.reveal ? [["Show in Files", () => this.host.reveal?.(path)] as MenuEntry] : []),
    ]));
    // The table picks the run (no run picker; [ and ] still step through them).
    const parts: HTMLElement[] = [name, this.tabs];
    if (s.variant && !s.sources) parts.splice(1, 0, el("span", "run-badge", s.variant));
    const statuses = s.runs.map((r) => runStatus(s, r));
    const failed = statuses.filter((x) => x === "failed").length;
    const done = statuses.filter((x) => x === "done").length;
    let verdict = "";
    if (s.finished?.stopped && !s.saved) verdict = `${s.finished.error === "Stopped by you" ? "Stopped by you" : "Stopped"}${s.runs.length > 1 && done ? ` · ${done} of ${s.runs.length} done` : ""}`;
    else if (s.finished && !s.saved) verdict = s.runs.length > 1 ? `${done} of ${s.runs.length} done${failed ? ` · ${failed} failed` : ""} · ${seconds(s.finished.seconds)}` : s.finished.ok ? `Done in ${seconds(s.finished.seconds)}` : "Failed";
    else if (!s.finished) verdict = s.runs.length > 1 ? `${done} of ${s.runs.length} done` : "Running…";
    if (verdict && !s.saved) parts.push(el("span", `run-verdict ${failed ? (done ? "partial" : "failed") : s.finished ? "ok" : ""}`, verdict));
    // The run shown's memory: estimated, and what it took (quietly).
    const run = this.selected ?? s.runs[0];
    const est = run ? s.memory?.[run] : undefined;
    const peak = run ? s.peaks?.[run] : undefined;
    if ((est || peak) && !s.saved) parts.push(el("span", "run-memory", [est ? `est. ${gb(est)}` : "", peak ? `took ${gb(peak)}` : ""].filter(Boolean).join(" · ")));
    parts.push(el("span", "run-head-gap"));
    // The grid's own controls (plane, slice, window, outline): on the Grid alone.
    if (this.grid && this.mode === "grid" && this.tab === "images" && this.topView === "images" && !this.gridArea.hidden) parts.push(this.grid.controls);
    const failedRuns = s.runs.filter((r) => runStatus(s, r) === "failed");
    if (failedRuns.length && (s.finished || s.saved) && this.host.rerun && !s.sources) {
      const label = s.finished?.stopped ? (s.runs.length > 1 ? `Re-run (${failedRuns.length})` : "Re-run") : `Re-run failed (${failedRuns.length})`;
      const again = el("button", "run-head-button", label);
      again.type = "button";
      again.title = `Run ${failedRuns.map(runLabel).join(", ")} again, with the same settings`;
      again.addEventListener("click", () => this.host.rerun?.(s, failedRuns));
      parts.push(again);
    }
    const live = this.liveControls ?? (!s.saved ? this.host : undefined);
    if (live?.showLog) {
      const log = el("button", "run-head-button", "Show log");
      log.type = "button";
      log.title = "The run's output, in its log tab";
      log.addEventListener("click", () => live.showLog?.());
      parts.push(log);
    }
    if (live?.stop && (this.liveParts.size || !s.finished)) {
      const stop = el("button", "run-head-button danger", "Stop");
      stop.type = "button";
      stop.title = "Stop this run (asked first)";
      stop.addEventListener("click", () => void ask("Stop this run? Its runs that have finished keep their results; the others stop where they are.", { confirm: "Stop", danger: true }).then((yes) => yes && live.stop?.()));
      parts.push(stop);
    }
    if (this.maskButton && !s.sources) {
      this.maskButton.render();
      parts.push(this.maskButton.element);
    }

    if (s.sources?.length) {
      const download = el("button", "run-head-button", "Download ▾");
      download.type = "button";
      download.setAttribute("aria-haspopup", "menu");
      download.addEventListener("click", () => {
        const items: MenuEntry[] = [];
        const active = s.sources?.find((x) => x.deriv === this.activeSource) ?? s.sources![0];
        if (run && this.host.downloadRun) {
          items.push([`This run (${runLabel(run)}, all pipelines)`, () => { for (const src of s.sources ?? []) if (s.steps.some((x) => x.run === run && this.srcOf(x) === src.deriv)) this.host.downloadRun?.({ ...s, outputDir: src.deriv }, run); }]);
          items.push([`${active.name} · this run`, () => this.host.downloadRun?.({ ...s, outputDir: active.deriv }, run)]);
        }
        items.push([`${active.name} · all runs`, () => this.host.download(active.deriv)]);
        popupMenu(download, items);
      });
      parts.push(download);
    } else if (s.outputDir && s.finished) {
      const download = el("button", "run-head-button", "Download ▾");
      download.type = "button";
      download.setAttribute("aria-haspopup", "menu");
      download.addEventListener("click", () => {
        const items: [string, () => void][] = [];
        if (run && this.host.downloadRun && s.runs.length > 1) items.push([`This run (${runLabel(run)})`, () => this.host.downloadRun?.(s, run)]);
        items.push([s.runs.length > 1 ? `All runs (${s.runs.length})` : `Results (${runLabel(run ?? "")})`, () => this.host.download(s.outputDir)]);
        popupMenu(download, items);
      });
      parts.push(download);
    }
    this.head.replaceChildren(...parts);
    // Pipeline, Analysis and Methods: only with results (a run going: its planned graph and
    // methods text from the start).
    const going = !s.saved && !s.finished;
    // Overview: a dataset's (its reconstructions); Pipeline: with results, a run going, or a dataset.
    for (const b of this.tabs.querySelectorAll<HTMLButtonElement>('.run-tab[data-tab="overview"]')) b.hidden = !s.bidsDir || !s.sources || !s.saved;
    for (const b of this.tabs.querySelectorAll<HTMLButtonElement>('.run-tab[data-tab="pipeline"]')) b.hidden = !s.steps.length && !going && !s.sources;
    // Why each failed run failed (or the run as a whole, without per-run events).
    // The active reconstruction's (a dataset's view; none on the Overview, which lists them all).
    const es = s.sources && s.saved ? this.activeState() : s;
    const errors = this.tab === "overview" ? [] : es.runs.map((r) => [r, es.done?.[r]?.error] as const).filter(([, e]) => e);
    const lines = errors.map(([r, e]) => el("p", "run-error", `${runLabel(r)}: ${e}`));
    if (!errors.length && s.finished && !s.finished.ok && s.finished.error) lines.push(el("p", "run-error", s.finished.error));
    this.errors.hidden = !lines.length;
    if (lines.length > 3) {
      const box = el("details", "run-error-box");
      box.append(el("summary", "", `${lines.length} runs failed`), ...lines);
      this.errors.replaceChildren(box);
    } else this.errors.replaceChildren(...lines);
  }

  /**
   * Shows run `run`, with the same kind of output as before (the same step and name, and echo),
   * and the same masks over it, so runs can be flicked through to compare.
   */
  private select(run: string): void {
    if (run === this.selected) return;
    const base = this.sameIn(run, this.base);
    const masks = this.masks.map((m) => this.sameIn(run, m)).filter((m): m is Output => !!m);
    this.selected = run;
    // The table follows (its row alone), while one run is shown above it.
    if (this.table && this.mode === "detail" && (this.tableChosen.length !== 1 || this.tableChosen[0] !== run)) {
      this.viewSig = run;
      this.table.choose(run, "only", true);
    }
    this.following = false;
    this.followBox.checked = false;
    this.leaveCompare();
    this.base = base;
    this.masks = masks;
    const shown = base ?? chiMap(this.state, run) ?? [...this.state.outputs].reverse().find((o) => o.run === run && NIFTI.test(o.path) && SHOWN.has(o.kind));
    if (shown) this.show(shown);
    else {
      // Nothing of this run yet: the viewer shows nothing rather than another run's image.
      this.base = this.selectedOutput = undefined;
      this.masks = [];
      this.maskLayers = [];
      this.maskControl.element.hidden = true;
      this.viewer.set([]);
      const waiting = !this.state.saved && !this.state.finished && runStatus(this.state, run) === "queued";
      this.captionText.textContent = `${runLabel(run)}: ${waiting ? "waiting to start" : "nothing to show for this run"}.`;
      this.viewer.element.hidden = true;
      this.stageNote.hidden = false;
      this.stageNote.replaceChildren(el("span", "", waiting ? "Waiting to start." : "Nothing to show for this run: choose an output in the sidebar."));
    }
    this.renderHead();
    if (this.tab === "pipeline") this.showTab("pipeline");
    this.renderSteps();
  }

  /** Reconstructions whose runs the user asked to see all of (Show all). */
  private readonly showAllRuns = new Set<string>();

  /**
   * The runs the table (and so the grid and Processing) shows: a run going, its runs; a
   * reconstruction active, the runs it has results for ("2 of 4 runs have results · Show all");
   * the inputs, every run.
   */
  private applyRunsFilter(): void {
    const table = this.table;
    if (!table) return;
    const s = this.state;
    if (this.liveRuns.size) {
      const runs = [...this.liveRunKeys];
      if (runs.length && runs.length < s.runs.length) table.restrictTo(runs, `Showing the ${runs.length} run${runs.length === 1 ? "" : "s"} in this run`);
      return;
    }
    const deriv = this.activeSource;
    if (!s.sources || !deriv || this.showAllRuns.has(deriv)) return table.restrictTo(undefined);
    const part = this.activeState();
    const have = s.runs.filter((r) => part.steps.some((x) => x.run === r));
    if (!have.length || have.length === s.runs.length) return table.restrictTo(undefined);
    table.restrictTo(have, `${have.length} of ${s.runs.length} runs have results`, () => {
      this.showAllRuns.add(deriv);
    });
  }

  /** [ and ]: the previous or next run of those the table shows (its row chosen). */
  private stepRun(delta: number): void {
    const runs = this.tableRuns ?? this.state.runs;
    if (!runs.length) return;
    const at = runs.indexOf(this.selected ?? "");
    const next = runs[(at + delta + runs.length) % runs.length];
    if (this.table) this.table.choose(next, "only");
    else this.select(next);
  }

  /** Opens the section of results folder `deriv` (View results), on its χ map. */
  showSource(deriv: string): void {
    if (deriv !== "" && !this.state.sources?.some((x) => x.deriv === deriv)) return;
    this.setActive(deriv);
    if (deriv === "") {
      // The inputs: the last echo's magnitude on every tile (or the viewer).
      const run = this.selected ?? this.state.runs[0];
      const magnitude = run ? this.inputsOf(run).filter((o) => o.label === "Magnitude (input)").pop() : undefined;
      if (this.mode === "grid" && this.grid && magnitude) this.grid.setOutput(magnitude.label, echoOf(magnitude.path), "");
      else if (magnitude) this.show(magnitude);
      this.renderSteps();
      return;
    }
    const chi = chiMap(this.activeState(), this.selected);
    if (this.mode === "grid" && this.grid && chi) this.grid.setOutput(chi.label, undefined, deriv);
    else if (chi) this.show(chi);
    this.renderSteps();
  }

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

  /** The output of run `run` like `o` (the same step, name, echo and units). */
  private sameIn(run: string, o: Output | undefined): Output | undefined {
    if (!o) return undefined;
    const like = o.input
      ? this.inputsOf(run).filter((x) => x.label === o.label)
      : this.state.outputs.filter((x) => x.run === run && x.step === o.step && x.label === o.label && x.units === o.units && this.srcOf(x) === this.srcOf(o));
    return nearestEcho(like, echoOf(o.path));
  }

  get niivue(): View["niivue"] {
    return this.viewer.niivue;
  }

  /** Never shown (a run followed in its Dataset tab): disposed when its run ends. */
  get offscreen(): boolean {
    return !!this.host.offscreen;
  }

  /** The output shown (or picked last). */
  get current(): Output | undefined {
    return this.base ?? this.selectedOutput;
  }

  shown(): void {
    this.viewer.shown?.();
    this.compare?.shown();
  }

  private readonly onKey: (event: KeyboardEvent) => void;
  private tabTimer: ReturnType<typeof setTimeout> | undefined;
  private overview: OverviewPanel | undefined;

  dispose(): void {
    document.removeEventListener("keydown", this.onKey);
    this.probe?.dispose();
    this.grid?.dispose();
    this.compare?.dispose();
    this.overview?.dispose();
    this.viewer.dispose?.();
  }

  /**
   * The process ended without the run's end (`run_finished`): stopped by the user (`stopped`),
   * or killed or crashed. The run ends here as stopped, its unfinished steps with it.
   */
  ended(stopped: boolean): void {
    if (this.state.finished) return;
    const last = Math.max(0, ...this.state.steps.map((x) => x.started + (x.seconds ?? 0)));
    for (const step of this.state.steps) if (step.seconds === undefined) step.stopped = true;
    for (const run of this.state.runs) {
      if (this.state.done?.[run]) continue;
      if (this.state.steps.some((x) => x.run === run)) (this.state.done ??= {})[run] = { ok: false, error: stopped ? "Stopped by you" : "It stopped" };
    }
    this.handle({ event: "run_finished", time: last, ok: false, stopped: true, error: stopped ? "Stopped by you" : "QSMxT stopped before the run finished" } as RunEvent);
  }

  handle(event: RunEvent): void {
    const s = this.state;
    // A sweep: the event's variant (its folder), whose own state follows it too.
    const part = s.sources?.length && (!s.saved || this.liveParts.has(String(event.output_dir))) && typeof event.output_dir === "string" ? s.sources.find((x) => x.deriv === event.output_dir) : undefined;
    if (part?.state) applyPart(this.host.vfs, part.state, event);
    const source = part?.deriv;
    switch (event.event) {
      case "step_started":
        // Its name (the stage's, as the run record has it), and what it is doing, for a status line.
        s.steps.push({ run: String(event.run), step: String(event.step), label: String(event.label ?? event.what ?? event.step), what: event.what ? String(event.what) : undefined, started: event.time, source });
        break;
      case "step_cached": {
        // Its outputs, from the run's state on disk (the event lists none), shown as a step's that ran.
        const found = cachedStep(this.host.vfs, source ?? s.outputDir, String(event.run), String(event.step));
        s.steps.push({ run: String(event.run), step: String(event.step), label: String(event.label ?? event.step), started: event.time, cached: true, seconds: 0, was: found.seconds, source });
        for (const o of found.outputs) if (!s.outputs.some((x) => x.path === o.path)) s.outputs.push({ ...o, source });
        break;
      }
      case "step_finished": {
        const step = [...s.steps].reverse().find((x) => x.run === event.run && x.step === event.step && x.seconds === undefined && x.source === source);
        if (step) {
          step.seconds = Number(event.seconds ?? event.time - step.started);
          step.label = String(event.label ?? step.label);
        }
        // A pill clicked while its step ran: its output now.
        const waited = this.awaiting;
        if (waited && waited.run === event.run && waited.step === event.step && (!source || source === waited.source)) {
          const part = s.sources?.find((x) => x.deriv === waited.source)?.state ?? s;
          const made = stepOutput(part, waited.run, waited.step);
          if (made) {
            this.awaiting = undefined;
            this.show({ ...made, source: s.sources ? waited.source : undefined });
            break;
          }
        }
        // Following the run: its step's newest image, now that the step (and its files) is done.
        const done = this.following && !this.host.offscreen ? s.outputs.filter((o) => o.run === event.run && o.step === event.step && o.source === source && NIFTI.test(o.path) && SHOWN.has(o.kind)).pop() : undefined;
        if (done) this.show(done, true);
        break;
      }
      case "output": {
        if (String(event.path ?? "").endsWith("/key.json")) break;
        const output = { ...(event as unknown as Output), source };
        s.outputs.push(output);
        break;
      }
      case "warning":
      case "error":
        s.warnings.push(String(event.message));
        break;
      case "run_memory":
        (s.peaks ??= {})[String(event.run)] = Number(event.peak_bytes);
        this.renderHead();
        break;
      case "run_done": {
        const run = String(event.run);
        for (const step of s.steps) if (step.run === run && step.seconds === undefined && step.source === source) Object.assign(step, { failed: !event.ok, seconds: 0 });
        if (source) {
          // A sweep's run is done once every variant's is (failed if any failed).
          const ends = s.sources!.map((x) => x.state?.done?.[run]);
          if (ends.every((e) => e)) {
            const bad = ends.find((e) => !e!.ok);
            (s.done ??= {})[run] = { ok: !bad, error: bad?.error };
          }
        } else (s.done ??= {})[run] = { ok: Boolean(event.ok), error: event.error ? String(event.error) : undefined };
        break;
      }
      case "run_finished":
        s.finished = { ok: Boolean(event.ok), error: event.error ? String(event.error) : undefined, methods: event.methods ? String(event.methods) : undefined, seconds: event.time, stopped: event.stopped ? true : undefined };
        // A step still under way did not finish: its run failed or was stopped.
        for (const step of s.steps) if (step.seconds === undefined) Object.assign(step, { failed: true, seconds: 0 });
        // A sweep's variants end with it.
        for (const x of s.sources ?? []) {
          if (!x.state || x.state.saved) continue;
          x.state.finished = { ...s.finished };
          for (const step of x.state.steps) if (step.seconds === undefined) Object.assign(step, { failed: true, seconds: 0 });
        }
        this.finish();
        break;
    }
    // The selector's marks follow each run's state (queued → running → done).
    const statuses = s.runs.map((r) => runStatus(s, r)).join();
    if (statuses !== this.pickerStatuses) {
      this.pickerStatuses = statuses;
      this.renderHead();
    }
    this.renderSteps();
    // Pipeline and Methods: QSMxT rewrites the graph and methods text as runs finish (read again
    // once the new files have arrived).
    if ((event.event === "run_done" || event.event === "run_finished") && this.tab === "pipeline") {
      clearTimeout(this.tabTimer);
      this.tabTimer = setTimeout(() => { if (this.tab === "pipeline") this.showTab(this.tab); }, 1000);
    }
    // The Data view's table: each run's status as it goes.
    if (!s.saved || this.liveParts.size) {
      this.renderTable();
      this.table?.refresh();
    }
    this.renderProcessing(true);
    this.host.changed(s);
    this.host.mirror?.(event);
  }

  /**
   * Shows `output`: an image as the base (the masks that are on stay over it), a mask turned on
   * or off over the image.
   */
  show(output: Output, followed = false): void {
    if (!output.input && this.state.sources) this.setActive(this.srcOf(output));
    if (output.run !== this.selected && this.state.runs.length > 1) {
      // Another run's output (following a run of several): its run is the one shown now.
      if (this.base?.run !== output.run) this.base = undefined;
      this.masks = this.masks.filter((m) => m.run === output.run);
      this.selected = output.run;
      this.renderHead();
    }
    this.leaveCompare();
    this.selectedOutput = output;
    if (output.kind === "mask" && this.base) {
      // Following the run: its newest mask over the image, in place of the one before.
      if (followed) {
        this.masks = [output];
        return this.redraw();
      }
      return this.toggleMask(output);
    }
    this.base = output;
    this.redraw();
  }

  /** Turns mask `m` on or off over the image (`on`: on). */
  private toggleMask(m: Output, on?: boolean): void {
    const has = this.masks.some((x) => x.path === m.path);
    if (has && on !== true) this.masks = this.masks.filter((x) => x.path !== m.path);
    else if (!has) this.masks.push(m);
    this.selectedOutput = m;
    this.redraw();
  }

  /** The image, the masks over it, and the caption. */
  private redraw(): void {
    // The files are read first where they are kept in the browser and not read yet; a later
    // redraw supersedes one still reading.
    const token = ++this.redraws;
    // A file read once more if the first read races its writing, and given up after 60 s.
    const read = async (o: Output, overlay: boolean): Promise<Layer | undefined> => {
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const bytes = await Promise.race([this.host.vfs.load(o.path), new Promise<never>((_, no) => setTimeout(() => no(new Error("timeout")), 60_000))]);
          return { name: o.path.split("/").pop()!, bytes, ...layerStyle(o.kind, overlay) };
        } catch {
          if (attempt === 0) await new Promise((r) => setTimeout(r, 700));
        }
      }
      return undefined;
    };
    const masksOn = [...this.masks];
    void (async () => {
      const layers: Layer[] = [];
      const base = this.base && await read(this.base, false);
      if (base) layers.push(base);
      if (token !== this.redraws) return;
      // Nothing to read: said so, never an endless "loading".
      this.stageNote.hidden = !!base || !this.base;
      this.viewer.element.hidden = !base && !!this.base;
      if (this.base && !base) {
        const b = this.base;
        const n = b.input ? this.inputsOf(b.run).filter((x) => x.label === b.label).length : 0;
        const retry = el("button", "run-head-button", "Retry");
        retry.type = "button";
        retry.addEventListener("click", () => this.redraw());
        this.stageNote.replaceChildren(el("span", "", `${b.label}: not available for ${runLabel(b.run)}${n ? ` (${n} echo${n === 1 ? "" : "es"})` : ""}.`), retry);
        return;
      }
      const maskLayers: number[] = [];
      if (base) {
        for (const [i, m] of masksOn.entries()) {
          const layer = await read(m, true);
          if (!layer) continue;
          layer.colormap = MASK_COLOURS[i % MASK_COLOURS.length];
          layer.opacity = this.maskControl.opacity;
          maskLayers.push(layers.length);
          layers.push(layer);
        }
      }
      if (token !== this.redraws) return;
      this.maskLayers = maskLayers;
      this.maskControl.element.hidden = !maskLayers.length;
      if (layers.length) {
        this.viewer.set(layers);
        this.viewer.ready((nv) => this.look.apply(nv));
      }
    })();
    const masks = this.masks.length ? ` with ${this.masks.map((m, i) => `${m.label} (${MASK_COLOURS[i % MASK_COLOURS.length]})`).join(", ")}` : "";
    // Of an output per echo: which, of how many this run has.
    const b = this.base;
    const e = b && echoOf(b.path);
    const of = b && e !== undefined ? (b.input ? this.inputsOf(b.run) : this.state.outputs).filter((x) => x.run === b.run && x.label === b.label && echoOf(x.path) !== undefined).length : 0;
    this.captionText.textContent = b ? `${b.label}${e !== undefined ? ` · echo ${e} of ${of}` : ""}${masks}${b.units ? ` · ${b.units}` : ""}` : "";
    this.renderSteps();
  }

  /** The mask control's setting on every mask drawn over the image. */
  private applyMask(): void {
    const nv = this.viewer.niivue;
    if (!nv) return;
    for (const i of this.maskLayers) if (nv.volumes[i]) nv.setOpacity(i, this.maskControl.opacity);
    nv.updateGLVolume();
  }

  /** The viewer settings on every viewer shown. */
  private applyLook(): void {
    this.viewer.ready((nv) => this.look.apply(nv));
    this.compare?.eachViewer((nv) => this.look.apply(nv, this.paneplane()));
  }

  /** Several runs side by side: their panes in the grid's plane alone (else every pane as set). */
  private paneplane(): "axial" | "coronal" | "sagittal" | undefined {
    return this.viewSig.includes(",") ? this.grid?.plane ?? "axial" : undefined;
  }

  /** Ctrl/Shift-click: `o` in or out of the outputs shown side by side. */
  private toggleCompared(o: Output): void {
    if (!this.compared.length && this.base && this.base.path !== o.path) this.compared = [this.base];
    this.compared = this.compared.some((x) => x.path === o.path) ? this.compared.filter((x) => x.path !== o.path) : [...this.compared, o];
    this.showCompared();
  }

  private showCompared(): void {
    // The panes before go entirely (their viewers and DOM), never left black under new ones.
    this.dropPanes();
    if (this.compared.length < 2) {
      this.leaveCompare();
      return;
    }
    this.compare = new CompareView(this.host.vfs, this.compared.map((output) => ({ output, source: runLabel(output.run) })));
    this.viewer.element.hidden = true;
    this.stageNote.hidden = true;
    this.stage.append(this.compare.element);
    this.compare.shown();
    this.compare.eachViewer((nv) => this.look.apply(nv, this.paneplane()));
    this.captionText.textContent = `${this.compared.length} side by side · a plain click shows one again`;
    this.renderSteps();
  }

  /** Removes the side-by-side panes (viewers disposed, DOM gone), and any stray ones. */
  private dropPanes(): void {
    this.compare?.dispose();
    this.compare = undefined;
    for (const stray of this.stage.querySelectorAll(":scope > .compare-view")) stray.remove();
  }

  /** Back to one image. */
  private leaveCompare(): void {
    if (!this.compare && !this.compared.length && !this.stage.querySelector(":scope > .compare-view")) return;
    this.dropPanes();
    this.compared = [];
    this.viewer.element.hidden = false;
    this.viewer.shown?.();
  }

  /** What a process that ran every run of this view took (a run not split into processes). */
  recordPeak(bytes: number): void {
    const s = this.state;
    for (const run of s.runs) (s.peaks ??= {})[run] = Math.max(s.peaks[run] ?? 0, bytes);
    this.renderHead();
  }

  /** A click on an output: shows it (a mask on or off); with Ctrl or Shift, side by side. */
  private pick(output: Output, event?: MouseEvent): void {
    this.following = false;
    this.followBox.checked = false;
    if (event && (event.ctrlKey || event.metaKey || event.shiftKey) && NIFTI.test(output.path)) return this.toggleCompared(output);
    // Several runs chosen in the table: that output of each, side by side.
    if (this.tableChosen.length > 1 && NIFTI.test(output.path)) return this.showRuns(this.tableChosen, output);
    this.show(output);
  }

  /**
   * Runs `runs` (several rows chosen in the table) side by side above it: each a viewer of the
   * same output (`like`, else what the grid showed, else χ), crosshairs linked, one window.
   */
  private showRuns(runs: string[], like?: Output): void {
    this.leaveAnalysis();
    const fromGrid = !this.gridArea.hidden;
    const col = fromGrid ? this.grid?.choice.columns[0] : undefined;
    const fromCol = (run: string) => col?.label ? nearestEcho([...this.inputsOf(run), ...this.state.outputs].filter((x) => x.run === run && x.label === col.label && NIFTI.test(x.path) && (x.input || !col.source || this.srcOf(x) === col.source)), col.echo) : undefined;
    const ref = like ?? fromCol(runs[0]) ?? this.base ?? chiMap(this.activeState(), runs[0]);
    const outputs = runs.map((r) => (ref && r !== ref.run ? this.sameIn(r, ref) : ref?.run === r ? ref : undefined) ?? fromCol(r) ?? chiMap(this.activeState(), r)).filter((o): o is Output => !!o);
    this.mode = "detail";
    this.viewSig = runs.join();
    this.gridPane.dataset.mode = "multi";
    this.gridArea.hidden = true;
    this.mainEl.hidden = false;
    this.detailBack.hidden = false;
    if (this.tab !== "images") this.showTab("images");
    this.selected = runs[0];
    if (outputs[0]) {
      this.base = outputs[0];
      this.selectedOutput = outputs[0];
    }
    this.compared = outputs;
    if (outputs.length >= 2) this.showCompared();
    else if (outputs[0]) this.show(outputs[0]);
    this.captionText.textContent = `${outputs.length} of ${runs.length} runs side by side${outputs.length < runs.length ? " (the others have no such output)" : ""} · Esc: every run's tiles`;
    this.renderHead();
    this.renderSteps();
  }

  /** The steps, each with the outputs it made (per-echo ones as one row with echo chips). */
  /** The results sets this view shows (one, its own, unless the dataset view gave several). */
  private sources(): { deriv: string; name: string }[] {
    return this.state.sources ?? [{ deriv: this.state.outputDir, name: this.state.variant ?? "QSMxT defaults" }];
  }

  /** The results folder a step or output is from. */
  private srcOf(x: { source?: string; path?: string }): string {
    if (x.source !== undefined) return x.source;
    // An output of a reconstruction's own state (untagged): the folder it is in.
    const path = x.path;
    const own = path ? this.state.sources?.find((src) => path.startsWith(`${src.deriv}/`)) : undefined;
    return own?.deriv ?? this.state.outputDir;
  }

  /** The section shown in Pipeline, Analysis and Methods: the selected output's (else the first). */
  private activeSource: string | undefined;

  /**
   * The sidebar: the inputs on top, then a section per pipeline with results (the active one open,
   * the others closed until opened), each its steps and outputs; in the grid, every run's at once
   * (a step once with its median time, an output once with how many runs have it).
   */
  private renderSteps(): void {
    const s = this.state;
    const shown = new Set([this.base?.path, ...this.masks.map((m) => m.path)].filter(Boolean));
    const compared = new Set(this.compared.map((o) => o.path));
    const grid = this.mode === "grid" && !this.gridArea.hidden;
    const only = s.runs.length > 1 && !grid ? this.selected : undefined;
    const byStep = new Map<string, Output[]>();
    for (const o of s.outputs) {
      const key = `${this.srcOf(o)}|${o.run}|${o.step}`;
      byStep.set(key, [...(byStep.get(key) ?? []), o]);
    }
    const choice = this.grid?.choice ?? { columns: [] };
    const same = (o: Output, src: string | undefined) => o.input || !src || this.srcOf(o) === src;
    // The grid: the outputs its tiles show, a column each (of an output per echo, the echoes shown).
    const inColumn = (o: Output) => choice.columns.some((c) => o.label === c.label && same(o, c.source) && (echoOf(o.path) === undefined || echoOf(o.path) === (c.echo ?? 1)));
    const mark = (outs: Output[]) => new Set(outs.filter((o) => (!grid && shown.has(o.path)) || (grid && (inColumn(o) || (o.label === choice.overlay && same(o, choice.overlaySource))))).map((o) => o.path));
    const items: HTMLElement[] = [];
    // The inputs: always there.
    const runsHere = only ? [only] : s.runs.length ? s.runs : [];
    const inputs = grid ? this.inputsOf(runsHere[0] ?? "") : this.inputsOf(only ?? s.runs[0] ?? "");
    if (inputs.length) {
      const li = this.stepItem({ run: "", step: "inputs", label: "Inputs", started: 0, seconds: 0, cached: false } as Step, inputs, mark(inputs), compared);
      li.classList.add("run-inputs");
      li.querySelector(".run-step-time")?.replaceChildren();
      items.push(li);
    }
    const sources = this.sources();
    this.activeSource ??= s.sources?.length ? s.outputDir : sources[0]?.deriv;
    this.renderShowing();
    // The Showing list chooses the reconstruction; its steps and outputs here (the inputs: none).
    for (const src of s.sources ? sources.filter((x) => x.deriv === this.activeSource) : sources) {
      const steps = s.steps.filter((x) => this.srcOf(x) === src.deriv);
      // A run going: the steps still to come too (planned), dimmed.
      const part = s.sources?.find((x) => x.deriv === src.deriv)?.state ?? s;
      if (grid && s.runs.length > 1) {
        items.push(...this.gridItems(byStep, src.deriv, mark, compared));
        if (!part.saved) {
          const taken = new Set(steps.map((x) => x.step));
          const order: PlannedStep[] = [];
          for (const r of this.gridRuns()) for (const p of runSteps(part, r)) if (!taken.has(p.step) && !order.some((o) => o.step === p.step)) order.push(p);
          items.push(...order.map((p) => this.plannedItem(p, part, undefined)));
        }
        continue;
      }
      const mine = steps.filter((x) => !only || x.run === only);
      const named = (step: Step): Step => {
        const p = step.label === step.step ? Object.values(part.plans ?? {}).flat().find((x) => x.step === step.step) : undefined;
        return p ? { ...step, label: p.label } : step;
      };
      const item = (step: Step) => this.stepItem(named(step), byStep.get(`${src.deriv}|${step.run}|${step.step}`) ?? [], mark(byStep.get(`${src.deriv}|${step.run}|${step.step}`) ?? []), compared);
      // A run going: its plan's steps in order, those taken as they went, those to come dimmed,
      // those it went past without taking marked skipped.
      const planRun = only ?? s.runs[0];
      const plan = !part.saved && planRun ? runSteps(part, planRun) : [];
      const toCome = plan.filter((p) => !mine.some((x) => x.step === p.step));
      if (plan.length) {
        const lastTaken = plan.map((p) => mine.some((x) => x.step === p.step)).lastIndexOf(true);
        for (const [i, p] of plan.entries()) {
          const taken = mine.filter((x) => x.step === p.step);
          if (taken.length) items.push(...taken.map(item));
          else items.push(this.plannedItem(p, part, planRun, i < lastTaken));
        }
        for (const step of mine.filter((x) => !plan.some((p) => p.step === x.step))) items.push(item(step));
      } else for (const step of mine) items.push(item(step));
      if (only && !mine.length && !toCome.length) {
        const status = runStatus(s, only);
        const waiting = el("li", "run-step queued");
        const head = el("div", "run-step-head");
        const outside = this.liveParts.has(src.deriv) && !this.liveRunKeys.has(only);
        head.append(el("span", "run-dot"), el("span", "run-step-label", outside ? "Not in this run (the run going is of other runs)" : status === "failed" ? "This run did not run here" : "Waiting to start: the runs go one after another"));
        waiting.append(head);
        items.push(waiting);
      }
    }
    this.timeline.replaceChildren(...items);
    this.renderDetails();
  }

  /**
   * A run's right-click menu (a table row or a tile): on the ticked or chosen runs when it is one
   * of them ("on N runs"), else on it alone.
   */
  private runContext(run: string, anchor: HTMLElement, at?: MouseEvent): void {
    const h = this.host;
    const s = this.state;
    const st = this.activeState();
    const deriv = this.activeSource ?? st.outputDir;
    const ticked = this.table?.tickedRuns ?? [];
    const chosen = this.tableChosen;
    const set = ticked.length > 1 && ticked.includes(run) ? ticked : chosen.length > 1 && chosen.includes(run) ? chosen : [run];
    const n = set.length;
    const on = n > 1 ? ` on ${n} runs` : "";
    const items: MenuEntry[] = [];
    if (h.runOn) items.push([`Run pipeline…${on}`, () => h.runOn?.(s.bidsDir, set, anchor)]);
    if (h.tuiOn) items.push([`Open in TUI${on}`, () => h.tuiOn?.(s.bidsDir, set)]);
    const hasResults = (r: string) => st.steps.some((x) => x.run === r);
    const mask = n === 1 ? st.outputs.find((o) => o.run === run && o.kind === "mask" && o.step === "mask" && NIFTI.test(o.path)) : undefined;
    if (mask && h.tuneMask) {
      items.push(["Preview mask", () => {
        // The run's image with its brain mask over it.
        this.openDetail(run);
        if (this.base?.run === run) this.toggleMask(mask, true);
        else this.show(mask);
      }]);
      items.push(["Tune mask", () => h.tuneMask?.(st, run)]);
    }
    if (n === 1) {
      const magnitude = this.inputsOf(run).filter((o) => o.label === "Magnitude (input)").pop();
      if (magnitude) items.push(["View inputs", () => { this.openDetail(run); this.show(magnitude); }]);
      const chi = chiMap(st, run);
      if (chi) items.push(["View results", () => { this.openDetail(run); this.show(chi); }]);
    }
    const failed = set.filter((r) => runStatus(st, r) === "failed");
    if (failed.length && h.rerun && (st.saved || st.finished)) items.push([`Re-run${failed.length > 1 ? ` (${failed.length} failed)` : ""}`, () => h.rerun?.({ ...s, outputDir: deriv }, failed)]);
    items.push([n > 1 ? `Copy ${n} run keys` : "Copy run key", () => void navigator.clipboard?.writeText(set.join(n > 1 ? "\n" : "")).then(() => h.note?.(n > 1 ? `${n} run keys copied` : "Run key copied"), () => h.note?.("Could not copy"))]);
    const first = this.inputsOf(run)[0]?.path;
    if (n === 1 && first && h.reveal) items.push(["Show in Files", () => h.reveal?.(first.replace(/\/[^/]*$/, ""))]);
    const withResults = set.filter(hasResults);
    if (withResults.length && h.downloadRun) items.push([`Download results${withResults.length > 1 ? ` (${withResults.length} runs)` : ""}`, () => { for (const r of withResults) h.downloadRun?.({ ...st, outputDir: deriv }, r); }]);
    if (withResults.length && h.deleteRunResults && (st.saved || st.finished)) {
      items.push([`Delete ${withResults.length > 1 ? `${withResults.length} runs'` : "this run's"} results…`, () => void (async () => { for (const r of withResults) await h.deleteRunResults?.(deriv, r); })(), { danger: true }]);
    }
    popupMenu(anchor, items, at);
  }

  /** A step to come (or skipped, the run over): its name dimmed, no outputs yet. */
  private plannedItem(p: PlannedStep, part: RunState, run: string | undefined, passed = false): HTMLElement {
    const status = run ? runStatus(part, run) : undefined;
    const skipped = passed || status === "done" || status === "failed" || (!!part.finished && !run);
    const li = el("li", `run-step ${skipped ? "skipped" : "planned"}`);
    const head = el("div", "run-step-head");
    head.append(el("span", "run-dot"), el("span", "run-step-label", p.label), el("span", "run-step-time", skipped ? "skipped" : p.only_when ? "if needed" : ""));
    head.title = skipped ? `${p.label}: not run` : `${p.label}: to come${p.only_when ? ` (only when ${p.only_when})` : ""}`;
    li.append(head);
    return li;
  }

  /** The grid's steps of one pipeline: a step once (median time), an output once with its count. */
  private gridItems(byStep: Map<string, Output[]>, source: string, mark: (o: Output[]) => Set<string>, compared: Set<string>): HTMLElement[] {
    const s = this.state;
    let order: string[] = [];
    const steps = new Map<string, Step[]>();
    // The runs the grid shows (the table's filters): their steps alone.
    const shown = new Set(this.gridRuns());
    for (const st of s.steps.filter((x) => this.srcOf(x) === source && shown.has(x.run))) {
      if (!steps.has(st.step)) order.push(st.step);
      steps.set(st.step, [...(steps.get(st.step) ?? []), st]);
    }
    // In the plan's order, with its names (a step read back without one has only its id).
    const part = s.sources?.find((x) => x.deriv === source)?.state ?? s;
    const planned: PlannedStep[] = [];
    for (const r of shown) for (const p of part.plans?.[r] ?? []) if (!planned.some((x) => x.step === p.step)) planned.push(p);
    if (planned.length) {
      const at = (id: string) => planned.findIndex((p) => p.step === id);
      order = [...order].sort((a, b) => (at(a) < 0 ? 999 : at(a)) - (at(b) < 0 ? 999 : at(b)));
    }
    return order.map((id) => {
      const these = steps.get(id)!.map((x) => (x.label === x.step && planned.find((p) => p.step === x.step) ? { ...x, label: planned.find((p) => p.step === x.step)!.label } : x));
      const times = these.filter((x) => x.seconds !== undefined && !x.cached).map((x) => x.seconds!).sort((a, b) => a - b);
      const median = times.length ? times[Math.floor(times.length / 2)] : undefined;
      const agg: Step = { ...these[0], seconds: median ?? (these.every((x) => x.cached) ? 0 : these[0].seconds), cached: these.every((x) => x.cached), failed: these.some((x) => x.failed) && these.every((x) => x.failed) };
      const byLabel = new Map<string, Output[]>();
      for (const run of s.runs) for (const o of byStep.get(`${source}|${run}|${id}`) ?? []) byLabel.set(o.label, [...(byLabel.get(o.label) ?? []), o]);
      const reps: Output[] = [];
      const counts = new Map<string, number>();
      for (const [label, outs] of byLabel) {
        const first = outs[0].run;
        reps.push(...outs.filter((o) => o.run === first));
        counts.set(label, new Set(outs.map((o) => o.run)).size);
      }
      const li = this.stepItem(agg, reps, mark(reps), compared);
      li.querySelector(".run-step-time")?.setAttribute("title", median !== undefined ? `Median over ${times.length} runs` : "");
      for (const row of li.querySelectorAll<HTMLElement>(".run-output")) {
        const n = counts.get(row.dataset.label ?? "");
        if (n !== undefined && n < s.runs.length) row.querySelector(".run-output-label")?.append(el("span", "run-output-count", ` ${n}/${s.runs.length}`));
      }
      return li;
    });
  }

  /** Run `run`'s input images, as outputs of its Load step: magnitude and phase per echo, and
   * the maps it was given (a mask edited by hand, a T1w image). Read once. */
  private inputsOf(run: string): Output[] {
    const known = this.inputs.get(run);
    if (known) return known;
    const files = runFiles(this.host.vfs, this.state.bidsDir, run);
    const input = (path: string, kind: string, label: string): Output => ({ run, step: "load", path, kind, label, units: null, published: false, input: true });
    const out = [
      ...files.phase.map((p) => input(p, "phase", "Phase (input)")),
      ...files.magnitude.map((p) => input(p, "magnitude", "Magnitude (input)")),
    ];
    const mask = customMasks(this.host.vfs, this.state.bidsDir).get(run);
    if (mask) out.push(input(mask, "mask", "Custom mask (input)"));
    const anat = (files.magnitude[0] ?? files.phase[0] ?? "").replace(/\/[^/]*$/, "");
    const subject = run.split("_").find((t) => t.startsWith("sub-"));
    try {
      for (const [name] of this.host.vfs.list(anat)) {
        if (/_T1w\.nii(\.gz)?$/.test(name) && subject && name.startsWith(subject)) out.push(input(`${anat}/${name}`, "magnitude", "T1w (input)"));
      }
    } catch {}
    this.inputs.set(run, out);
    return out;
  }

  private readonly inputs = new Map<string, Output[]>();
  private detailsToken: number | undefined;

  /** The runs the grid shows: those selected in the table, else every row it shows, in its order. */
  private gridRuns(): string[] {
    return this.tableRuns ?? this.state.runs;
  }

  /** The tiles (every filtered row's, in the table's order), their marks and the Clear pill. */
  private syncGrid(): void {
    this.grid?.rebuildTiles();
    const chosen = this.tableChosen;
    this.grid?.markSelected(chosen);
    this.chosenNote.hidden = !chosen.length;
    if (chosen.length) {
      const clear = el("button", "run-copy", "Clear");
      clear.type = "button";
      clear.addEventListener("click", () => this.table?.clearSelection());
      this.chosenNote.replaceChildren(el("span", "", `${chosen.length} selected · `), clear);
    }
  }

  /** The Data view: the grid above, the table below, a splitter between (dragged, remembered). */
  private buildData(): void {
    // The table is docked to the bottom, as tall as its rows (at most 40%) until the splitter is
    // dragged (then that share, remembered); the grid takes the rest. Either can fold away.
    const KEY = "qsmxt-data-table";
    let share: number | undefined;
    let folded: "grid" | "table" | undefined;
    try {
      share = Number(localStorage.getItem(KEY)) || undefined;
    } catch {}
    const apply = () => {
      this.tablePane.style.height = share !== undefined && !folded ? `${share}%` : "";
      this.tablePane.style.maxHeight = share !== undefined || folded ? "none" : "";
      this.dataBox.classList.toggle("grid-closed", folded === "grid");
      this.dataBox.classList.toggle("table-closed", folded === "table");
      try {
        if (share === undefined) localStorage.removeItem(KEY);
        else localStorage.setItem(KEY, String(share));
      } catch {}
    };
    const collapse = (which: "grid" | "table") => {
      const b = el("button", "run-data-collapse", which === "grid" ? "▴" : "▾");
      b.type = "button";
      b.title = which === "grid" ? "Fold the images away (again: back)" : "Fold the table away (again: back)";
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        folded = folded === which ? undefined : which;
        apply();
      });
      return b;
    };
    this.splitter.title = "Drag: resize the images and the table · double-click: the table as tall as its rows";
    this.splitter.append(collapse("grid"), el("span", "run-data-grip"), collapse("table"));
    this.splitter.addEventListener("dblclick", () => {
      share = undefined;
      folded = undefined;
      apply();
    });
    this.splitter.addEventListener("pointerdown", (e) => {
      if ((e.target as HTMLElement).closest("button")) return;
      e.preventDefault();
      this.splitter.setPointerCapture(e.pointerId);
      const box = this.dataBox.getBoundingClientRect();
      const move = (ev: PointerEvent) => {
        const below = ((box.bottom - ev.clientY) / box.height) * 100;
        folded = below < 5 ? "table" : below > 95 ? "grid" : undefined;
        share = Math.round(Math.min(95, Math.max(5, below)));
        apply();
      };
      const up = () => {
        this.splitter.removeEventListener("pointermove", move);
        this.splitter.removeEventListener("pointerup", up);
      };
      this.splitter.addEventListener("pointermove", move);
      this.splitter.addEventListener("pointerup", up);
    });
    this.chosenNote.hidden = true;
    this.detailBack.type = "button";
    this.detailBack.title = "Every run's tile (Esc)";
    this.detailBack.hidden = true;
    this.detailBack.addEventListener("click", () => this.showGrid());
    // A click between the tiles (not on one, nor a control): no run chosen, every run's tile.
    this.gridArea.addEventListener("click", (e) => {
      if (!this.tableChosen.length) return;
      if ((e.target as HTMLElement).closest(".qc-tile, button, input, select, label, .qc-controls, .qc-windows, .qc-colourbars")) return;
      this.table?.clearSelection();
    });
    this.analysisBox.hidden = true;
    this.viewSwitch.hidden = true;
    this.gridPane.append(this.viewSwitch, this.gridArea, this.mainEl, this.analysisBox);
    this.caption.prepend(this.detailBack);
    this.dataBox.append(this.gridPane, this.splitter, this.tablePane);
    this.gridBox.append(this.dataBox);
    apply();
  }

  /**
   * The Data view's table: every run's acquisition (datasetview.ts) and, from these results, its
   * status, time and peak memory. Its filters, sort and selection choose the tiles.
   */
  private renderTable(): void {
    const report = this.host.report?.(this.state.bidsDir);
    const s = this.state;
    // Saved results: made again when they change; a run going: once, its rows refreshed as it goes.
    const sig = s.saved && !this.liveParts.size ? `${s.runs.join()}|${s.steps.length}|${s.outputs.length}|${!!report}|${this.activeSource}` : `${s.runs.join()}|${!!report}`;
    if (sig === this.tableSig && this.table) return;
    this.tableSig = sig;
    if (!report || s.runs.length < 2) {
      this.table = undefined;
      this.tablePane.replaceChildren();
      this.dataBox.classList.add("no-table");
      return;
    }
    this.dataBox.classList.remove("no-table");
    const active = this.activeState();
    const numbers = new Map<string, Record<string, number>>();
    const values = (run: string): Record<string, string> => {
      if (!s.runs.includes(run)) return { Status: "—" };
      // The active pipeline's: its status, time and memory ("—": no results of it).
      const has = active.steps.some((x) => x.run === run);
      const time = active.steps.filter((x) => x.run === run && !x.cached).reduce((n, x) => n + (x.seconds ?? 0), 0);
      // A run going: queued, or running with its current step.
      if (!active.saved && !active.finished) {
        const going = [...active.steps].reverse().find((x) => x.run === run && x.seconds === undefined);
        const status = runStatus(active, run);
        numbers.set(run, { "Run time": time, "Peak memory": NaN });
        return {
          Status: this.liveRunKeys.size && this.liveParts.has(active.outputDir) && !this.liveRunKeys.has(run) ? "— not in this run" : status === "running" ? `running · ${going?.label ?? "starting"}` : status === "done" ? "done ✓" : status === "failed" ? "failed ✗" : "queued",
          "Run time": time ? seconds(time) : "", "Peak memory": "",
        };
      }
      const peak = has ? active.peaks?.[run] ?? peakBytes(readResources(this.host.vfs, active.outputDir, run)) : undefined;
      const error = active.done?.[run]?.error;
      numbers.set(run, { "Run time": time, "Peak memory": peak ?? NaN });
      return {
        Status: !has ? "—" : error?.startsWith("interrupted") ? "interrupted" : runStatus(active, run), "Run time": time ? seconds(time) : "", "Peak memory": peak ? `${(peak / 1e9).toFixed(2)} GB` : "",
      };
    };
    // The old table goes (its observers); what it remembered (selection, ticks, filters) stays.
    this.table?.dispose();
    this.table = new DatasetView({
      ui: this.tableUi,
      vfs: this.host.vfs, openFile: (path) => this.host.openFile(path),
      extra: {
        columns: ["Status", "Run time", "Peak memory"], values,
        sortKey: (run, c) => {
          if (!numbers.has(run)) values(run);
          return numbers.get(run)?.[c];
        },
      },
      onRows: (runs) => {
        const changed = runs.join() !== (this.tableRuns ?? []).join();
        this.tableRuns = runs;
        if (changed) this.syncGrid();
        if (changed) this.renderProcessing(true);
        if (changed) this.analysis?.setScope(this.scope());
      },
      // The table's selection (the one truth): one run, its viewer above; several, theirs side by
      // side; none, every row's tiles. The view changes only when the selection does.
      onSelect: (runs) => this.applySelection(runs),
      hover: (run) => this.grid?.highlight(run),
      context: (run: string, anchor: HTMLElement, at: MouseEvent) => this.runContext(run, anchor, at),
      ...(this.host.runOn ? { runOn: (runs: string[], anchor: HTMLElement) => this.host.runOn?.(s.bidsDir, runs, anchor) } : {}),
    }, s.bidsDir, report);
    // Two tabs: Metadata (the acquisition table) and Processing (each run's steps); a run going
    // opens on Processing.
    this.tableTab ??= (!s.saved && !s.finished) || s.running?.length ? "processing" : "metadata";
    const tabs = el("div", "run-table-tabs");
    tabs.role = "tablist";
    const meta = el("div", "run-table-panel");
    meta.append(this.table.tableOnly());
    const proc = el("div", "run-table-panel");
    this.processingBox = proc;
    this.switchTableTab = (which) => show(which);
    const show = (which: "metadata" | "processing") => {
      this.tableTab = which;
      for (const b of tabs.querySelectorAll<HTMLButtonElement>("button")) {
        const on = b.dataset.tab === which;
        b.classList.toggle("on", on);
        b.setAttribute("aria-selected", String(on));
      }
      meta.hidden = which !== "metadata";
      proc.hidden = which !== "processing";
      if (which === "processing") this.renderProcessing();
    };
    for (const [id, label] of [["metadata", "Metadata"], ["processing", "Processing"]] as const) {
      const b = el("button", "run-table-tab", label);
      b.type = "button";
      b.role = "tab";
      b.dataset.tab = id;
      b.addEventListener("click", () => show(id));
      tabs.append(b);
    }
    this.tablePane.replaceChildren(tabs, meta, proc);
    this.applyRunsFilter();
    show(this.tableTab);
    // The grid's tiles select rows now: made again.
    this.gridSig = "";
  }

  /** The table panel's tab: the acquisitions (Metadata) or each run's steps (Processing). */
  private tableTab: "metadata" | "processing" | undefined;
  private processingBox: HTMLElement | undefined;
  private processingTimer: ReturnType<typeof setTimeout> | undefined;

  /** The Processing tab, made again (at most every 200 ms) while it is shown. */
  /** A step's output asked for before it was made (a pill of a step under way): shown when it is. */
  private awaiting: { run: string; step: string; label: string; source: string } | undefined;

  private renderProcessing(soon = false): void {
    const box = this.processingBox;
    if (!box || box.hidden) return;
    if (soon) {
      if (this.processingTimer === undefined) this.processingTimer = setTimeout(() => { this.processingTimer = undefined; this.renderProcessing(); }, 200);
      return;
    }
    const st = this.activeState();
    const scroll = box.querySelector(".dataset-table-wrap")?.scrollTop ?? 0;
    box.replaceChildren(processingTable(st, {
      runs: (this.tableRuns ?? st.runs).filter((r) => st.runs.includes(r)),
      chosen: this.tableChosen,
      peak: (run) => st.peaks?.[run] ?? (st.steps.some((x) => x.run === run) ? peakBytes(readResources(this.host.vfs, st.outputDir, run)) : undefined),
      choose: (run, mode) => (this.table ? this.table.choose(run, mode) : this.openDetail(run)),
      open: (run, output, step) => {
        // The reconstruction stays the active one: its output, of that run.
        const source = st.outputDir;
        this.awaiting = undefined;
        if (this.table && (this.tableChosen.length !== 1 || this.tableChosen[0] !== run)) this.table.choose(run, "only");
        else if (this.mode !== "detail") this.openDetail(run);
        if (output) return this.show({ ...output, source: output.source ?? (this.state.sources ? source : undefined) });
        // Not made yet: said so, and shown when its step finishes.
        this.awaiting = { run, step: step.step, label: step.label, source };
        // An image still being read for the viewer (the run's, as it opened) does not come back.
        ++this.redraws;
        this.base = this.selectedOutput = undefined;
        this.masks = [];
        this.viewer.element.hidden = true;
        this.stageNote.hidden = false;
        this.stageNote.replaceChildren(el("span", "", `${step.label} is still being made for ${runLabel(run)}… it shows here when it is done.`));
        this.captionText.textContent = `${runLabel(run)}: ${step.label}, under way`;
        this.maskControl.element.hidden = true;
        this.renderSteps();
      },
      ...(this.liveRunKeys.size ? { inRun: (run: string) => this.liveRunKeys.has(run) || !this.liveParts.has(st.outputDir) } : {}),
    }));
    const wrap = box.querySelector(".dataset-table-wrap");
    if (wrap) wrap.scrollTop = scroll;
  }

  /** The grid: an output chosen in the sidebar is what every tile shows; a mask, their outline. */
  private gridPick(output: Output, echo?: number, event?: MouseEvent): void {
    if (!this.grid) return;
    const source = output.input ? "" : this.srcOf(output);
    if (!output.input) this.setActive(source);
    // Ctrl/Shift-click: a column beside the ones shown (another output, echo or pipeline).
    if (event && (event.ctrlKey || event.metaKey || event.shiftKey)) this.grid.toggleColumn(output.label, echo, source);
    else if (output.kind === "mask") this.grid.setOverlay(this.grid.choice.overlay === output.label ? undefined : output.label, source);
    else this.grid.setOutput(output.label, echo, source);
    this.renderSteps();
  }



  // A run of this dataset followed inside its Dataset tab (main.ts): its reconstruction(s) live.

  /**
   * The runs going now on this dataset, followed here (through handleLive), by run id: the
   * results folders each writes, its runs (`--include`'s), its Show log and Stop. Several at once
   * (two jobs on one dataset): each ends on its own.
   */
  private readonly liveRuns = new Map<string, { derivs: Set<string>; runs: Set<string>; controls: { showLog?(): void; stop?(): void } }>();

  /** The results folders any run going now writes. */
  private get liveParts(): Set<string> {
    return new Set([...this.liveRuns.values()].flatMap((r) => [...r.derivs]));
  }

  /** The runs of the runs going now. */
  private get liveRunKeys(): Set<string> {
    return new Set([...this.liveRuns.values()].flatMap((r) => [...r.runs]));
  }

  /** The newest run's Show log and Stop. */
  private get liveControls(): { showLog?(): void; stop?(): void } | undefined {
    return [...this.liveRuns.values()].pop()?.controls;
  }
  private switchTableTab: ((which: "metadata" | "processing") => void) | undefined;
  private overviewTimer: ReturnType<typeof setTimeout> | undefined;

  /** Whether a run of this dataset is being followed here. */
  isLive(): boolean {
    return this.liveRuns.size > 0 || (!this.state.saved && !this.state.finished);
  }

  /**
   * A run of this dataset started (`run_started`): its reconstruction (or a sweep's, each) followed
   * here, live, beside the others; its runs' earlier results there make way for the new ones.
   */
  attachLive(runId: string, start: RunEvent, controls: { showLog?(): void; stop?(): void }): void {
    const s = this.state;
    s.sources ??= [];
    const runs = (start.runs as string[]) ?? [];
    const sweep = (start.sweep as { variants?: SweepVariant[] } | undefined)?.variants;
    const named = (start.variant as { name?: string } | null | undefined)?.name;
    const outputDir = String(start.output_dir ?? "");
    // Display names ("MEDI toolbox"), not slugs.
    const variants = (sweep?.length ? sweep : [{ slug: "", name: named ?? "QSMxT defaults", output_dir: outputDir, plans: start.plans as Record<string, PlannedStep[]> | undefined }])
      .map((v) => ({ ...v, name: variantName(this.host.vfs, v.output_dir) ?? v.name }));
    const keep = (x: { run: string }) => !runs.includes(x.run);
    const mine = { derivs: new Set<string>(), runs: new Set(runs), controls };
    this.liveRuns.set(runId, mine);
    for (const v of variants) {
      const deriv = v.output_dir;
      const src = s.sources.find((x) => x.deriv === deriv);
      const prev = src?.state;
      const part: RunState = {
        bidsDir: s.bidsDir, outputDir: deriv, runs: [...new Set([...(prev?.runs ?? []), ...runs])],
        steps: prev?.steps.filter(keep) ?? [], outputs: prev?.outputs.filter(keep) ?? [], warnings: [],
        memory: (start.memory_bytes as Record<string, number> | undefined) ?? undefined, plans: v.plans ?? (start.plans as Record<string, PlannedStep[]> | undefined),
        variant: v.name, done: prev?.done ? Object.fromEntries(Object.entries(prev.done).filter(([r]) => !runs.includes(r))) : undefined,
      };
      if (src) src.state = part;
      else s.sources.push({ deriv, name: v.name, state: part });
      s.steps = s.steps.filter((x) => !(this.srcOf(x) === deriv && runs.includes(x.run)));
      s.outputs = s.outputs.filter((o) => !(this.srcOf(o) === deriv && runs.includes(o.run)));
      mine.derivs.add(deriv);
    }
    for (const r of runs) if (!s.runs.includes(r)) s.runs.push(r);
    this.following = true;
    this.followBox.checked = true;
    this.setActive(variants[0].output_dir);
    this.renderTable();
    this.switchTableTab?.("processing");
    // A run of some of the runs: those alone, until Show all.
    this.applyRunsFilter();
    this.renderHead();
    this.renderSteps();
    if (this.tab === "overview") this.renderOverview();
  }

  /** An event of run `runId` followed here (through its own view's `mirror`). */
  handleLive(runId: string, event: RunEvent): void {
    const mine = this.liveRuns.get(runId);
    if (!mine) return;
    const s = this.state;
    if (event.event === "run_started") return;
    if (event.event === "run_finished") {
      // That run's folders end; another run going on the dataset goes on.
      const ended = [...mine.derivs];
      for (const deriv of ended) {
        const part = s.sources?.find((x) => x.deriv === deriv)?.state;
        if (!part) continue;
        part.finished = { ok: Boolean(event.ok), error: event.error ? String(event.error) : undefined, seconds: event.time, stopped: event.stopped ? true : undefined };
        for (const step of part.steps) if (step.seconds === undefined) Object.assign(step, { failed: true, seconds: 0 });
      }
      for (const step of s.steps) if (step.seconds === undefined && ended.includes(this.srcOf(step))) Object.assign(step, { failed: true, seconds: 0 });
      this.liveRuns.delete(runId);
      this.applyRunsFilter();
      this.renderHead();
      this.renderSteps();
      this.renderShowing();
      // Read back from disk once its last files have arrived: its records, as any results'.
      const why = event.stopped ? (String(event.error ?? "") === "Stopped by you" ? "Stopped by you" : "It stopped") : undefined;
      setTimeout(() => this.reloadSources(ended, why), 1500);
      return;
    }
    // The run's own events without a folder (a plain run's warnings): its one reconstruction's.
    const e = typeof event.output_dir !== "string" && mine.derivs.size === 1 ? { ...event, output_dir: [...mine.derivs][0] } : event;
    this.handle(e);
    if (this.tab === "overview" && (event.event === "run_done" || event.event === "step_finished") && this.overviewTimer === undefined) {
      this.overviewTimer = setTimeout(() => {
        this.overviewTimer = undefined;
        if (this.tab === "overview") this.renderOverview();
      }, 1500);
    }
  }

  /** Reconstructions `derivs` read again from disk (after a run followed here ended). */
  private reloadSources(derivs: string[], stopped?: string): void {
    const s = this.state;
    for (const deriv of derivs) {
      const src = s.sources?.find((x) => x.deriv === deriv);
      const fresh = resultsFromDisk(this.host.vfs, deriv);
      if (!src || !fresh) continue;
      // The run has ended: its unfinished runs are not running any more (whatever the files' times say).
      for (const r of fresh.running ?? []) (fresh.done ??= {})[r] = { ok: false, error: stopped ?? "It did not finish" };
      fresh.running = undefined;
      src.state = { ...fresh, saved: true, variant: src.name };
      s.steps = s.steps.filter((x) => this.srcOf(x) !== deriv).concat(fresh.steps.map((x) => ({ ...x, source: deriv })));
      s.outputs = s.outputs.filter((o) => this.srcOf(o) !== deriv).concat(fresh.outputs.map((o) => ({ ...o, source: deriv })));
      for (const r of fresh.runs) if (!s.runs.includes(r)) s.runs.push(r);
    }
    this.renderTable();
    this.renderSteps();
    this.renderHead();
    if (this.tab === "overview") this.renderOverview();
    if (this.mode === "grid" && this.tab === "images" && this.topView === "images") this.showGrid();
  }

  // The Dataset view: its reconstructions, the Overview, the Showing list, comparing, Analysis.

  /** The reconstructions (results folders) this view shows, in order, each with its colour. */
  private recons(): Recon[] {
    return reconsOf(this.host.vfs, this.state);
  }

  /** What the runs table says: the runs it shows, and those chosen. */
  private scope(): { runs: string[]; chosen: string[] } {
    return { runs: this.tableRuns ?? this.state.runs, chosen: this.tableChosen };
  }

  /**
   * The table's selection (the one truth): one run, its viewer above; several, theirs side by side;
   * none, every row's tiles. Comparing reconstructions: their runs × reconstructions. In Analysis:
   * the statistics focus on them.
   */
  private applySelection(runs: string[]): void {
    this.grid?.markSelected(runs);
    this.renderProcessing(true);
    this.analysis?.setScope(this.scope());
    if (this.topView === "analysis") return;
    if (this.comparing.length >= 2) return this.showCompareImages();
    if (runs.join() === this.viewSig) return this.syncGrid();
    const mode = viewMode(runs);
    if (mode === "single") return this.openDetail(runs[0]);
    if (mode === "multi") return this.showRuns(runs);
    this.showGrid();
  }

  /** The Overview tab. */
  private renderOverview(): void {
    this.overview?.dispose();
    const s = this.state;
    const h = this.host;
    this.overview = new OverviewPanel({
      vfs: h.vfs, quiet: (a) => (h.quiet ? h.quiet(a) : Promise.resolve({ code: 1, stdout: "" })), note: (t) => h.note?.(t), canWrite: h.canWrite ?? true,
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
    }, s.bidsDir, h.report?.(s.bidsDir), this.recons());
    this.panels.overview.replaceChildren(this.overview.element);
  }

  /** Opens the Overview (a dataset opened by View dataset). */
  openOverview(): void {
    if (this.state.sources && this.state.saved) this.showTab("overview");
  }

  /** The Data tab on a reconstruction ("": the inputs). */
  private viewSource(deriv: string, toTab = true): void {
    if (toTab && this.tab !== "images") this.showTab("images");
    if (this.mode !== "grid" && !this.viewSig.startsWith("cmp:") && this.topView === "images" && !this.tableChosen.length) this.showGrid();
    this.showSource(deriv);
    this.renderShowing();
  }

  /** A reconstruction's menu: re-run (all, or the failed), download, rename or name, delete. */
  private reconMenu(r: Recon, anchor: HTMLElement): MenuEntry[] {
    const h = this.host;
    const s = this.state;
    const st = r.state;
    const items: MenuEntry[] = [];
    const ran = st.runs.filter((x) => st.steps.some((y) => y.run === x));
    const failed = st.runs.filter((x) => runStatus(st, x) === "failed");
    if (h.rerun && ran.length) items.push([`Re-run (${ran.length} run${ran.length === 1 ? "" : "s"})`, () => h.rerun?.({ ...s, outputDir: r.deriv }, ran)]);
    if (h.rerun && failed.length) items.push([`Re-run failed (${failed.length})`, () => h.rerun?.({ ...s, outputDir: r.deriv }, failed)]);
    items.push(["Download", () => h.download(r.deriv)]);
    if (r.unnamed && h.command) {
      items.push(["Name this…", () => void (async () => {
        const name = await askText("Name these results (they move to derivatives/qsmxt-variants/<name>):", "");
        if (!name) return;
        const code = await h.command?.(`qsmxt variants keep ${quote(s.bidsDir)} ${quote(name)}`);
        if (code === 0) h.refresh?.(s.bidsDir);
      })()]);
    } else if (!r.unnamed && h.canWrite !== false && h.quietOnce) {
      items.push(["Rename…", () => void this.renameRecon(r)]);
    }
    const masks = this.maskButton?.count ?? 0;
    if (masks) items.push([`Custom masks (${masks})…`, () => this.maskButton?.showList(anchor)]);
    if (h.deleteData) items.push([`Delete ${r.name}…`, () => h.deleteData?.(r.deriv), { danger: true }]);
    return items;
  }

  /**
   * Renames a reconstruction (`qsmxt variants rename`): its new name asked, what moves shown first
   * (`--dry`), then done, and the dataset's lists made again. A variant recorded as running (a run
   * that stopped before finishing) is renamed only when asked again (`--force`).
   */
  private async renameRecon(r: Recon): Promise<void> {
    const h = this.host;
    const run = h.quietOnce;
    const slug = variantOf(r.deriv);
    if (!run || !slug) return;
    const bids = this.state.bidsDir;
    const name = (await askText(`Rename “${r.name}” to:`, r.name))?.trim();
    if (!name || name === r.name) return;
    const lastLine = (t: string | undefined) => (t ?? "").trim().split("\n").pop()?.replace(/^\[ERROR[^\]]*\]\s*/, "").replace(/^Pipeline configuration error: /, "") || "The rename did not work";
    type Plan = { slug: string; name: string; moved: boolean; updated: string[]; stale_comparisons: string[] };
    const ask_ = async (force: boolean, dry: boolean) => run(["variants", "rename", bids, slug, name, "--json", ...(dry ? ["--dry"] : []), ...(force ? ["--force"] : [])]);
    let force = false;
    let dry = await ask_(false, true);
    if (dry.code !== 0 && /recorded as running/.test(dry.stderr ?? "")) {
      if (!await ask(`${lastLine(dry.stderr)}.`, { confirm: "Rename anyway", danger: true })) return;
      force = true;
      dry = await ask_(true, true);
    }
    if (dry.code !== 0) return h.note?.(lastLine(dry.stderr || dry.stdout));
    let plan: Plan;
    try {
      plan = JSON.parse(dry.stdout) as Plan;
    } catch {
      return h.note?.("The rename's plan could not be read");
    }
    const moves = plan.moved ? ` Its folder becomes qsmxt-variants/${plan.slug}.` : "";
    const files = plan.updated.length ? ` Updated: ${plan.updated.join(", ")}.` : "";
    if (!await ask(`Rename “${r.name}” to “${plan.name}”?${moves}${files}`, { confirm: "Rename" })) return;
    const done = await ask_(force, false);
    if (done.code !== 0) return h.note?.(lastLine(done.stderr || done.stdout));
    let result: Plan = plan;
    try {
      result = JSON.parse(done.stdout) as Plan;
    } catch {}
    h.note?.(`Renamed to “${result.name}”`);
    if (result.stale_comparisons?.length && h.command) {
      const sweep = result.stale_comparisons.map((p) => p.match(/\/sweeps\/([^/]+)\//)?.[1]).find(Boolean);
      h.noteAction?.("Comparisons mention the old name", "Re-run compare", () => void h.command?.(`qsmxt compare ${quote(bids)}${sweep ? ` --sweep ${quote(sweep)}` : ""}`));
    }
    // The moved folder's files arrive (the watcher), then the lists are made again.
    const dir = `${r.deriv.replace(/\/[^/]+$/, "")}/${result.slug}`;
    const had = h.vfs.exists(`${r.deriv}/workflow`);
    const arrived = () => h.vfs.exists(`${dir}/variant.json`) && (!had || h.vfs.exists(`${dir}/workflow`));
    for (let i = 0; i < 60 && !arrived(); i++) await new Promise((ok) => setTimeout(ok, 250));
    setTimeout(() => h.refresh?.(bids), 300);
  }

  /** The Showing list: the inputs and each reconstruction (click: show it; ⇄: compare it). */
  private readonly showingBox = el("div", "run-showing");

  private renderShowing(): void {
    const s = this.state;
    this.showingBox.hidden = !s.sources;
    if (!s.sources) return;
    const list = el("ul", "showing-list");
    const row = (deriv: string, name: string, colour: string, count: string, recon?: Recon): HTMLElement => {
      const li = el("li", `showing-row${deriv === this.activeSource ? " active" : ""}`);
      const main = el("button", "showing-main");
      main.type = "button";
      const dot = el("span", "recon-dot");
      dot.style.background = colour;
      main.append(dot, el("span", "showing-name", name), el("span", "showing-count", count));
      main.title = recon ? `${name} · ${recon.kind}\nClick: show it · right-click: its menu` : "The runs' input images";
      main.addEventListener("click", () => this.viewSource(deriv, false));
      li.append(main);
      if (recon) {
        main.addEventListener("contextmenu", (e) => {
          e.preventDefault();
          popupMenu(main, this.reconMenu(recon, main), e);
        });
        const on = this.comparing.includes(deriv);
        const cmp = el("button", `showing-compare${on ? " on" : ""}`, "⇄");
        cmp.type = "button";
        cmp.title = on ? "Out of the comparison" : "Into the comparison: side by side with the others (two or more)";
        cmp.addEventListener("click", () => this.toggleCompare(deriv));
        li.append(cmp);
      }
      return li;
    };
    list.append(row("", "Inputs", "#6b7385", `${s.runs.length}`));
    for (const r of this.recons()) list.append(row(r.deriv, r.name, r.colour, `${r.ok}/${r.total}${r.running ? " · running" : r.failed ? ` · ${r.failed} ✗` : ""}`, r));
    this.renderViewSwitch();
    const parts: HTMLElement[] = [el("h3", "", "Showing"), list];
    if (this.comparing.length >= 2) parts.push(this.differPanel());
    this.showingBox.replaceChildren(...parts);
  }

  /** Comparing: the settings the compared reconstructions set differently, and the report. */
  private differPanel(): HTMLElement {
    const box = el("div", "showing-differs");
    const head = el("h3", "", "Settings that differ");
    box.append(head, el("p", "muted", "Reading their settings…"));
    const recons = this.recons().filter((r) => this.comparing.includes(r.deriv));
    const report = this.reportHtml();
    const link = report ? el("button", "run-hint-link", "Open report.html") : undefined;
    link?.addEventListener("click", () => this.host.openFile(report!, "view"));
    const quiet = this.host.quiet;
    if (!quiet) {
      box.replaceChildren(head, el("p", "muted", "Not available here."), ...(link ? [link] : []));
      return box;
    }
    void Promise.all(recons.map((r) => differsOf(quiet, this.host.vfs, r.deriv))).then((lists) => {
      const paths = new Map<string, { label: string; from: string }>();
      for (const l of lists) for (const d of l ?? []) if (!paths.has(d.path)) paths.set(d.path, { label: d.label, from: d.from });
      const rows: HTMLElement[] = [];
      for (const [path, { label, from }] of paths) {
        const values = lists.map((l) => l?.find((d) => d.path === path)?.to ?? from);
        if (new Set(values).size < 2) continue;
        const div = el("div", "differs-row");
        div.title = path;
        div.append(el("strong", "", label));
        values.forEach((v, i) => {
          const line = el("div", "differs-val");
          const dot = el("span", "recon-dot");
          dot.style.background = recons[i].colour;
          line.append(dot, `${recons[i].name}: ${v}${v === from ? " (default)" : ""}`);
          div.append(line);
        });
        rows.push(div);
      }
      box.replaceChildren(head, ...(rows.length ? rows : [el("p", "muted", lists.some((l) => !l) ? "A recorded configuration could not be read." : "The same settings.")]), ...(link ? [link] : []));
    });
    return box;
  }

  /** The newest `report.html` QSMxT wrote comparing this dataset's variants (qsmxt compare, sweeps). */
  private reportHtml(): string | undefined {
    let best: [number, string] | undefined;
    try {
      for (const [path, node] of this.host.vfs.walk(`${this.state.bidsDir}/derivatives/qsmxt-variants`)) {
        if (path.endsWith("/report.html") && (!best || node.mtime > best[0])) best = [node.mtime, path];
      }
    } catch {}
    return best?.[1];
  }

  /** Reconstructions side by side (two or more ⇄). */
  private comparing: string[] = [];
  /** Comparing: a column of the first two's difference (A − B). */
  private diffColumn = false;
  private readonly compareBar = el("div", "compare-mode-bar");

  private toggleCompare(deriv: string): void {
    this.comparing = this.comparing.includes(deriv) ? this.comparing.filter((d) => d !== deriv) : [...this.comparing, deriv];
    this.compareChanged();
  }

  private compareChanged(): void {
    this.renderCompareBar();
    this.renderShowing();
    this.renderViewSwitch();
    if (this.topView === "analysis") this.renderAnalysis();
    else if (this.comparing.length >= 2) {
      if (this.tab === "images") this.showCompareImages();
    } else if (this.viewSig.startsWith("cmp:")) this.applySelectionAfterCompare();
  }

  /** Back from comparing: what the selection shows. */
  private applySelectionAfterCompare(): void {
    this.viewSig = "";
    const runs = this.tableChosen;
    if (runs.length === 1) this.openDetail(runs[0]);
    else if (runs.length > 1) this.showRuns(runs);
    else this.showGrid();
  }

  private renderCompareBar(): void {
    const bar = this.compareBar;
    bar.hidden = this.comparing.length < 2;
    if (bar.hidden) return bar.replaceChildren();
    const recons = this.recons().filter((r) => this.comparing.includes(r.deriv));
    const names = el("span", "compare-mode-names");
    for (const r of recons) {
      const dot = el("span", "recon-dot");
      dot.style.background = r.colour;
      names.append(dot, el("span", "", r.name));
    }
    const diff = el("label", "compare-mode-diff");
    const box = el("input");
    box.type = "checkbox";
    box.checked = this.diffColumn;
    box.addEventListener("change", () => {
      this.diffColumn = box.checked;
      if (this.topView === "images" && this.tab === "images") this.showCompareImages();
    });
    diff.title = `A column of ${recons[0]?.name ?? "A"} − ${recons[1]?.name ?? "B"}, in a diverging map`;
    diff.append(box, " Difference column (A − B)");
    const stop = el("button", "run-head-button", "Stop comparing");
    stop.type = "button";
    stop.addEventListener("click", () => {
      this.comparing = [];
      this.compareChanged();
    });
    bar.replaceChildren(el("strong", "", `Comparing ${recons.length} reconstructions`), names, el("span", "run-head-gap"), diff, stop);
  }

  /** Comparing, Images: rows = runs (the chosen, else every run the table shows), columns = reconstructions. */
  private showCompareImages(): void {
    if (this.comparing.length < 2 || this.topView !== "images") return;
    const recons = this.recons().filter((r) => this.comparing.includes(r.deriv));
    const pool = this.tableChosen.length ? this.tableChosen : (this.tableRuns ?? this.state.runs);
    const runs = pool;
    const like = this.base && !this.base.input ? this.base : undefined;
    const pick = (r: Recon, run: string) => (like ? r.state.outputs.filter((o) => o.run === run && o.step === like.step && o.label === like.label && NIFTI.test(o.path)).pop() : undefined) ?? chiMap(r.state, run);
    const cands: Candidate[] = [];
    for (const run of runs) {
      const outs = recons.map((r) => pick(r, run));
      recons.forEach((r, i) => cands.push({ output: outs[i], source: `${r.name} · ${runLabel(run)}`, colour: r.colour }));
      if (this.diffColumn) {
        const name = `${recons[0].name} − ${recons[1].name}`;
        cands.push(outs[0] && outs[1] ? { output: outs[0], minus: outs[1], source: name } : { source: `${name}: not available for ${runLabel(run)}` });
      }
    }
    this.dropPanes();
    this.mode = "detail";
    this.viewSig = `cmp:${this.comparing.join()}|${runs.join()}|${this.diffColumn}`;
    this.gridPane.dataset.mode = "multi";
    this.gridArea.hidden = true;
    this.analysisBox.hidden = true;
    this.mainEl.hidden = false;
    this.detailBack.hidden = false;
    const plane = this.grid?.plane ?? "axial";
    // Every run: a viewer for the rows on screen (at most about 12), a slice for the others.
    this.compare = new CompareView(this.host.vfs, cands, {
      columns: recons.length + (this.diffColumn ? 1 : 0), lazy: true, maxLive: 12,
      ready: (nv) => this.look.apply(nv, plane),
      ...(this.host.slice ? { placeholder: (o: Output) => this.sliceCanvas(o, plane) } : {}),
    });
    this.compared = cands.map((c) => c.output).filter((o): o is Output => !!o);
    this.viewer.element.hidden = true;
    this.stageNote.hidden = true;
    this.stage.append(this.compare.element);
    this.compare.shown();
    this.captionText.textContent = `${runs.length} run${runs.length === 1 ? "" : "s"} × ${recons.length} reconstructions${like ? ` · ${like.label}` : " · χ"}${runs.length > 3 ? " · scroll for more runs" : ""}`;
    this.renderHead();
    this.renderSteps();
  }

  /** A slice of `o` as a small canvas (cut on the server), for an off-screen comparison pane. */
  private async sliceCanvas(o: Output, plane: Plane): Promise<HTMLCanvasElement | undefined> {
    const t = await this.host.slice?.(o.path, plane, 0);
    if (!t) return undefined;
    const canvas = el("canvas");
    canvas.width = canvas.height = 240;
    const [min, max] = o.kind === "chi" ? [-0.1, 0.1] : percentileWindow(t.slice.values) ?? [0, 1];
    paintTile(canvas, t, min, max);
    return canvas;
  }

  /** The top area's Images | Analysis switch (Analysis: with per-structure statistics). */
  private topView: "images" | "analysis" = "images";
  private readonly viewSwitch = el("div", "run-view-switch");
  private readonly analysisBox = el("div", "run-analysis-box");
  private analysis: AnalysisPanel | undefined;

  /** The reconstructions Analysis shows: the compared ones, else the active one. */
  private statsRecons(): Recon[] {
    const all = this.recons();
    if (this.comparing.length >= 2) return all.filter((r) => this.comparing.includes(r.deriv));
    return all.filter((r) => r.deriv === this.activeSource);
  }

  private renderViewSwitch(): void {
    const s = this.state;
    const stats = !!s.sources && this.statsRecons().some((r) => hasStats(this.host.vfs, r.state));
    if (!stats && this.topView === "analysis") this.setTopView("images");
    this.viewSwitch.hidden = !stats;
    if (!stats) return;
    const buttons = (["images", "analysis"] as const).map((v) => {
      const b = el("button", `run-table-tab${this.topView === v ? " on" : ""}`, v === "images" ? "Images" : "Analysis");
      b.type = "button";
      b.addEventListener("click", () => this.setTopView(v));
      return b;
    });
    this.viewSwitch.replaceChildren(...buttons);
  }

  private setTopView(view: "images" | "analysis"): void {
    if (view === this.topView && (view !== "analysis" || this.analysis)) return;
    this.topView = view;
    this.renderViewSwitch();
    this.renderHead();
    if (view === "analysis") {
      this.dropPanes();
      this.gridArea.hidden = true;
      this.mainEl.hidden = true;
      this.analysisBox.hidden = false;
      this.renderAnalysis();
      return;
    }
    this.analysis = undefined;
    this.analysisBox.replaceChildren();
    this.analysisBox.hidden = true;
    this.viewSig = "";
    if (this.comparing.length >= 2) this.showCompareImages();
    else this.applySelectionAfterCompare();
  }

  /** Back to Images (a run opened from elsewhere while Analysis showed). */
  private leaveAnalysis(): void {
    if (this.topView !== "analysis") return;
    this.topView = "images";
    this.analysis = undefined;
    this.analysisBox.replaceChildren();
    this.analysisBox.hidden = true;
    this.renderViewSwitch();
  }

  private renderAnalysis(): void {
    const sources = this.statsRecons().map((r) => ({ state: r.state, name: r.name, colour: r.colour }));
    this.analysis = new AnalysisPanel({
      vfs: this.host.vfs, tuiSection: this.host.tuiSection,
      openRun: (run) => (this.table ? this.table.choose(run, "only") : undefined),
      save: (bytes, name, type) => this.host.save?.(bytes, name, type),
    }, sources);
    this.analysis.setScope(this.scope());
    this.analysisBox.replaceChildren(this.analysis.element);
  }

  /** The pipeline Pipeline, Analysis and Methods show. */
  private setActive(source: string): void {
    if (source === this.activeSource) return;
    this.activeSource = source;
    if (this.tab !== "images") this.showTab(this.tab);
    this.renderProcessing(true);
    this.renderViewSwitch();
    // The table's columns (status, time, memory) are the active reconstruction's: made again.
    this.renderTable();
    this.applyRunsFilter();
    this.grid?.rebuildTiles();
    this.renderHead();
  }

  /** The state of the active pipeline alone (for Pipeline, Analysis and Methods). */
  private activeState(): RunState {
    const s = this.state;
    if (!s.sources) return s;
    // The inputs: no results.
    if (this.activeSource === "") return { ...s, outputDir: "", steps: [], outputs: [], sources: undefined, variant: undefined, plans: undefined, done: undefined, peaks: undefined, running: undefined };
    const src = this.activeSource ?? s.sources[0]?.deriv;
    const part = s.sources.find((x) => x.deriv === src);
    if (part?.state) return part.state;
    return { ...s, outputDir: src ?? s.outputDir, variant: part?.name, steps: s.steps.filter((x) => this.srcOf(x) === src), outputs: s.outputs.filter((o) => this.srcOf(o) === src), sources: undefined };
  }

  private renderDetails(): void {
    const o = this.selectedOutput;
    if (o?.input) {
      // An input: what was acquired, from its sidecar and header, and View dataset.
      this.details.hidden = false;
      const facts = el("dl", "run-input-facts");
      const token = (this.detailsToken = (this.detailsToken ?? 0) + 1);
      void acquisitionFacts(this.host.vfs, o.path).then((list) => {
        if (token !== this.detailsToken) return;
        for (const [k, v] of list) facts.append(el("dt", "", k), el("dd", "", v));
      });
      const text = el("p", "", `The run's ${o.label.replace(" (input)", "").toLowerCase()} image as acquired: ${o.path.split("/").pop()}.`);
      if (this.host.viewInputs) {
        const go = el("button", "run-hint-link", "View dataset");
        go.type = "button";
        go.title = "This run in View dataset: its echoes, sidecar and the other runs";
        go.addEventListener("click", () => this.host.viewInputs?.(this.state.bidsDir, o.run));
        text.append(" ", go);
      }
      this.details.replaceChildren(el("strong", "", o.label), text, facts);
      return;
    }
    const about = o && explain(o);
    this.details.hidden = !about;
    if (!o || !about) return this.details.replaceChildren();
    const [what, section] = about;
    const text = el("p", "", what);
    if (section && this.host.tuiSection) {
      const go = el("button", "run-hint-link", section);
      go.type = "button";
      go.title = `Open the TUI on its ${section} section`;
      go.addEventListener("click", () => this.host.tuiSection?.(section));
      text.append(" Set in ", go, ".");
    }
    this.details.replaceChildren(el("strong", "", o.label), text);
  }

  private stepItem(step: Step | undefined, outputs: Output[], shown: Set<string | undefined>, compared: Set<string>): HTMLElement {
    const state = !step ? "done" : step.stopped ? "stopped" : step.failed ? "failed" : step.seconds === undefined ? "running" : step.cached ? "cached" : "done";
    const item = el("li", `run-step ${state}`);
    const head = el("div", "run-step-head");
    const mark = el("span", state === "running" ? "run-spinner" : "run-dot");
    const label = el("span", "run-step-label", step?.label ?? "Other outputs");
    const time = el("span", "run-step-time", !step ? "" : step.stopped ? "stopped" : step.failed ? "did not finish" : step.cached ? "cached" : step.seconds === undefined ? "" : seconds(step.seconds));
    if (step?.cached && step.was) {
      time.append(el("span", "run-step-was", ` · ${seconds(step.was)}`));
      time.title = `Reused from an earlier run; it took ${seconds(step.was)} then`;
    }
    head.append(mark, label, time);
    if (step && this.state.runs.length > 1) head.title = step.run;
    item.append(head);
    if (outputs.length) {
      const list = el("ul", "run-step-outputs");
      list.append(...groupOutputs(outputs).map((g) => this.outputRow(g, shown, compared)));
      item.append(list);
    }
    return item;
  }

  /** One output (or one per-echo group) as a row: icon, name, echo chips, badges, actions. */
  private outputRow(group: OutputGroup, shown: Set<string | undefined>, compared: Set<string>): HTMLElement {
    const { outputs, label, key } = group;
    const echoes = outputs.map((o) => echoOf(o.path));
    const isEchoGroup = outputs.length > 1 && echoes.every((e) => e !== undefined);
    const picked = isEchoGroup ? (this.echoes.get(key) ?? echoes[0]!) : undefined;
    const current = outputs.find((o) => shown.has(o.path));
    const inCompare = outputs.some((o) => compared.has(o.path));
    const main = isEchoGroup ? outputs[echoes.indexOf(picked!)] ?? outputs[0] : outputs[0];
    const final = main.kind === "chi" && main.published;
    const isMask = main.kind === "mask";
    const maskOn = isMask && this.masks.findIndex((m) => m.path === main.path);
    const row = el("li", `run-output${current && !this.compared.length ? " current" : ""}${inCompare ? " compared" : ""}${final ? " final" : ""}`);
    row.dataset.kind = main.kind;
    row.dataset.label = label;
    const open = el("button", "run-output-main");
    open.type = "button";
    open.title = `${shownPaths(main.path)}${NIFTI.test(main.path) ? `\n${isMask ? "Click: on or off over the image" : "Click: show"} · Ctrl/Shift-click: side by side` : ""}`;
    const icon = el("span", "run-output-icon");
    const on = typeof maskOn === "number" && maskOn >= 0;
    if (isMask) {
      icon.classList.toggle("on", on);
      if (on) icon.style.color = `var(--mask-${MASK_COLOURS[maskOn % MASK_COLOURS.length]})`;
      icon.innerHTML = on
        ? '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" fill="currentColor" fill-opacity=".55"/></svg>'
        : '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8"/></svg>';
      open.setAttribute("aria-pressed", String(on));
    } else {
      icon.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M4 12h16M12 4v16" opacity=".5"/></svg>';
    }
    open.append(icon, el("span", "run-output-label", isEchoGroup ? `${label} · ${outputs.length} echoes` : label));
    if (final) open.append(el("span", "run-badge accent", "χ map"));
    else if (main.published) open.append(el("span", "run-badge", "result"));
    open.addEventListener("click", (event) => {
      if (this.mode === "grid" && !this.gridArea.hidden && NIFTI.test(main.path)) return this.gridPick(main, isEchoGroup ? picked : undefined, event);
      return NIFTI.test(main.path) ? this.pick(main, event) : this.host.openFile(main.path);
    });
    row.append(open);
    const tools = el("span", "run-output-tools");
    if (isEchoGroup) {
      const chips = el("span", "run-echoes");
      outputs.forEach((o, i) => {
        const chip = el("button", `run-echo${shown.has(o.path) ? " current" : ""}`, String(echoes[i]));
        chip.type = "button";
        chip.title = `Echo ${echoes[i]}`;
        chip.addEventListener("click", (event) => {
          this.echoes.set(key, echoes[i]!);
          if (this.mode === "grid" && !this.gridArea.hidden) return this.gridPick(o, echoes[i], event);
          this.pick(o, event);
        });
        chips.append(chip);
      });
      row.append(chips);
    }
    // Tune: only the Masking step's own mask, which its settings make.
    if (isMask && main.step === "mask" && NIFTI.test(main.path) && this.host.tuneMask) {
      const tune = el("button", "run-tune", "Tune");
      tune.type = "button";
      tune.title = "Load this run's settings into the TUI's Masking section and preview its mask beside it";
      tune.addEventListener("click", () => this.host.tuneMask?.(this.state, main.run));
      tools.append(tune);
    }
    const tab = el("button", "run-open");
    tab.type = "button";
    tab.title = `Open ${main.path.split("/").pop()} in a tab of its own`;
    tab.setAttribute("aria-label", tab.title);
    tab.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M14 4h6v6M20 4l-8 8"/><path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/></svg>';
    tab.addEventListener("click", () => this.host.openFile(main.path));
    tools.append(tab);
    row.append(tools);
    return row;
  }

  private finish(): void {
    const s = this.activeState();
    this.renderHead();
    const chi = chiMap(s, s.runs.length > 1 ? this.selected : undefined);
    // No results (the dataset view): the last echo's magnitude.
    const magnitude = !chi && this.selected ? this.inputsOf(this.selected).filter((o) => o.label === "Magnitude (input)").pop() : undefined;
    if (magnitude) this.show(magnitude);
    // The run lands on its χ map (the run shown's).
    if (chi) {
      this.following = true;
      this.followBox.checked = true;
      this.show(chiMap(s, this.selected) ?? chi);
      if (s.saved) {
        this.following = false;
        this.followBox.checked = false;
      }
    }
    if (!s.saved && s.finished?.ok) this.captionText.textContent = `Finished: ${this.captionText.textContent}`;
    if (this.tab !== "images") this.showTab(this.tab);
    // Results of several runs open on their tiles; one run (or a run that just ran) on its images.
    if (s.saved && s.runs.length > 1) {
      this.showGrid();
      if (this.state.sources && this.grid && this.grid.choice.source === undefined) {
        const first = chiMap(s, s.runs[0]) ?? s.outputs.find((o) => o.kind === "chi");
        if (first) this.grid.setOutput(first.label, undefined, this.activeSource);
        else {
          const last = this.inputsOf(s.runs[0]).filter((o) => o.label === "Magnitude (input)").pop();
          if (last) this.grid.setOutput(last.label, echoOf(last.path), "");
        }
        this.renderSteps();
      }
    }
  }
}
