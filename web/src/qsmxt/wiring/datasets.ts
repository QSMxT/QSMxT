/**
 * The Dataset tabs (views/dataset/): what a run view needs of the page, each dataset's model and
 * view, running runs again, the custom masks' host, a dataset's problems, a pipeline's details
 * tab, and the BIDS builder.
 */
import { toast } from "../../app/ui.ts";
import { blobUrl } from "../../app/viewers.ts";
import { fromPage } from "../../protocol/index.ts";
import { AppStore } from "../../store/app.ts";
import { BidsWizard } from "../bidswizard.ts";
import type { CustomMaskHost } from "../custommasks.ts";
import { datasetOf, variantOf } from "../datamodel.ts";
import { PRESETS, quote, runQsm } from "../guide.ts";
import { PipelineView } from "../pipelineview.ts";
import { runMenu } from "../pipelines.ts";
import type { MenuEntry } from "../runhead.ts";
import { chooseIn } from "../tuilink.ts";
import { RunView, type RunState, type RunViewHost, type ViewModel } from "../views/dataset/view.ts";
import type { ExtraView } from "../views/dataset/extras.ts";
import { dataPath, type Page } from "./page.ts";

export type DatasetViews = ReturnType<typeof createDatasetViews>;

export function createDatasetViews(page: Page) {
  const { vfs, dock, backend, app } = page;
  /** What a run view needs of the page, live or read back from disk. */
  function resultsHost(): Omit<RunViewHost, "changed"> {
    return {
      vfs, openFile: (path, mode) => page.files.openFile(path, mode), download: (dir) => page.files.downloadZip(dir),
      openOwnTab: (path) => page.files.openFile(path, false, { ownTab: true }),
      downloadRun: (state, run) => page.files.downloadRun(state, run),
      tuneMask: (state, run) => {
        const config = `${state.outputDir}/pipeline_config.toml`;
        page.mask.designMask(state.bidsDir, { run, config: vfs.exists(config) ? config : undefined });
      },
      tuiSection: (section, bids) => page.tui.tuiOn({ ...(bids ? { set: { bids_dir: bids } } : {}), tab: "reconstruction", section }),
      attachExtras: (view) => page.tui.attach(view),
      note: (text) => toast(text, "info"),
      reveal: (path) => {
        const rel = dataPath(path);
        page.sideTab("files");
        if (rel) page.files.explorer.expand(rel);
      },
      rerun: (state, runs) => rerunRuns(state, runs),
      masks: customMaskHost(),
      viewInputs: (bids, run) => viewDataset(bids, run, ""),
      canWrite: !page.uploadsOff,
      dicompare: (bids) => page.dicompare.section(bids),
      show: (pipeline, dataset, run, urgent) => page.checks.pipelineShow(pipeline, dataset, run, urgent),
      diff: (a, b, dataset) => backend.call("pipelines.diff", { a, b, dataset: dataset ? fromPage(dataset) : null }),
      pipelines: (bids) => backend.call("pipelines.list", { dataset: fromPage(bids) }),
      call: backend.call,
      // A server from before compose.offers does not list it: no "Run on this…" entries.
      ...(page.nativeLink?.server && !page.nativeLink.server.capabilities.includes("compose.offers") ? {}
        : { offers: (bids: string, sets: string[], runs: string[] = []) => backend.call("compose.offers", { dataset: fromPage(bids), sets, runs }) }),
      results: (bids) => app.listOf(bids),
      command: (line) => page.commands.command(line),
      deleteData: (path) => void page.deleting.deleteData(path),
      refresh: (bids) => { app.refresh(bids); viewDataset(bids); page.datasetsSoon(); page.welcome.refresh(); },
      noteAction: (text, label, run) => toast(text, "info", { label, run }),
      tuiOn: (bids, runs) => page.tui.tuiOn({ ...chooseIn(bids), include: runs }),
      deleteRunResults: (deriv, run) => page.deleting.deleteRunResults(deriv, run),
      logs: { of: (bids) => page.jobs.logsOf(bids), subscribe: (listener) => page.jobs.onLogs(listener) },
      runOn: (bids, runs, anchor) => {
        const found = page.recogniser.found.get(bids);
        runMenu(page.pipelinesHost, anchor, bids, runs, found?.kind === "bids" ? found.report : undefined);
      },
      report: (bids) => { const f = page.recogniser.found.get(bids); return f?.kind === "bids" ? f.report : undefined; },
      slice: nativeSlicer,
      save: (bytes, name, type) => {
        if (page.downloadsOff) return toast(backend.refusal("download"), "info");
        const link = document.createElement("a");
        link.href = blobUrl(bytes, type);
        link.download = name;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 30000);
      },
    };
  }

  /** Natively, tiles' slices are cut on the server. */
  const nativeSlicer = backend.slice;

  /** The BIDS dataset folder `path` is (or is inside), as QSMxT recognised it; the innermost. */
  function datasetFor(path: string): string | undefined {
    const p = path.replace(/\/+$/, "");
    let best: string | undefined;
    for (const f of page.recogniser.found.values()) {
      if (f.kind !== "bids" || (p !== f.path && !p.startsWith(`${f.path}/`))) continue;
      if (!best || f.path.length > best.length) best = f.path;
    }
    return best;
  }

  /** A dataset's runs as `qsmxt validate` lists them (none until it has been checked). */
  function inputsOf(bids: string): string[] {
    const found = page.recogniser.found.get(bids);
    return found?.kind === "bids" && found.report ? found.report.runs.map((r) => r.key) : [];
  }

  /** What a Dataset tab draws (its model in the store), or a run's own tab (`going`: none laid over). */
  function viewModel(key: string): ViewModel {
    return {
      key, state: () => app.state(key) ?? { bidsDir: "", outputDir: "", runs: [], steps: [], outputs: [], warnings: [] },
      going: () => app.goingOn(key), feed: app.feed(key), ui: app.uiOf(key),
    };
  }

  /** Each open Dataset tab's view, and what its model was read from (its folders and runs). */
  const openDatasets = new Map<string, RunView>();
  const datasetSigs = new Map<string, string>();
  const datasetSig = (bids: string) => `${resultsFolders(bids).join("|")}#${inputsOf(bids).join()}`;

  /** A dataset's results folders as its files show them (their names only: QSMxT says what they hold). */
  function resultsFolders(bids: string): string[] {
    const out: string[] = [];
    if (vfs.exists(`${bids}/derivatives/qsmxt`)) out.push(`${bids}/derivatives/qsmxt`);
    try {
      for (const [name, node] of vfs.list(`${bids}/derivatives/qsmxt-variants`)) if (node.kind === "dir" && node.children.size) out.push(name);
    } catch {}
    return out;
  }

  /** The dataset's model read again when its folders or runs changed since it was read. */
  function refreshIfChanged(bids: string): void {
    const sig = datasetSig(bids);
    if (datasetSigs.get(bids) === sig) return;
    datasetSigs.set(bids, sig);
    app.refresh(bids);
  }

  /**
   * The Dataset tab (one per dataset): its inputs, and every results set it has (the plain results,
   * then each variant's) as sections of one view (views/dataset/view.ts), with any run going on it. Never closed
   * to refresh: when its folders change, its model is read again and the view keeps its place.
   * `source`: the results set to open on (else the one written last); "" for no particular one.
   * `run`: the run to show.
   */
  function viewDataset(bids: string, run?: string, source?: string, justRead = false): void {
    const id = AppStore.datasetKey(bids);
    const open = openDatasets.get(bids);
    if (open && dock.has(id)) {
      refreshIfChanged(bids);
      dock.focus(id);
      if (source) open.showSource(source);
      if (run) open.selectRun(run);
      return;
    }
    const name = bids.replace(/^\/data\/?/, "");
    // Its results as QSMxT reports them, first (once; then read again in the background).
    if (!app.loaded.has(bids)) {
      void app.load(bids).then(() => viewDataset(bids, run, source, true));
      return;
    }
    if (!justRead) void app.refresh(bids);
    datasetSigs.set(bids, datasetSig(bids));
    if (!app.state(id)?.runs.length) return toast(`${name} has not been checked as a BIDS dataset yet.`, "info");
    const view = new RunView(resultsHost(), viewModel(id));
    lastResults = new WeakRef(view);
    openDatasets.set(bids, view);
    page.files.openView(id, `Dataset · ${name}`, { element: view.element, shown: () => view.shown(), get niivue() { return view.niivue; }, dispose: () => { view.dispose(); if (openDatasets.get(bids) === view) { openDatasets.delete(bids); page.jobs.datasetClosed(bids); } } }, bids, undefined, false);
    if (source) view.showSource(source);
    // View dataset opens on its Overview; View results (a results set named) on its images.
    if (source === undefined && !run) view.openOverview();
    if (run) view.selectRun(run);
    const waiting = pending.get(bids) ?? [];
    pending.delete(bids);
    for (const f of waiting) f(view);
  }

  /** What was asked of a Dataset tab while it was being opened (a log, a file shown). */
  const pending = new Map<string, ((view: RunView) => void)[]>();

  /** `f` on dataset `bids`'s Dataset tab, in front (opened first if need be). */
  function withView(bids: string, f: (view: RunView) => void): void {
    const open = openDatasets.get(bids);
    if (open && dock.has(AppStore.datasetKey(bids))) {
      dock.focus(AppStore.datasetKey(bids));
      f(open);
      return;
    }
    pending.set(bids, [...(pending.get(bids) ?? []), f]);
    viewDataset(bids);
  }

  /** Log `id` (a command on `bids`), in its Dataset tab's Log tab (opened if need be). */
  function showLog(bids: string, id: string): void {
    withView(bids, (view) => view.showLog(id));
  }

  /** The dataset whose tab `path` opens in: one QSMxT has checked, with runs (else a tab of its own). */
  function viewableDataset(path: string): string | undefined {
    const bids = datasetFor(path);
    const found = bids ? page.recogniser.found.get(bids) : undefined;
    return found?.kind === "bids" && found.status === "done" && found.report?.runs.length ? bids : undefined;
  }

  /**
   * A dataset's file, in its Dataset tab: an image of its runs (an input, or a reconstruction's
   * output) in the Data view's viewer on that run and source; anything else (README, configs,
   * methods.md, a log, an intermediate image) in its File view. False: not a dataset's.
   */
  function openInDataset(path: string, mode: boolean | "edit" | "view", replace = false): boolean {
    const bids = viewableDataset(path);
    if (!bids) return false;
    withView(bids, (view) => {
      if (/\.nii(\.gz)?$/i.test(path) && view.openPath(path)) return;
      void fileInView(view, path, mode, replace);
    });
    return true;
  }

  /** `path`'s panel (files.ts) in `view`'s File view; the one there before, if unsaved, asked about first. */
  async function fileInView(view: RunView, path: string, mode: boolean | "edit" | "view", replace: boolean): Promise<void> {
    const old = view.extras.get("file") as (ExtraView & { path?: string; editing?: boolean }) | undefined;
    const wantsEditor = mode === true || mode === "edit";
    if (old?.path === path && !replace && !(wantsEditor && !old.editing)) return view.showTab("file");
    if (old && !replace && old.confirmClose && !await old.confirmClose()) return;
    let extra: ExtraView & { path: string; editing: boolean };
    const made = page.files.filePanel(path, mode, {
      isPreview: () => false,
      setDirty: (_p, dirty) => {
        extra.dirty = dirty;
        view.renderExtraTabs();
      },
      pin: () => {},
      reopen: (p, next) => void fileInView(view, p, next, true),
    });
    if (!made) return;
    extra = {
      label: made.name, tooltip: path, element: made.element, path, editing: made.editing,
      shown: () => made.view.shown?.(), focus: () => made.view.focus?.(),
      confirmClose: () => made.confirmClose(),
      close: async () => { if (await made.confirmClose()) view.setExtra("file", undefined); },
      dispose: () => made.dispose(),
    };
    view.setExtra("file", extra);
  }

  /** A view of a dataset's file (its metadata, an overlay) in that dataset's File view; false when not a dataset's. */
  function showInDataset(path: string, shown: Omit<ExtraView, "close">): boolean {
    const bids = viewableDataset(path);
    if (!bids) return false;
    withView(bids, (view) => view.setExtra("file", { ...shown, close: () => view.setExtra("file", undefined) }));
    return true;
  }

  /** `path` over `base`, both images of one dataset's runs: in its Data view's viewer. False otherwise. */
  function overlayInDataset(path: string, base: string): boolean {
    const bids = viewableDataset(path);
    if (!bids || viewableDataset(base) !== bids) return false;
    const view = openDatasets.get(bids);
    // Only when the dataset's model has both (else the overlay's own view, in its File view).
    const key = AppStore.datasetKey(bids);
    const outputs = app.state(key)?.outputs ?? [];
    const known = (p: string) => outputs.some((o) => o.path === p) || !!view?.state.runs.some((r) => view.inputsOf(r).some((o) => o.path === p));
    if (!known(path) || !known(base)) return false;
    withView(bids, (v) => { v.overlay(path, base); });
    return true;
  }

  /**
   * Runs `runs` again with the settings the results were made with (the derivatives folder's
   * pipeline_config.toml), a process per run as any run of several.
   */
  function rerunRuns(state: RunState, runs: string[]): void {
    const out = datasetOf(state.outputDir);
    const config = `${state.outputDir}/pipeline_config.toml`;
    // A variant's runs again go to that variant.
    const variant = variantOf(state.outputDir);
    const words = ["qsmxt", "run", quote(state.bidsDir), ...(out && out !== state.bidsDir ? [quote(out)] : []), ...(variant ? ["--variant", quote(variant)] : []),
      ...(vfs.exists(config) ? ["--config", quote(config)] : []), "--include", ...runs.map(quote)];
    void page.commands.command(words.join(" "));
  }

  /** What the custom masks' lists need: removing one, and the TUI told when none is left. */
  function customMaskHost(): CustomMaskHost {
    return {
      vfs, openFile: (path) => page.files.openFile(path),
      stopUsing: () => {
        const sent = page.shell.sendToTui({ flags: ["--use-custom-masks="] });
        for (const t of page.tui.datasetTuis) t.send({ flags: ["--use-custom-masks="] });
        return sent || page.tui.datasetTuis.length > 0;
      },
      note: (text) => toast(text, "info"),
      changed: () => { void page.files.explorer.refresh(); page.datasets.soon(); },
    };
  }


  /** The results view opened last, while it is open (for tests). */
  let lastResults: WeakRef<RunView> | undefined;

  /** A dataset's results as they are on disk (results.ts), in the run view: from Welcome and the file list. */
  function viewResults(deriv: string, run?: string): void {
    // One Dataset tab: its results set chosen.
    viewDataset(datasetOf(deriv), run, deriv);
  }

  /**
   * A dataset's problems (Details): the Dataset view, its table on the runs with problems and the
   * dataset's own above them; a dataset with no runs at all, its problems in a note.
   */
  function viewProblems(bids: string): void {
    const found = page.recogniser.found.get(bids);
    const report = found?.kind === "bids" ? found.report : undefined;
    if (!report?.runs.length) return toast(report?.problems.join(" · ") || (found?.kind === "bids" && found.error) || "No problems recorded.", "info");
    withView(bids, (view) => view.showProblems());
  }

  /**
   * A pipeline's details (the Pipelines sidebar): a dataset's own saved pipeline in that dataset's
   * Pipeline view; the library's and built-in ones in a tab, a preview the next one replaces, or kept.
   */
  function showPipeline(p: { key: string; arg: string; name: string; dataset?: string; unavailable?: string }, actions: (anchor: HTMLElement) => MenuEntry[], pin: boolean): void {
    const own = p.dataset && viewableDataset(p.dataset);
    if (own) {
      withView(own, (view) => {
        view.ui.savedPipeline = { key: p.key, arg: p.arg, name: p.name, actions };
        if (view.tab === "pipeline") view.renderPipeline();
        else view.showTab("pipeline");
      });
      return;
    }
    const id = `pipeline:${p.key}`;
    if (dock.has(id)) {
      if (pin) dock.pin(id);
      dock.focus(id);
      return;
    }
    const view = new PipelineView({ show: (pipeline, dataset, run) => page.checks.pipelineShow(pipeline, dataset, run, true), note: (text) => toast(text, "info"), actions }, p.arg, p.dataset, p.unavailable);
    dock.open({
      id, title: `Pipeline · ${p.name}`, tooltip: `${p.name}${p.dataset ? ` (${p.dataset})` : ""}`, preview: !pin, position: dock.mainPosition(),
      view: { element: view.element },
    });
  }

  // The BIDS builder: one tab, started again on each "Build BIDS from these…".
  let bidsWizard: BidsWizard | undefined;
  function openBidsBuilder(files: string[], target: string): void {
    if (bidsWizard && dock.has("bids:")) {
      bidsWizard.restart(files, target);
      dock.focus("bids:");
      return;
    }
    bidsWizard = new BidsWizard({
      vfs, ask: page.qsmxtSays, command: page.commands.command,
      runQsm: (dir) => void page.commands.command(runQsm(dir, PRESETS[0][1])),
      tui: page.tui.tui,
      reveal: (dir) => {
        const rel = dataPath(dir);
        if (rel) page.files.explorer.expand(rel);
        void page.files.explorer.refresh();
        page.recogniser.recheck(dir);
      },
    }, files, target);
    page.openPanel({ id: "bids:", title: "Build BIDS", tooltip: "BIDS builder: qsmxt nifti-convert", view: bidsWizard, onClose: () => { bidsWizard = undefined; } });
  }
  return {
    resultsHost, inputsOf, showLog, datasetFor, viewableDataset, withView, openInDataset, showInDataset, overlayInDataset, viewModel, openDatasets, refreshIfChanged, viewDataset, rerunRuns, customMaskHost, viewResults, viewProblems,
    showPipeline, openBidsBuilder,
    /** The results view opened last, while it is open (for tests). */
    get lastResults(): WeakRef<RunView> | undefined { return lastResults; },
    get bidsWizard(): BidsWizard | undefined { return bidsWizard; },
  };
}
