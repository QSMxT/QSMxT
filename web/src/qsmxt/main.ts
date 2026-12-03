/**
 * QSMxT in the browser (qsmxt.html): the qsmxt CLI and TUI, compiled to WebAssembly (WASI with
 * threads), in an xterm.js terminal, with the files at /data in an explorer and NiiVue tabs, all
 * in a docking layout (dock.ts).
 */
import { datasetOf, variantOf } from "./datamodel.ts";
import { setRealRoot, shownPaths } from "../app/paths.ts";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ILink } from "@xterm/xterm";
import { Gunzip } from "fflate";
import { Explorer } from "../app/explorer.ts";
import { formatSize, type Entry } from "../app/files.ts";
import { ask, askChoice, toast } from "../app/ui.ts";
import { blobUrl, editable, editor, viewFor, type View } from "../app/viewers.ts";
import type { Dcm2niixRequest, Dcm2niixResult } from "./dcm2niix-worker.ts";
import { BidsWizard } from "./bidswizard.ts";
import { Dock, type PanelHandle, type PanelSpec } from "./dock.ts";
import { Guide, PRESETS, quote, runQsm } from "./guide.ts";
import { Jobs } from "./jobs.ts";
import type { HostCalls } from "./process.ts";
import type { Backend, QsmxtProcess } from "../backend/backend.ts";
import { nativeBackend } from "../backend/native.ts";
import { wasiBackend } from "../backend/wasi.ts";
import { NativeLink, probeNative } from "./native.ts";
import { pickFolder } from "./folderpicker.ts";
import { MaskPreview } from "./mask/preview.ts";
import type { Spawn } from "./mask/server.ts";
import { DataStore, storageUse } from "./persist.ts";
import { niftiOf, Recogniser, type QuietResult, type ValidateReport } from "./recognise.ts";
import { overlayKind } from "./outputs.ts";
import { datasetState as resultsState, folderState } from "../model/results.ts";
import { fromPage, toPage, type ApiError, type PipelineDetail, type PipelineRef } from "../protocol/index.ts";
import { gb, lineOf, MEMORY_WARN_BYTES, planOf, splitScript, splittable } from "./split.ts";
import { RunView, runStatus, type RunState, type RunViewHost, type ViewModel } from "./runview.ts";
import { AppStore, type LiveInfo } from "../store/app.ts";
import { isTuiEvent, parseEvent } from "../model/events.ts";
import { liveState, type LiveRun } from "../model/reducer.ts";
import { ActivityIndicator, type Task } from "./activity.ts";
import { LinkedFolders, linkingSupported } from "./linked.ts";
import type { CustomMaskHost } from "./custommasks.ts";
import { downloadZip as zipDownload, type ZipItem } from "./download.ts";
import { LIBRARY, runMenu, saveTuiAsPipeline, type PipelinesHost } from "./pipelines.ts";
import { PipelineView } from "./pipelineview.ts";
import type { MenuEntry } from "./runhead.ts";
import { stopAndClose } from "./jobs.ts";
import { PipelinesPanel } from "./pipelinespanel.ts";
import { sampleProcess } from "./resources.ts";
import { QuietServer } from "./quietserver.ts";
import { DatasetsView } from "./datasets.ts";
import { TuiPreviewView, type TuiPreview } from "./tuipreview.ts";
import { Shell, words } from "./shell.ts";
import { fitWhole, tokens, terminalOptions, useWebgl, whenFontReady } from "./termstyle.ts";
import { chooseIn, type TuiMask, type TuiMessage, type TuiState } from "./tuilink.ts";
import { isLoaded, resolvePath, splitPath, Vfs, VfsError } from "./vfs.ts";
import { layeredView, layerStyle } from "./volumes.ts";
import { Welcome, welcomeOnStart } from "./welcome.ts";

const $ = <T extends HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const params = new URLSearchParams(location.search);
// Served by `qsmxt web` (native.ts): QSMxT runs on the server, natively, on its files.
const nativeHello = params.get("backend") === "wasm" ? undefined : await probeNative();
const nativeLink = nativeHello ? new NativeLink(nativeHello) : undefined;
const WASM_URL = params.get("wasm") ?? new URL("qsmxt/qsmxt.wasm", document.baseURI).href;
const EXAMPLE_BASE = "https://huggingface.co/datasets/qsmxt/qsm-example-data/resolve/main";
const EXAMPLE_DIR = "/data/qsm-example";
/** In the example's folder while it downloads ([`fetchExample`]). */
const EXAMPLE_MARKER = ".downloading";
const status = $("#runtime");

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * The header's loading and failure line (QSMxT loading, or why it cannot run). Once ready it
 * goes: the activity indicator says what runs from then on.
 */
function setStatus(text: string, kind: "" | "ready" | "failed" | "busy" | "native" = ""): void {
  status.textContent = text;
  status.className = kind;
  status.hidden = kind === "ready";
}

const progress = $<HTMLProgressElement>("#progress");
function showProgress(label: string, done: number, total: number): void {
  progress.hidden = false;
  progress.max = total || 1;
  progress.value = total ? done : 0;
  if (!total) progress.removeAttribute("value");
  progress.title = label;
  setStatus(`${label} ${formatSize(done)}${total ? ` of ${formatSize(total)}` : ""}`, "busy");
}
function hideProgress(): void {
  progress.hidden = true;
}

// Cross-origin isolation, which shared wasm memory (threads) needs: a static host cannot set the
// headers, so a service worker adds them and the page reloads under it once. QSMxT's own worker
// (public/qsmxt-sw.js, scope "./qsmxt": this page and qsmxt/) does what isolation.js does for the
// site's other pages, and keeps the app for offline use (an installable app, qsmxt.webmanifest).
async function isolate(): Promise<boolean> {
  // Native: no shared wasm memory needed.
  if (nativeLink) return true;
  if (!("serviceWorker" in navigator)) return crossOriginIsolated;
  // Its own scope: qsmxt.html and qsmxt/ beside other pages (neurodesktop.wasm), or its folder
  // (qsmbly's terminal/), the longest scope there, so the site's other worker keeps its pages.
  const scope = /\/qsmxt\.html$/.test(location.pathname) ? "./qsmxt" : "./";
  const register = () => navigator.serviceWorker.register(new URL("qsmxt-sw.js", document.baseURI), { scope });
  if (crossOriginIsolated) {
    // A new version of the worker takes over mid-session (it skips waiting and claims the page):
    // the page itself is still the old one until reloaded.
    if (navigator.serviceWorker.controller) {
      navigator.serviceWorker.addEventListener("controllerchange", () => {
        toast("QSMxT was updated.", "info", { label: "Reload", run: () => location.reload() });
      }, { once: true });
    }
    // Isolated already (the server's headers, or a worker): the app's worker for next time.
    void register().catch((error) => console.warn("qsmxt: the offline service worker did not register", error));
    return true;
  }
  if (navigator.serviceWorker.controller && sessionStorage.getItem("qsmxt-isolation-reload")) return false;
  await register();
  await navigator.serviceWorker.ready;
  sessionStorage.setItem("qsmxt-isolation-reload", "1");
  location.reload();
  return new Promise(() => {});
}

// The file system: /data is the workspace, /tmp and the caches are QSMxT's own.
const vfs = new Vfs();
vfs.mkdirp("/data");
vfs.mkdirp("/tmp");
vfs.mkdirp("/home/qsmxt");
vfs.mkdirp("/cache/models");

/** Where QSMxT runs (backend/): natively on the server, else in this browser. */
const backend: Backend = nativeLink && nativeHello ? nativeBackend(nativeLink, nativeHello) : wasiBackend(vfs, () => module, () => host, () => environment());
const downloadsOff = !backend.canDownload;
const uploadsOff = !backend.canUpload;
if (downloadsOff) document.body.classList.add("no-download");
if (uploadsOff) document.body.classList.add("no-upload");

/** The explorer's view of /data (paths relative to it). */
const workspace = {
  abs: (path: string) => `/data${path ? `/${path}` : ""}`,
  async list(path: string): Promise<Entry[]> {
    return vfs.list(this.abs(path))
      // The saved pipelines' folder is shown in the Datasets tab's Pipelines, not as files.
      .filter(([name]) => path || name !== ".qsmxt")
      .map(([name, node]) => ({ name, path: path ? `${path}/${name}` : name, dir: node.kind === "dir", size: node.kind === "file" ? node.size : undefined }))
      .sort((a, b) => Number(b.dir) - Number(a.dir) || a.name.localeCompare(b.name));
  },
  async read(path: string): Promise<Uint8Array> {
    return (await vfs.load(this.abs(path))).slice();
  },
  async write(path: string, bytes: Uint8Array): Promise<void> {
    vfs.writeFile(this.abs(path), bytes);
  },
  async remove(path: string): Promise<void> {
    vfs.remove(this.abs(path));
  },
  async rename(from: string, to: string): Promise<void> {
    if (vfs.exists(this.abs(to))) throw new Error(`/data/${to} already exists`);
    vfs.rename(this.abs(from), this.abs(to));
  },
  async mkdir(path: string): Promise<void> {
    vfs.mkdirp(this.abs(path));
  },
  async exists(path: string): Promise<boolean> {
    return vfs.exists(this.abs(path));
  },
  async unique(dir: string, name: string): Promise<string> {
    const dot = name.indexOf(".");
    const [stem, extension] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ""];
    for (let i = 0; ; i++) {
      const candidate = `${dir ? `${dir}/` : ""}${stem}${i ? `-${i}` : ""}${extension}`;
      if (!vfs.exists(this.abs(candidate))) return candidate;
    }
  },
};

// The dock: every content area (files, a run, metadata, the terminal) is a panel with a tab.

const dock = new Dock($("#dock"));
/** Unsaved editors, by panel id. */
const unsaved = new Set<string>();

function button(label: string, title: string, onClick: (event: MouseEvent) => void): HTMLButtonElement {
  const element = document.createElement("button");
  element.type = "button";
  element.textContent = label;
  element.title = title;
  element.addEventListener("click", onClick);
  return element;
}

function dataPath(abs: string): string | undefined {
  return abs === "/data" ? "" : abs.startsWith("/data/") ? abs.slice(6) : undefined;
}

dock.onActive((id) => {
  if (id !== undefined) explorer.highlight(dataPath(id));
});

/** Formats shown rendered on Preview: the editor is the default view of every text file. */
const PREVIEW = /\.(md|markdown|csv|tsv)$/i;

/** The open file panels, by panel id (the file's path): how each follows its file's moves. */
const fileTabs = new Map<string, { editing: boolean; canEdit: boolean; moved(to: string): void }>();

interface OpenOptions {
  /** A preview tab (a single click in the explorer): the next preview replaces it. */
  preview?: boolean;
  /** Read the file again into its open panel (Reload, Edit, Preview), instead of showing it. */
  replace?: boolean;
}

/**
 * Opens the file at absolute `path` in a panel. Text opens in the editor (`"view"`: rendered or
 * read-only instead); other files in their viewer. A file that is open already is shown (and
 * kept, if it was a preview), unless `replace` or a request to edit it asks for it again.
 */
function openFile(path: string, mode: boolean | "edit" | "view" = false, options: OpenOptions = {}): void {
  // A file kept in the browser and not read yet: read first, then opened.
  const stored = vfs.lookup(path);
  if (stored?.kind === "file" && !isLoaded(stored)) {
    void vfs.ensure(stored).then(() => openFile(path, mode, options), (error) => toast(`Could not read ${path}: ${errorText(error)}`));
    return;
  }
  const open = fileTabs.get(path);
  const wantsEditor = mode === true || mode === "edit";
  if (open && dock.has(path) && !options.replace && !(wantsEditor && open.canEdit && !open.editing)) {
    if (!options.preview) dock.pin(path);
    dock.focus(path);
    return;
  }
  let name = path.split("/").pop()!;
  let bytes: Uint8Array;
  try {
    bytes = vfs.readFile(path).slice();
  } catch (error) {
    toast(`Could not open ${path}: ${errorText(error)}`);
    return;
  }
  const canEdit = editable(name, bytes);
  // Rendered by default: HTML reports. Everything else that is text opens in the editor.
  const editing = canEdit && (wantsEditor || (mode === false && !/\.html?$/i.test(name)));
  // The file's path now: a move in the explorer changes it (and the panel's id).
  const file = { path };
  const dirty = document.createElement("span");
  dirty.className = "dirty";
  const where = document.createElement("code");
  where.textContent = `${path} · ${formatSize(bytes.length)}`;
  const view: View & { save?: () => void } = editing
    ? editor(name, bytes, async (contents) => {
      // Moved or deleted outside this tab (by a command or the shell): saving would bring it back
      // at the old place, so ask first.
      if (!vfs.exists(file.path) && !await ask(`${file.path} was moved or deleted since it was opened. Save it there again?`, { confirm: "Save it there" })) return;
      vfs.writeFile(file.path, contents.slice());
      where.textContent = `${file.path} · ${formatSize(contents.length)}`;
      dirty.textContent = "";
      unsaved.delete(file.path);
      dock.handle(file.path).setDirty(false);
    }, (changed) => {
      dirty.textContent = changed ? "● unsaved · Ctrl+S saves" : "";
      if (changed) unsaved.add(file.path);
      else unsaved.delete(file.path);
      const handle = dock.handle(file.path);
      handle.setDirty(changed);
      // An edited preview stays.
      if (changed) handle.pin();
    })
    : viewFor(name, bytes);
  unsaved.delete(path);
  const panel = document.createElement("div");
  panel.className = "panel";
  const bar = document.createElement("div");
  bar.className = "panel-bar";
  // Download: the file as it is when clicked (after a Save too), not as it was opened.
  const download = button("Download", "Download this file", async () => {
    let current: Uint8Array;
    try {
      current = await vfs.load(file.path);
    } catch (error) {
      return toast(`Could not read ${file.path}: ${errorText(error)}`);
    }
    const link = document.createElement("a");
    link.href = blobUrl(current);
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  });
  /** Switches the panel between the editor and the rendered file, keeping unsaved edits only if asked. */
  const switchTo = async (next: "edit" | "view") => {
    if (unsaved.has(file.path) && !await ask(`${name} has unsaved changes.`, { confirm: "Discard them", cancel: "Keep editing", danger: true })) return;
    openFile(file.path, next, { replace: true, preview: dock.isPreview(file.path) });
  };
  bar.append(where, dirty);
  if (editing) {
    bar.append(button("Save", "Save (Ctrl+S): QSMxT sees the change", () => view.save?.()));
    if (PREVIEW.test(name)) bar.append(button("Preview", "Show the saved file rendered", () => void switchTo("view")));
  } else if (canEdit) bar.append(button("Edit", "Edit as text", () => void switchTo("edit")));
  bar.append(button("Reload", "Read the file again", () => void switchTo(editing ? "edit" : "view")), download);
  panel.append(bar, view.element);
  const disposeView = view.dispose;
  const record = {
    editing,
    canEdit,
    moved(to: string) {
      if (unsaved.delete(file.path)) unsaved.add(to);
      fileTabs.delete(file.path);
      fileTabs.set(to, record);
      file.path = to;
      name = to.split("/").pop()!;
      const node = vfs.lookup(to);
      where.textContent = `${to} · ${formatSize(node?.kind === "file" ? node.size : bytes.length)}`;
    },
  };
  fileTabs.set(path, record);
  dock.open({
    id: path,
    title: name,
    tooltip: path,
    preview: options.preview,
    view: {
      element: panel,
      shown: () => view.shown?.(),
      focus: () => view.focus?.(),
      get niivue() { return view.niivue; },
      dispose: () => {
        disposeView?.call(view);
        unsaved.delete(file.path);
        if (fileTabs.get(file.path) === record) fileTabs.delete(file.path);
      },
    },
    confirmClose: () => !unsaved.has(file.path) ||
      ask(`${name} has unsaved changes.`, { confirm: "Close without saving", cancel: "Keep open", danger: true }),
  });
  if (editing && !options.preview) view.focus?.();
}

/** Panels of files under `from` (a moved or renamed file or folder) follow it to `to`. */
function filesMoved(from: string, to: string): void {
  for (const id of dock.ids()) {
    if (id !== from && !id.startsWith(`${from}/`)) continue;
    const next = to + id.slice(from.length);
    fileTabs.get(id)?.moved(next);
    dock.rename(id, next, next.split("/").pop(), next);
  }
}

/** Shows `view` in a panel that is not a file's (a run, an overlay, metadata). */
function openView(key: string, name: string, view: View, note = "", position?: PanelSpec["position"], pathBar = true): void {
  const panel = document.createElement("div");
  panel.className = "panel";
  const bar = document.createElement("div");
  bar.className = "panel-bar";
  const where = document.createElement("code");
  where.textContent = shownPaths(note || name);
  bar.append(where);
  // A view that names its own folder (the Dataset view) goes without the path line.
  if (pathBar) panel.append(bar);
  else panel.style.gridTemplateRows = "minmax(0, 1fr)";
  panel.append(view.element);
  dock.open({
    id: key,
    title: name,
    tooltip: note || name,
    ...(position ? { position } : {}),
    view: {
      element: panel,
      shown: () => view.shown?.(),
      focus: () => view.focus?.(),
      get niivue() { return view.niivue; },
      dispose: () => view.dispose?.(),
    },
  });
}

/** What a run view needs of the page, live or read back from disk. */
function resultsHost(): Omit<RunViewHost, "changed"> {
  return {
    vfs, openFile: (path, mode) => openFile(path, mode), download: (dir) => downloadZip(dir),
    downloadRun: (state, run) => downloadRun(state, run),
    tuneMask: (state, run) => {
      const config = `${state.outputDir}/pipeline_config.toml`;
      designMask(state.bidsDir, { run, config: vfs.exists(config) ? config : undefined });
    },
    tuiSection: (section) => tuiOn({ tab: "reconstruction", section }),
    note: (text) => toast(text, "info"),
    reveal: (path) => {
      const rel = dataPath(path);
      sideTab("files");
      if (rel) explorer.expand(rel);
    },
    rerun: (state, runs) => rerunRuns(state, runs),
    masks: customMaskHost(),
    viewInputs: (bids, run) => viewDataset(bids, run, ""),
    canWrite: !uploadsOff,
    show: (pipeline, dataset, run, urgent) => pipelineShow(pipeline, dataset, run, urgent),
    diff: (config) => backend.call("pipelines.diff", { a: { by: "name", name: "qsmxt-defaults" }, b: { by: "file", path: fromPage(config) }, dataset: null }),
    call: backend.call,
    results: (bids) => app.listOf(bids),
    command: (line) => command(line),
    deleteData: (path) => void deleteData(path),
    refresh: (bids) => { app.refresh(bids); viewDataset(bids); datasetsSoon(); welcome.refresh(); },
    noteAction: (text, label, run) => toast(text, "info", { label, run }),
    tuiOn: (bids, runs) => tuiOn({ ...chooseIn(bids), include: runs }),
    deleteRunResults: (deriv, run) => deleteRunResults(deriv, run),
    runOn: (bids, runs, anchor) => {
      const found = recogniser.found.get(bids);
      runMenu(pipelinesHost, anchor, bids, runs, found?.kind === "bids" ? found.report : undefined);
    },
    report: (bids) => { const f = recogniser.found.get(bids); return f?.kind === "bids" ? f.report : undefined; },
    slice: nativeSlicer,
    save: (bytes, name, type) => {
      if (downloadsOff) return toast(backend.refusal("download"), "info");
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

/**
 * The page's state (store/app.ts): the runs going (by run id), each dataset's model (its results
 * on disk with its runs going over it), each Dataset tab's UI state. Followers dispatch to it;
 * tabs subscribe to it.
 */
const app = new AppStore(
  {
    async dataset(bids) {
      const list = await backend.call("results.list", { dataset: fromPage(bids) }).catch(() => undefined);
      const details = await Promise.all((list?.reconstructions ?? []).map((r) => backend.call("results.get", { folder: r.folder, runs: null }).catch(() => undefined)));
      return { state: resultsState(list, details, bids, inputsOf(bids)), list };
    },
    async folder(deriv, bids) {
      const detail = await backend.call("results.get", { folder: fromPage(deriv), runs: null });
      return folderState(detail, bids);
    },
    list: (bids) => backend.call("results.list", { dataset: fromPage(bids) }),
  },
);

/** A dataset's runs as `qsmxt validate` lists them (none until it has been checked). */
function inputsOf(bids: string): string[] {
  const found = recogniser.found.get(bids);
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
 * then each variant's) as sections of one view (runview.ts), with any run going on it. Never closed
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
  openView(id, `Dataset · ${name}`, { element: view.element, shown: () => view.shown(), get niivue() { return view.niivue; }, dispose: () => { view.dispose(); if (openDatasets.get(bids) === view) openDatasets.delete(bids); } }, bids, undefined, false);
  if (source) view.showSource(source);
  // View dataset opens on its Overview; View results (a results set named) on its images.
  if (source === undefined && !run) view.openOverview();
  if (run) view.selectRun(run);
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
  void command(words.join(" "));
}

/** What the custom masks' lists need: removing one, and the TUI told when none is left. */
function customMaskHost(): CustomMaskHost {
  return {
    vfs, openFile: (path) => openFile(path),
    stopUsing: () => shell.sendToTui({ flags: ["--use-custom-masks="] }),
    note: (text) => toast(text, "info"),
    changed: () => { void explorer.refresh(); datasets.soon(); },
  };
}


/** The results view opened last, while it is open (for tests). */
let lastResults: WeakRef<RunView> | undefined;

/** A dataset's results as they are on disk (results.ts), in the run view: from Welcome and the file list. */
function viewResults(deriv: string, run?: string): void {
  // One Dataset tab: its results set chosen.
  viewDataset(datasetOf(deriv), run, deriv);
}

/** The TUI with `message` (a section to open): the running one, or a new one started with it. */
function tuiOn(message: TuiMessage): void {
  dock.reopen("terminal");
  if (shell.sendToTui(message)) {
    terminal.focus();
    return;
  }
  if (shell.busy) return toast("The TUI cannot start while a command runs in the terminal.", "info");
  pendingTui = message;
  shell.execute("qsmxt tui");
}

/** Opens a panel of another module's (e.g. a tool): see dock.ts for `PanelSpec`. */
function openPanel(spec: PanelSpec): PanelHandle {
  return dock.open(spec);
}

// Explorer.

const explorer = new Explorer($("#tree"), workspace, {
  open: (path, editing, preview) => openFile(workspace.abs(path), editing ? "edit" : false, { preview }),
  terminalHere: (dir) => {
    if (shell.busy) return toast("Wait for the running command to finish (or stop it).", "info");
    shell.execute(`cd ${quote(workspace.abs(dir))}`);
    dock.focus("terminal");
  },
  renamed: (from, to) => filesMoved(workspace.abs(from), workspace.abs(to)),
  deleted: (path) => {
    for (const open of dock.ids()) {
      const rel = dataPath(open);
      if (rel !== undefined && (rel === path || rel.startsWith(`${path}/`))) dock.close(open);
    }
  },
  error: (message) => toast(message),
}, {
  emptyText: "Drop files or folders here (NIfTI, BIDS or DICOM), or:",
  emptyActions: [["Upload files", "#upload"], ["Upload a folder", "#upload-folder"], ["Get example data", "#example"]],
  // The real folder, with qsmxt web.
  location: backend.root,
  badge: (entry) => guide.badge(entry),
  menu: (entry) => guide.menu(entry),
  menuMany: (entries) => guide.menuMany(entries),
  // A recognised dataset, results or image folder: deleteData, which says what goes and its size.
  remove: (entry) => {
    const abs = workspace.abs(entry.path);
    return recogniser.found.has(abs) || linked.list().some((f) => abs === `/data/${f.name}`) ? () => void deleteData(abs) : undefined;
  },
});

let refreshTimer: ReturnType<typeof setTimeout> | undefined;
function refreshSoon(delay = 400): void {
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => void explorer.refresh(), delay);
}
vfs.onChange((path) => { if (path.startsWith("/data")) refreshSoon(); });
vfs.onChange((path) => { if (path.startsWith(LIBRARY)) datasetsSoon(); });
/** The Datasets tab again (set once it exists). */
let datasetsSoon = () => {};

async function addFiles(files: Iterable<[string, File]>): Promise<void> {
  if (uploadsOff) return toast(backend.refusal("upload"), "info");
  const dir = explorer.currentDir();
  let count = 0;
  let bytes = 0;
  const list = [...files];
  // A card and the folder from the start: a folder upload's top folder, else where files go.
  const tops = new Set(list.map(([relative]) => relative.split("/")[0]).filter((_, i) => list[i][0].includes("/")));
  const where = tops.size === 1 ? (dir ? `${dir}/${[...tops][0]}` : [...tops][0]) : dir;
  const targetAbs = workspace.abs(where ?? "");
  vfs.mkdirp(targetAbs);
  const activity = recogniser.activity(`Uploading… 0/${list.length} files`, "Uploading…", { path: targetAbs, kind: "Upload" });
  activity.progress(0, list.length, 0);
  void explorer.refresh();
  let failed = false;
  try {
    for (const [relative, file] of list) {
      const target = dir ? `${dir}/${relative}` : relative;
      const path = relative.includes("/") ? target : await workspace.unique(dir, relative);
      // Natively: straight from the file to the server's disk (streamed, not held here).
      if (backend.putFile) await backend.putFile(workspace.abs(path), file);
      else vfs.writeFile(workspace.abs(path), new Uint8Array(await file.arrayBuffer()));
      count++;
      bytes += file.size;
      activity.progress(count, list.length, bytes);
    }
  } catch (error) {
    failed = true;
    activity.fail(`Upload stopped after ${count} of ${list.length} files: ${errorText(error)}`, () => void addFiles(list.slice(count)));
  } finally {
    if (!failed) activity.done();
  }
  if (!backend.filesOnServer) setStatus("Ready", "ready");
  if (count) toast(`Added ${count} file${count === 1 ? "" : "s"} (${formatSize(bytes)}) to ${backend.root}${dir ? `/${dir}` : ""}`, "info");
  if (dir) explorer.expand(dir);
  await explorer.refresh();
}

/** Every file in a dropped folder, with its path inside the drop. */
async function droppedFiles(items: DataTransferItemList): Promise<[string, File][]> {
  const out: [string, File][] = [];
  const walk = async (entry: FileSystemEntry, prefix: string): Promise<void> => {
    if (entry.isFile) {
      const file = await new Promise<File>((resolve, reject) => (entry as FileSystemFileEntry).file(resolve, reject));
      out.push([`${prefix}${entry.name}`, file]);
    } else if (entry.isDirectory) {
      const reader = (entry as FileSystemDirectoryEntry).createReader();
      for (;;) {
        const batch = await new Promise<FileSystemEntry[]>((resolve, reject) => reader.readEntries(resolve, reject));
        if (!batch.length) break;
        for (const child of batch) await walk(child, `${prefix}${entry.name}/`);
      }
    }
  };
  const entries = [...items].map((item) => item.webkitGetAsEntry()).filter((e): e is FileSystemEntry => !!e);
  for (const entry of entries) await walk(entry, "");
  return out;
}

const uploadInput = $<HTMLInputElement>("#upload-input");
uploadInput.addEventListener("change", () => {
  if (uploadInput.files) void addFiles([...uploadInput.files].map((f) => [f.name, f]));
  uploadInput.value = "";
});
const folderInput = $<HTMLInputElement>("#upload-folder-input");
folderInput.addEventListener("change", () => {
  if (folderInput.files) void addFiles([...folderInput.files].map((f) => [f.webkitRelativePath || f.name, f]));
  folderInput.value = "";
});
$("#upload").addEventListener("click", () => uploadInput.click());
$("#upload-folder").addEventListener("click", () => folderInput.click());
$("#refresh").addEventListener("click", () => void explorer.refresh());
$("#new-folder").addEventListener("click", () => void explorer.create("folder"));
$("#new-file").addEventListener("click", () => void explorer.create("file"));

const explorerPanel = $("#explorer");
// Files dragged in from the computer upload; drags within the tree move (explorer.ts).
explorerPanel.addEventListener("dragover", (event) => {
  if (!event.dataTransfer?.types.includes("Files")) return;
  event.preventDefault();
  explorerPanel.classList.add("over");
});
explorerPanel.addEventListener("dragleave", () => explorerPanel.classList.remove("over"));
explorerPanel.addEventListener("drop", (event) => {
  if (!event.dataTransfer?.types.includes("Files")) return;
  event.preventDefault();
  explorerPanel.classList.remove("over");
  const items = event.dataTransfer?.items;
  if (items?.length) void droppedFiles(items).then(addFiles, (error) => toast(`Drop failed: ${errorText(error)}`));
});

// Example data: one subject, 5-echo 3D GRE (the dataset qsmbly uses), as a BIDS dataset.
async function fetchExample(): Promise<void> {
  // Natively: QSMxT fetches it there.
  if (backend.filesOnServer) {
    const code = await command(`qsmxt example ${EXAMPLE_DIR}`);
    if (code !== 0) throw new Error("qsmxt example did not finish");
    return;
  }
  const files: string[] = [];
  for (let echo = 1; echo <= 5; echo++) {
    for (const part of ["mag", "phase"]) for (const ext of ["nii.gz", "json"]) files.push(`sub-1_echo-${echo}_part-${part}_MEGRE.${ext}`);
  }
  let done = 0;
  let bytes = 0;
  // Until it is complete the dataset carries a marker: a reload part-way resumes the download
  // (the files already here are kept) rather than leaving a dataset that only looks complete.
  const marker = `${EXAMPLE_DIR}/${EXAMPLE_MARKER}`;
  // The dataset is only looked at once it is complete (recognise.ts); its card and its folder
  // show from the start, with the download's progress.
  const activity = recogniser.activity(`Downloading example data… 0/${files.length} files`, "Downloading…", { path: EXAMPLE_DIR, kind: "BIDS dataset" });
  activity.progress(0, files.length, 0);
  vfs.mkdirp(EXAMPLE_DIR);
  vfs.writeFile(marker, new TextEncoder().encode("The example dataset is still downloading.\n"));
  void explorer.refresh();
  try {
    for (const name of files) {
      const target = `${EXAMPLE_DIR}/sub-1/anat/${name}`;
      done++;
      const existing = vfs.lookup(target);
      if (existing?.kind === "file") {
        bytes += existing.size;
        activity.progress(done, files.length, bytes);
        continue;
      }
      const response = await fetch(`${EXAMPLE_BASE}/${name}`);
      if (!response.ok) throw new Error(`HTTP ${response.status} for ${name}`);
      const data = new Uint8Array(await response.arrayBuffer());
      vfs.writeFile(target, data);
      bytes += data.length;
      activity.update(`Downloading example data… ${done}/${files.length} files`);
      activity.progress(done, files.length, bytes);
    }
    vfs.writeFile(`${EXAMPLE_DIR}/dataset_description.json`, new TextEncoder().encode(JSON.stringify({
      Name: "QSMxT example (5-echo 3D GRE, Siemens Prisma Fit)", BIDSVersion: "1.10.0", DatasetType: "raw",
      SourceDatasets: [{ URL: "https://huggingface.co/datasets/qsmxt/qsm-example-data" }],
    }, null, 2)));
    vfs.remove(marker);
  } catch (error) {
    // The card says why, with a Retry (files already here are kept and skipped).
    activity.fail(`The download stopped: ${errorText(error)}`, () => $<HTMLButtonElement>("#example").click());
    throw error;
  }
  activity.done();
  hideProgress();
  setStatus("Ready", "ready");
  explorer.expand("qsm-example/sub-1/anat");
  await explorer.refresh();
}

$("#example").addEventListener("click", async (event) => {
  const trigger = event.currentTarget as HTMLButtonElement;
  trigger.disabled = true;
  try {
    await fetchExample();
    toast("Example dataset in /data/qsm-example. Run it from the TUI, or: qsmxt run /data/qsm-example /data/qsm-example-out", "info");
  } catch (error) {
    hideProgress();
    // The Welcome card shows it with a Retry; the toast is for when Welcome is not open.
    if (!dock.has("welcome")) toast(`Example data failed: ${errorText(error)}`);
  } finally {
    trigger.disabled = false;
  }
});

// The terminal.

const terminal = new Terminal(terminalOptions());
const fit = new FitAddon();
terminal.loadAddon(fit);
// The main terminal is a dock panel; closing it while something runs there asks first, and the
// Welcome tab, the Layout menu and the TUI button bring it back.
// Every change of its size (a split dragged, the panel moved to another group) re-fits xterm,
// and the resize reaches QSMxT: the TUI as a `CSI 8` report, the CLI through `terminal_size`.
const terminalElement = $("#terminal");
function refit(): void {
  // A hidden panel measures 0 × 0: fitting it would shrink the TUI to 2 columns.
  if (terminalElement.offsetWidth < 40 || terminalElement.offsetHeight < 20) return;
  fitWhole(terminal, fit);
}
dock.define({
  id: "terminal", title: "Terminal", tooltip: "Terminal: the qsmxt CLI and TUI", persistent: true,
  view: { element: $("#terminal-box"), shown: refit, focus: () => terminal.focus() },
  // Closing it stops what runs there at once (a QSM run says so, with Re-run).
  confirmClose: async () => {
    if (!shell.busy) return true;
    return stopAndClose("the Terminal", shell.current, () => shell.stop(), (line) => void command(line));
  },
});
dock.restore(() => dock.reopen("terminal"));
terminal.open(terminalElement);
const webgl = useWebgl(terminal, refit);
terminalElement.dataset.renderer = webgl ? "webgl" : "dom";
whenFontReady(terminal, refit);
refit();
new ResizeObserver(refit).observe(terminalElement);

// The file sidebar: its edge drags to resize it, and a double-click (or the Layout menu) hides it.
const SIDEBAR_KEY = "qsmxt-sidebar";
const sidebar = { width: 270, hidden: false };
try {
  Object.assign(sidebar, JSON.parse(localStorage.getItem(SIDEBAR_KEY) ?? "{}"));
} catch {
  // No storage: the default width.
}
const mainElement = $("main");
const sash = $("#sidebar-sash");
function applySidebar(save = true): void {
  sidebar.width = Math.round(Math.max(160, Math.min(sidebar.width, innerWidth * 0.6)));
  mainElement.style.setProperty("--sidebar-width", `${sidebar.width}px`);
  document.body.classList.toggle("sidebar-hidden", sidebar.hidden);
  sash.setAttribute("aria-valuenow", String(sidebar.hidden ? 0 : sidebar.width));
  if (!save) return;
  try {
    localStorage.setItem(SIDEBAR_KEY, JSON.stringify(sidebar));
  } catch {
    // Not kept.
  }
}
function toggleSidebar(): void {
  sidebar.hidden = !sidebar.hidden;
  applySidebar();
}
applySidebar(false);
sash.addEventListener("pointerdown", (event) => {
  if (event.button !== 0) return;
  event.preventDefault();
  sash.setPointerCapture(event.pointerId);
  const left = mainElement.getBoundingClientRect().left;
  sash.classList.add("dragging");
  const move = (e: PointerEvent) => {
    // Dragging a hidden sidebar's edge out shows it again.
    if (sidebar.hidden && e.clientX - left > 80) sidebar.hidden = false;
    if (!sidebar.hidden) sidebar.width = e.clientX - left;
    applySidebar(false);
  };
  const up = () => {
    sash.classList.remove("dragging");
    sash.removeEventListener("pointermove", move);
    applySidebar();
  };
  sash.addEventListener("pointermove", move);
  sash.addEventListener("pointerup", up, { once: true });
  sash.addEventListener("pointercancel", up, { once: true });
});
sash.addEventListener("dblclick", toggleSidebar);
sash.addEventListener("keydown", (event) => {
  const step = event.shiftKey ? 50 : 10;
  if (event.key === "ArrowLeft") sidebar.width -= step;
  else if (event.key === "ArrowRight") sidebar.width += step;
  else if (event.key === "Enter") return toggleSidebar();
  else return;
  event.preventDefault();
  applySidebar();
});

// The Layout menu: the sidebar, the terminal, and the default arrangement.
const layoutButton = $<HTMLButtonElement>("#layout-menu");
layoutButton.addEventListener("click", (event) => {
  event.stopPropagation();
  document.querySelector(".layout-popup")?.remove();
  const menu = document.createElement("div");
  menu.className = "context-menu layout-popup";
  menu.role = "menu";
  const item = (label: string, run: () => void) => {
    const entry = button(label, "", () => {
      menu.remove();
      run();
    });
    entry.role = "menuitem";
    menu.append(entry);
  };
  item(sidebar.hidden ? "Show the file sidebar" : "Hide the file sidebar", toggleSidebar);
  item(dock.has("terminal") ? "Go to the terminal" : "Show the terminal", () => dock.reopen("terminal"));
  item(dock.has("welcome") ? "Go to the welcome" : "Show welcome", () => showWelcome());
  item("New terminal", () => jobs.newShell());
  item("Reset layout", () => {
    sidebar.hidden = false;
    sidebar.width = 270;
    applySidebar();
    dock.reset();
    // The default: the Welcome tab first, then the terminal with the TUI.
    if (!dock.has("terminal")) dock.reopen("terminal");
    if (!shell.busy && module) shell.execute("qsmxt tui");
    showWelcome();
  });
  const box = layoutButton.getBoundingClientRect();
  menu.style.top = `${box.bottom + 4}px`;
  menu.style.right = `${innerWidth - box.right}px`;
  document.body.append(menu);
  menu.querySelector("button")?.focus();
  const dismiss = (e: Event) => {
    if (e instanceof KeyboardEvent && e.key !== "Escape") return;
    if (e.target instanceof Node && menu.contains(e.target) && e.type !== "keydown") return;
    menu.remove();
    removeEventListener("pointerdown", dismiss, true);
    removeEventListener("keydown", dismiss, true);
  };
  addEventListener("pointerdown", dismiss, true);
  addEventListener("keydown", dismiss, true);
});


// File paths printed in a terminal open on click.
const PATH = /(?:\/[\w.+@=-]+)+|[\w.+@=-]+(?:\/[\w.+@=-]+)*\.(?:nii(?:\.gz)?|json|svg|png|tsv|csv|txt|html|log|toml|md)\b/g;
const URL_TEXT = /https?:\/\/[^\s"'<>│]+/g;
/**
 * Links in a terminal's text, the TUI's included: a file opens in the page (NiiVue, the editor),
 * a folder under /data is shown in the file list, and a web address opens in a new browser tab.
 */
function linkPaths(term: Terminal, cwd: () => string): void {
 term.registerLinkProvider({
  provideLinks(y, callback) {
    const line = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? "";
    const links: ILink[] = [];
    const add = (index: number, text: string, activate: () => void) => {
      const start = index + 1;
      links.push({
        range: { start: { x: start, y }, end: { x: start + text.length - 1, y } },
        text,
        decorations: { pointerCursor: true, underline: true },
        activate: (event) => { event.preventDefault(); activate(); },
      });
    };
    const urls: [number, number][] = [];
    for (const match of line.matchAll(URL_TEXT)) {
      const text = match[0].replace(/[.,:;)\]]+$/, "");
      urls.push([match.index!, match.index! + text.length]);
      add(match.index!, text, () => window.open(text, "_blank", "noopener"));
    }
    for (const match of line.matchAll(PATH)) {
      if (urls.some(([a, b]) => match.index! >= a && match.index! < b)) continue;
      const text = match[0].replace(/[.,:;)]+$/, "");
      const abs = resolvePath(cwd(), text);
      const node = vfs.lookup(abs);
      if (node?.kind === "file") add(match.index!, text, () => openFile(abs));
      else if (node?.kind === "dir" && dataPath(abs) !== undefined) {
        add(match.index!, text, () => {
          const rel = dataPath(abs)!;
          if (rel) explorer.expand(rel);
          explorer.select(rel || undefined);
          void explorer.refresh();
        });
      }
    }
    callback(links.length ? links : undefined);
  },
 });
}
linkPaths(terminal, () => shell.cwd);

let module: WebAssembly.Module | undefined;
/** The module once it has compiled (undefined when it could not load): background work waits for it. */
let moduleSettled: (m: WebAssembly.Module | undefined) => void = () => {};
const moduleReady = new Promise<WebAssembly.Module | undefined>((resolve) => { moduleSettled = resolve; });
const encoder = new TextEncoder();

function environment(): Record<string, string> {
  return {
    TERM: "xterm-256color",
    COLORTERM: "truecolor",
    COLUMNS: String(terminal.cols),
    LINES: String(terminal.rows),
    HOME: "/home/qsmxt",
    TMPDIR: "/tmp",
    USER: "qsmxt",
    QSM_MODEL_CACHE: "/cache/models",
    // Saved pipelines, kept with /data (stored in this browser) rather than the home folder.
    QSMXT_PIPELINES_DIR: LIBRARY,
    RAYON_NUM_THREADS: String(Math.max(1, Math.min(16, navigator.hardwareConcurrency || 4))),
    RUST_BACKTRACE: "0",
  };
}

/** A file QSMxT fetches (a model's weights) into `path`: its HTTP status, or why it failed. */
async function httpGet(url: string, path: string, signal?: AbortSignal): Promise<number | { error: string }> {
  try {
    const response = await fetch(url, { signal });
    if (!response.ok) return response.status;
    const total = Number(response.headers.get("content-length") ?? 0);
    const name = url.split("/").pop()?.split("?")[0] ?? url;
    const chunks: Uint8Array[] = [];
    let done = 0;
    const reader = response.body!.getReader();
    let last = 0;
    for (;;) {
      const { done: finished, value } = await reader.read();
      if (finished) break;
      chunks.push(value);
      done += value.length;
      if (performance.now() - last > 200) {
        fetching = { name, done, total };
        activity.update();
        last = performance.now();
      }
    }
    const bytes = new Uint8Array(done);
    let at = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, at);
      at += chunk.length;
    }
    // Stopped meanwhile: nothing is written.
    if (signal?.aborted) return { error: "stopped" };
    const parts = splitPath(path);
    vfs.mkdirp(`/${parts.slice(0, -1).join("/")}`);
    vfs.writeFile(path, bytes);
    return response.status;
  } catch (error) {
    return { error: `${errorText(error)} (the site may not allow downloads from web pages)` };
  }
}

const host: HostCalls = {
  async httpGet(url, path, signal) {
    try {
      return await httpGet(url, path, signal);
    } finally {
      fetching = undefined;
      activity.update();
    }
  },
  async dcm2niix(args, log, signal) {
    // dcm2niix sees the input folder as /in and writes to /out.
    const input = args[args.length - 1];
    const outIndex = args.indexOf("-o");
    const output = args[outIndex + 1];
    const files: Dcm2niixRequest["files"] = [];
    await vfs.loadAll(input);
    for (const [path, node] of vfs.walk(input)) files.push({ path: path.slice(input.length + 1), data: node.data.slice(0, node.size) });
    const request: Dcm2niixRequest = { args: args.map((a, i) => (i === args.length - 1 ? "/in" : i === outIndex + 1 ? "/out" : a)), files };
    const worker = new Worker(new URL("./dcm2niix-worker.ts", import.meta.url), { type: "module", name: "dcm2niix" });
    try {
      const result = await new Promise<Dcm2niixResult>((resolve, reject) => {
        worker.onmessage = (event: MessageEvent<Dcm2niixResult>) => resolve(event.data);
        worker.onerror = (event) => reject(new Error(event.message));
        signal?.addEventListener("abort", () => reject(new Error("stopped")), { once: true });
        worker.postMessage(request, files.map((f) => f.data.buffer as ArrayBuffer));
      });
      if (signal?.aborted) return -1;
      vfs.mkdirp(output);
      for (const file of result.files) vfs.writeFile(`${output}/${file.name}`, file.data);
      vfs.writeFile(log, encoder.encode(result.log));
      return result.code;
    } catch (error) {
      if (!signal?.aborted) vfs.writeFile(log, encoder.encode(errorText(error)));
      return -1;
    } finally {
      worker.terminate();
    }
  },
  openFile(path) {
    openFile(path);
  },
  event(json) {
    try {
      if (isTuiEvent(JSON.parse(json))) followTui(json);
    } catch {}
  },
};

// Runs QSMxT itself is asked about out of sight (`validate --json`, `dicom-convert --dry-run
// --json`), one at a time, without the terminal.
const decoder = new TextDecoder();
let quietQueue: Promise<unknown> = Promise.resolve();
/** How long a background check may take before it is stopped. */
const QUIET_LIMIT_S = 60;

/**
 * The background checks' server (`qsmxt serve`, quietserver.ts): one process for them all, one
 * thread, 1 GiB at most. `?serve=0` turns it off (each check a process, as before).
 */
const quietServer = new QuietServer((line) => {
  if (!module) throw new Error("QSMxT is still loading");
  const pending = ["", ""];
  const lineDecoder = [new TextDecoder(), new TextDecoder()];
  const process = backend.spawn({
    args: ["serve"],
    env: { ...environment(), TERM: "dumb", COLORTERM: "", NO_COLOR: "1", RAYON_NUM_THREADS: "1", PWD: "/data" },
    maxPages: 16384,
    cwd: "/data",
    background: "check",
    output: (fd, data) => {
      const i = fd === 1 ? 0 : 1;
      const lines = (pending[i] + lineDecoder[i].decode(data, { stream: true })).split("\n");
      pending[i] = lines.pop()!;
      for (const text of lines) line(fd, text);
    },
    size: () => [120, 40],
  });
  return { write: (text) => process.writeStdin(encoder.encode(text)), kill: () => process.kill(), exited: process.exited, memoryBytes: () => process.memoryBytes };
}, QUIET_LIMIT_S * 1000);
const useQuietServer = params.get("serve") === "1";

function quiet(args: string[]): Promise<QuietResult> {
  const asked = performance.now();
  const job = quietQueue.then(async () => {
    // A check asked for while QSMxT still compiles waits for it (the stored files are looked at
    // as soon as the page opens).
    if (!(await moduleReady)) return { code: -1, stdout: "", stderr: "QSMxT could not load in this browser" };
    if (!useQuietServer) return quietProcess(args, asked);
    const started = performance.now();
    const answered = await quietServer.run(args);
    if (!answered) return quietProcess(args, asked);
    const timing = { args: args.join(" "), queued_ms: Math.round(started - asked), setup_ms: 0, run_ms: Math.round(performance.now() - started), server: true };
    const timings = ((window as unknown as { qsmxtTimings?: unknown[] }).qsmxtTimings ??= []);
    timings.push(timing);
    if (timings.length > 50) timings.splice(0, timings.length - 50);
    return answered;
  });
  quietQueue = job.catch(() => undefined);
  return job;
}

/**
 * `pipelines.show` for the Dataset view and the Pipelines tabs: answers kept for the session, by
 * the request and the configuration file's time (natively answered in-process; in the browser by
 * `qsmxt serve`, one at a time). `urgent`: the tab in front (natively every request goes at once).
 */
const showCache = new Map<string, Promise<PipelineDetail>>();
function pipelineShow(pipeline: PipelineRef, dataset: string | undefined, run: string | undefined, _urgent = false): Promise<PipelineDetail> {
  const file = pipeline.by === "file" ? toPage(pipeline.path) : undefined;
  const params = { pipeline, dataset: dataset ? fromPage(dataset) : null, run: dataset ? run ?? null : null };
  const key = `${JSON.stringify(params)}@${file ? vfs.lookup(file)?.mtime ?? "" : ""}`;
  const known = showCache.get(key);
  if (known) return known;
  const job = backend.call("pipelines.show", params);
  showCache.set(key, job);
  // A failed answer is asked again next time.
  job.catch(() => showCache.delete(key));
  return job;
}

/** A background check as a process of its own. */
function quietProcess(args: string[], asked: number): Promise<QuietResult> {
  return new Promise<QuietResult>((resolve) => {
    if (!module) return resolve({ code: -1, stdout: "", stderr: "QSMxT could not load in this browser" });
    const started = performance.now();
    const out: Uint8Array[] = [];
    const err: Uint8Array[] = [];
    const process = backend.spawn({
      args,
      // Short checks: one thread, and a small memory (1 GiB at most) rather than wasm32's 4 GiB.
      env: { ...environment(), TERM: "dumb", COLORTERM: "", NO_COLOR: "1", RAYON_NUM_THREADS: "1", PWD: "/data" },
      maxPages: 16384,
      cwd: "/data",
      background: "check",
      output: (fd, data) => (fd === 1 ? out : err).push(data.slice()),
      size: () => [120, 40],
    });
    const text = (parts: Uint8Array[]) => parts.map((p) => decoder.decode(p, { stream: true })).join("") + decoder.decode();
    const created = performance.now();
    // A check that hangs would hold up every one after it (the recogniser, the BIDS builder).
    const limit = setTimeout(() => {
      err.push(encoder.encode(`\nqsmxt ${args[0]} took longer than ${QUIET_LIMIT_S} s and was stopped`));
      process.kill(124);
    }, QUIET_LIMIT_S * 1000);
    void process.exited.then((code) => {
      clearTimeout(limit);
      const ended = performance.now();
      // Where a background check's time goes (recognise.ts logs the rest): `qsmxtTimings` keeps them.
      const timing = { args: args.join(" "), queued_ms: Math.round(started - asked), setup_ms: Math.round(created - started), run_ms: Math.round(ended - created) };
      console.debug("qsmxt background check", timing);
      const timings = ((window as unknown as { qsmxtTimings?: unknown[] }).qsmxtTimings ??= []);
      timings.push(timing);
      if (timings.length > 50) timings.splice(0, timings.length - 50);
      resolve({ code, stdout: text(out), stderr: text(err) });
    });
  });
}

/** A long-running `qsmxt` out of sight, talked to line by line (the Mask preview's server). */
/** The Mask preview's memory at most, in 64 KiB pages (2 GB). */
const MASK_PREVIEW_PAGES = 32768;

const spawnQuiet: Spawn = (args, line) => {
  if (!module) throw new Error("QSMxT is still loading");
  const pending = ["", ""];
  const lineDecoder = [new TextDecoder(), new TextDecoder()];
  const process = backend.spawn({
    args,
    env: { ...environment(), TERM: "dumb", COLORTERM: "", NO_COLOR: "1", PWD: "/data" },
    // The Mask preview runs beside the TUI and the jobs: 2 GB at most (masking needs far less
    // than a run), leaving the browser room for them.
    maxPages: MASK_PREVIEW_PAGES,
    cwd: "/data",
    background: "preview",
    output: (fd, data) => {
      const i = fd === 1 ? 0 : 1;
      const lines = (pending[i] + lineDecoder[i].decode(data, { stream: true })).split("\n");
      pending[i] = lines.pop()!;
      for (const text of lines) line(fd, text);
    },
    size: () => [120, 40],
  });
  return { write: (text) => process.writeStdin(encoder.encode(text)), kill: () => process.kill(), exited: process.exited };
};

// The mask is edited in the TUI; the Mask preview panel (mask/preview.ts) is its visual companion,
// following the TUI's `tui_mask` events.
const MASK_PANEL = "mask-preview";
let maskPreview: MaskPreview | undefined;
let lastTuiMask: TuiMask | undefined;

/**
 * The Mask preview panel, opened beside the terminal (or in the group files open in) when it is not
 * open. `awaiting`: a preview was just asked of the TUI, so the panel waits for its answer.
 */
function openMaskPreview(awaiting = false): MaskPreview {
  if (maskPreview && dock.has(MASK_PANEL)) {
    if (awaiting) maskPreview.awaitRequest(lastTuiMask?.request);
    return maskPreview;
  }
  const preview = maskPreview = new MaskPreview({
    vfs, spawn: spawnQuiet,
    // Quietly: a preview's messages must not take the keyboard from the TUI.
    sendTui: (message) => shell.sendToTui(message),
    readFresh: backend.readFresh,
    editInTui: (dir) => designMask(dir),
    datasets: () => guide.readyDatasets(),
    getExample: () => $<HTMLButtonElement>("#example").click(),
    masks: customMaskHost(),
  });
  const position = dock.hasContentGroup() ? undefined : { referencePanel: "terminal", direction: "right" as const };
  openPanel({
    id: MASK_PANEL, title: "Mask preview", tooltip: "Mask preview: the TUI's mask settings, shown as you edit them", view: preview, position,
    onClose: () => { if (maskPreview === preview) maskPreview = undefined; },
  });
  if (awaiting) preview.awaitRequest(lastTuiMask?.request);
  else if (lastTuiMask) preview.follow(lastTuiMask);
  // The TUI keeps the keyboard: its keys edit the mask.
  if (shell.tuiRunning) terminal.focus();
  return preview;
}

/** The TUI's mask settings (`tui_mask`): the panel follows them, and opens when the TUI's Preview mask button asks. */
function followTuiMask(event: TuiMask): void {
  const before = lastTuiMask;
  lastTuiMask = event;
  if (maskPreview && dock.has(MASK_PANEL)) return maskPreview.follow(event);
  const asked = before ? event.request !== before.request : event.request > 0;
  // Only the button opens it (and not without a dataset, which is a normal state).
  if (event.bids_dir && asked) openMaskPreview();
}

// Messages for a TUI that is starting: sent with the page's hello once it says what it has chosen.
let pendingTui: TuiMessage | undefined;
let tuiLinked = false;

/**
 * The TUI on its Masking section, and the Mask preview beside it, previewing: the
 * panel's "Edit mask settings" and a run's "tune this mask…". `config` (a run's pipeline_config.toml) is loaded into the TUI first; `run` is the run
 * previewed.
 */
function designMask(dir?: string, options: { config?: string; run?: string } = {}): void {
  if (!module) return toast("QSMxT is still loading.", "info");
  const message: TuiMessage = {
    ...(dir ? { set: { bids_dir: dir } } : {}), ...(options.config ? { load_config: options.config } : {}),
    section: "masking", viewer: { preview: true },
  };
  if (!shell.tuiRunning && shell.busy) return toast("The mask is edited in the TUI: finish or stop the running command first.", "info");
  dock.reopen("terminal");
  openMaskPreview(true).preferRun(options.run);
  if (shell.sendToTui(message)) {
    terminal.focus();
    return;
  }
  pendingTui = message;
  shell.execute(dir ? `qsmxt tui ${quote(dir)}` : "qsmxt tui");
}


const recogniser = new Recogniser(vfs, quiet, async (dataset) => {
  // `dataset.inspect` (QSMxT's validate report; its paths data paths): the page's paths.
  const r = await backend.call("dataset.inspect", { dataset: fromPage(dataset) }) as unknown as ValidateReport;
  const page = (p: string) => (p.startsWith("/") ? p : toPage(p));
  return { ...r, bids_dir: page(r.bids_dir), runs: r.runs.map((x) => ({ ...x, images: x.images && { phase: x.images.phase.map(page), magnitude: x.images.magnitude.map(page) } })) };
});
recogniser.onUpdate(() => refreshSoon(50));
// A dataset checked again (its runs known now, or changed): its open tab's model follows.
recogniser.onUpdate(() => {
  for (const bids of openDatasets.keys()) if (dock.has(AppStore.datasetKey(bids))) refreshIfChanged(bids);
});


// A run, from its events: followed in the store (store/app.ts), shown in its dataset's tab (or a
// tab of its own), and in the header's activity indicator. Each process's run has its own
// follower, so runs in the main terminal and in job tabs keep apart.
/** The ids the page gives runs whose events carry none (QSMxT before protocol v1). */
let liveRunIds = 0;
/** The run started last (the title's progress), and the one each process started. */
let lastRun: LiveInfo | undefined;

/** A run ended: a toast, and the activity indicator's list. */
function runEnded(info: LiveInfo): void {
  const s = liveState(info.run);
  const f = s.finished;
  if (!f) return;
  const panel = info.key;
  const name = s.bidsDir.replace(/^\/data\/?/, "") || "the dataset";
  const show = () => (dock.has(panel) ? dock.focus(panel) : viewResults(s.outputDir));
  const done = s.runs.filter((r) => runStatus(s, r) === "done").length;
  const unfinished = s.runs.filter((r) => runStatus(s, r) !== "done");
  if (f.ok) {
    toast(`QSM done for ${name}`, "info", { label: "View results", run: show });
    activity.finished(`QSM done: ${name}`, true, show);
  } else if (f.stopped) {
    const by = f.error === "Stopped by you" ? "Stopped by you" : "QSM stopped before it finished";
    toast(`${by}: ${name}${s.runs.length > 1 ? ` (${done} of ${s.runs.length} runs done)` : ""}`, "info", { label: "Re-run", run: () => rerunRuns(s, unfinished) });
    activity.finished(`Stopped: ${name}`, false, show);
  } else {
    toast(`QSM failed for ${name}${s.runs.length > 1 ? ` (${done} of ${s.runs.length} runs done)` : ""}`, "error", { label: "Details", run: show });
    activity.finished(`QSM failed: ${name}`, false, show);
  }
}

// What QSMxT says of each dataset's results folders: asked again when runs end or files change
// (at most once a second); the lists that show it follow.
let relistTimer: ReturnType<typeof setTimeout> | undefined;
function relistSoon(): void {
  relistTimer ??= setTimeout(() => {
    relistTimer = undefined;
    for (const bids of app.lists.keys()) void app.relist(bids);
  }, 1000);
}
app.listsChanged.subscribe(() => {
  welcome.refresh();
  datasets.soon();
});
recogniser.onUpdate(() => relistSoon());

// Every change to the runs (batched per frame): the activity indicator, Welcome, and each run's end.
let welcomeTimer: ReturnType<typeof setTimeout> | undefined;
app.all.subscribe((changes) => {
  activity.update();
  // Welcome's cards walk the datasets' folders: at most twice a second.
  welcomeTimer ??= setTimeout(() => {
    welcomeTimer = undefined;
    welcome.refresh();
  }, 500);
  if (changes.some((c) => c.kind === "finished" || c.kind === "started" || (c.kind === "event" && c.event.event === "run_done"))) relistSoon();
  for (const c of changes) {
    if (c.kind !== "finished") continue;
    const info = app.runs.get(c.runId);
    if (info) runEnded(info);
  }
});

/** A run's own tab (a run on no dataset): `run:<n>`. */
function openRunTab(info: LiveInfo, controls: { showLog?(): void; stop?(): void }): void {
  const view = new RunView({ ...resultsHost(), ...controls }, viewModel(info.key));
  openView(info.key, `QSM run ${info.key.slice(4)}`, view, `qsmxt run · ${info.run.outputDir}`, dock.mainPosition(), false);
}

function runFollower(): { event(json: string): void; readonly emitted: boolean; ended(stopped: boolean): void; attach(log: string): void; readonly run: LiveRun | undefined } {
  let id: string | undefined;
  let emitted = false;
  let log: string | undefined;
  return {
    get emitted() { return emitted; },
    get run() { return id ? app.runs.get(id)?.run : undefined; },
    attach(tab: string): void {
      log = tab;
    },
    ended(stopped: boolean): void {
      // The process ended without the run's end (stopped, its tab closed, killed or crashed).
      const info = id ? app.runs.get(id) : undefined;
      if (!info || info.run.finished) return;
      app.end(info.run.id, stopped);
      recogniser.recheck(info.run.bidsDir);
      showProgressInTitle();
    },
    event(json: string): void {
      let raw: unknown;
      try {
        raw = JSON.parse(json);
      } catch {
        return;
      }
      // The TUI's events (told by their tag, never by their text).
      if (isTuiEvent(raw)) return followTui(json);
      emitted = true;
      // Data paths (protocol v1) as the page's; page paths (`/data/…`) as they are.
      const event = parseEvent(raw as Record<string, unknown>, (p) => (p.startsWith("/") ? p : toPage(p)));
      if (!event) return;
      if (event.event === "run_started") {
        // Its log: its job's tab, else the terminal.
        const logTab = log ?? "terminal";
        const showLog = () => (dock.has(logTab) ? dock.focus(logTab) : toast("Its log has been closed.", "info"));
        const stop = logTab.startsWith("job:") ? () => jobs.stop(logTab) : undefined;
        const controls = { showLog, ...(stop ? { stop } : {}) };
        id = event.run_id ?? `page-${++liveRunIds}`;
        const bids = event.bids_dir;
        // A dataset's run: followed inside its Dataset tab (opened if need be), which keeps its
        // Overview. A run on no dataset: a tab of its own.
        const info = lastRun = app.start(id, event, !!bids, logTab, controls);
        if (bids) viewDataset(bids);
        else openRunTab(info, controls);
        if (dock.has(info.key)) {
          dock.focus(info.key);
          dock.logBelow(logTab, info.key);
        }
        activity.update();
        return;
      }
      if (!id) return;
      app.dispatch(id, event);
      if (event.event === "run_finished") recogniser.recheck(app.runs.get(id)?.run.bidsDir ?? "");
    },
  };
}

/** After a process ends: the explorer, and the NIfTI files it wrote when no run tab shows them. */
// What the page knows of runs going: the folders of the runs it follows, for every list's status.

/** Each run process's own run (its follower's), for its memory samples and peak. */
const processRuns = new WeakMap<QsmxtProcess, LiveRun>();

function afterExit(process: QsmxtProcess, emitted: boolean): void {
  void explorer.refresh();
  // A linked folder gets the results now, not after the usual wait.
  void linked.flush();
  datasets.soon();
  // A run in one process: what it took, beside its estimate (kept for calibrating the estimate).
  const own = processRuns.get(process);
  if (emitted && own && own.finished) {
    const split = own.peaks && Object.keys(own.peaks).length > 0;
    if (!split) app.peak(own.id, process.memoryBytes);
    const record = ((window as unknown as { qsmxtPeaks?: unknown[] }).qsmxtPeaks ??= []);
    record.push({ runs: own.runs, estimate: own.memory, peak: process.memoryBytes });
  }
  if (emitted) return;
  const outputs = newNifti(process.started);
  if (!outputs.length) return;
  for (const path of outputs) {
    const rel = dataPath(path);
    if (rel?.includes("/")) explorer.expand(rel.split("/").slice(0, -1).join("/"));
  }
  void explorer.refresh();
  const show = outputs.filter((p) => !/_mask|mask\.nii/.test(p)).slice(-1)[0] ?? outputs[outputs.length - 1];
  toast(`${outputs.length} NIfTI file${outputs.length === 1 ? "" : "s"} written`, "info", { label: `Open ${show.split("/").pop()}`, run: () => openFile(show) });
}

/** A qsmxt process on the page's file system. */
function startProcess(args: string[], cwd: string, output: (fd: number, data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess {
  if (!module) throw new Error("QSMxT is still loading");
  // A run's memory over time, kept beside its outputs (resources.ts): its runs are those it
  // names (--include, as a split run's workers do), else those it starts.
  let runs: string[] = [];
  const at = args.indexOf("--include");
  if (args[0] === "run" && at >= 0) runs = args.slice(at + 1, args.findIndex((a, i) => i > at && a.startsWith("--")) >>> 0);
  // This process's run (its follower's, from its run_started): its samples and peak are its own,
  // whatever other runs start meanwhile.
  let mine: LiveRun | undefined;
  const followed = (json: string) => {
    const started = json.includes('"run_started"');
    if (!runs.length && started) {
      try {
        runs = (JSON.parse(json) as { runs?: string[] }).runs ?? [];
      } catch {}
    }
    event(json);
    if (started && !mine) {
      mine = lastRun?.run;
      if (mine) processRuns.set(process, mine);
    }
  };
  const process = backend.spawn({ args, env: { ...environment(), PWD: cwd }, cwd, event: followed, output, size, pty: true });
  if (args[0] === "run" && !(args.includes("--dry") || args.includes("--dry-run"))) {
    sampleProcess(vfs, () => process.memoryBytes, process.exited, () => (mine ? liveState(mine) : undefined), () => runs);
    // What the run reads stays in memory while it goes (vfs.ts hold).
    const release = vfs.hold();
    void process.exited.then(release);
  }
  return process;
}

// Job tabs and extra shells (jobs.ts): the page's commands never take over the main terminal.
const jobs = new Jobs({
  dock, vfs, start: startProcess, follower: runFollower, exited: afterExit,
  adopt: backend.adopt,
  decorate: (term, cwd) => linkPaths(term, cwd), open: (path) => openFile(path), example: () => fetchExample(),
  startShell: backend.loginShell,
});
dock.newTerminal = (group) => jobs.newShell({ referenceGroup: group, direction: "within" });

// The running TUI (tuilink.ts): what it has chosen, shown in the terminal's header.
let tuiState: TuiState | undefined;
const tuiStateElement = $("#tui-state");
function showTuiState(state: TuiState | undefined): void {
  // The Pipelines tab shows the TUI's draft and the pipeline it has open.
  const pipelinesChanged = JSON.stringify([state?.draft, state?.pipeline_open]) !== JSON.stringify([tuiState?.draft, tuiState?.pipeline_open]);
  tuiState = state;
  if (pipelinesChanged) setTimeout(() => pipelinesPanel.render(), 0);
  if (state && !tuiLinked) {
    // The TUI is up: say the page has a mask viewer, with what was waiting for it.
    tuiLinked = true;
    const pending = pendingTui;
    pendingTui = undefined;
    // And its colours, so the TUI is drawn in the page's (termstyle.ts). Only what this TUI says it
    // takes is sent, so an older or newer qsmxt.wasm and the page still get on.
    const can = new Set(state.capabilities ?? ["set", "input_mode", "load_config", "flags", "set_mask", "tab", "run"]);
    // The page runs what the TUI starts (a process per run, each with its own memory).
    const hello: TuiMessage = Object.fromEntries(Object.entries({ ...pending, theme: tokens(), page_runs: true, previews: true, viewer: pending?.viewer ?? true })
      .filter(([key]) => can.has(key)));
    if (Object.keys(hello).length) shell.sendToTui(hello);
    // A conversion asked for from the files: the keyboard is the TUI's.
    if (pending?.convert) setTimeout(() => terminal.focus(), 100);
  } else if (!state && tuiLinked) {
    tuiLinked = false;
    delete terminalElement.dataset.cursor;
    lastTuiMask = undefined;
    maskPreview?.tuiGone();
  }
  tuiStateElement.hidden = !state;
  if (state) {
    const dir = state.input_mode === "bids" ? (state.bids_dir ? state.bids_dir.replace(/^\/data\//, "") : "no BIDS directory yet") : `${state.input_mode} input`;
    tuiStateElement.textContent = `TUI: ${dir} · ${state.tab}`;
    tuiStateElement.title = `The TUI has: input ${state.input_mode}, BIDS directory ${state.bids_dir || "(none)"}, output ${state.output_dir || "(beside it)"}${state.config_file ? `, config ${state.config_file}` : ""}`;
  }
  guide.tuiChanged(state);
}
function followTui(json: string): void {
  let event: { event?: string };
  try {
    event = JSON.parse(json);
  } catch {
    return;
  }
  if (event.event === "tui_state") showTuiState(event as TuiState);
  else if (event.event === "tui_mask") followTuiMask(event as TuiMask);
  else if (event.event === "tui_preview") showTuiPreview(event as TuiPreview);
  else if (event.event === "tui_pipelines") datasetsSoon();
  else if (event.event === "tui_cursor") terminalElement.dataset.cursor = (event as { cursor?: string }).cursor ?? "default";
  else if (event.event === "tui_run_started") {
    showTuiState(undefined);
    // Handed over: the page runs it, the TUI has left.
    const started = event as { in_page?: boolean; args?: string[] };
    if (started.in_page && started.args?.length) {
      const args = started.args[0] === "qsmxt" ? started.args.slice(1) : started.args;
      void command(lineOf(args));
    }
  }
}

/** Hands the running TUI `message` and shows it; false when the TUI is not running. */
function sendTui(message: TuiMessage): boolean {
  if (!shell.sendToTui(message)) return false;
  dock.reopen("terminal");
  return true;
}

/** Settings for `dir` in the TUI: the running one takes them at once, else a new one starts on it. */
function tui(dir: string): void {
  if (sendTui(chooseIn(dir))) return;
  const line = `qsmxt tui ${quote(dir)}`;
  if (!module) return toast("QSMxT is still loading.", "info");
  // The main terminal starts it; while that is busy with something else, a new shell tab does.
  if (shell.busy) return jobs.newShell(undefined, line);
  dock.reopen("terminal");
  shell.execute(line);
}

/** Runs `line` (a qsmxt command) in a job tab of its own; its exit code, or undefined when it did not run. */
async function command(line: string): Promise<number | undefined> {
  if (!module) {
    toast("QSMxT is still loading.", "info");
    return undefined;
  }
  const args = words(line);
  if (args[0] === "qsmxt") args.shift();
  const activity = writing(args);
  try {
    if (splittable(args)) return await runQsmJob(args, line);
    return await jobs.run(line);
  } finally {
    activity?.done();
  }
}

/**
 * `qsmxt run`: planned first (each run's memory estimate), warned about when a run may not fit,
 * and over several runs, a process per run with one run view (split.ts).
 */
async function runQsmJob(args: string[], line: string): Promise<number | undefined> {
  let refused: ApiError | undefined;
  const plan = await planOf(args, quiet, vfs, (_error, code) => { refused = code; });
  // A named variant holding results made with other settings: replace them, or keep both
  // (QSMxT's error code says so, and the next free name).
  const clash = refused as ApiError | undefined;
  if (!plan && clash?.code === "variant_settings_differ") return variantClash(args, clash);
  if (!plan) return jobs.run(line);
  // Natively, QSMxT runs the runs itself, several at once as memory allows: one process.
  if (backend.runsAsJobs) return jobs.run(line);
  const heavy = plan.runs.filter((r) => r.memory_bytes > MEMORY_WARN_BYTES);
  if (heavy.length) {
    const what = heavy.length === 1 ? `${heavy[0].key.replace(/_/g, " · ")} is estimated to need ${gb(heavy[0].memory_bytes)}`
      : `${heavy.length} runs are estimated to need up to ${gb(Math.max(...heavy.map((r) => r.memory_bytes)))}`;
    const go = await askChoice(`${what}; the browser gives each QSMxT process at most 4 GB, so it may run out of memory.`,
      [{ label: "Run anyway", value: "run" as const }], "Cancel");
    if (go !== "run") return undefined;
  }
  // One run, or settings the split cannot carry (accepted recommendations): one process.
  if (plan.runs.length < 2 || plan.accepts) return jobs.run(line);
  const script = splitScript({ vfs, follower: runFollower }, plan, line);
  return jobs.run(line, script, `QSM run: ${plan.runs.length} runs`);
}

/**
 * `qsmxt run … --variant` refused: the variant holds results made with other settings. As the
 * TUI asks: Replace results (`--replace`), Keep both (a new variant "<name> (2)", the next free
 * number), or Cancel.
 */
async function variantClash(args: string[], clash: Extract<ApiError, { code: "variant_settings_differ" }>): Promise<number | undefined> {
  const name = clash.name;
  const differs = clash.differences.map((d) => `${d.label}: ${d.from} → ${d.to}`).join("; ");
  const choice = await askChoice(`${name}'s results were made with different settings${differs ? ` (${differs})` : ""}.`, [
    { label: "Replace results", value: "replace" as const, danger: true },
    { label: "Keep both", value: "both" as const },
  ], "Cancel");
  if (!choice) return undefined;
  // The arguments without --variant [name] and --replace.
  const rest: string[] = [];
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--replace") continue;
    if (args[i] === "--variant") {
      if (args[i + 1] !== undefined && !args[i + 1].startsWith("-")) i++;
      continue;
    }
    if (args[i].startsWith("--variant=")) continue;
    rest.push(args[i]);
  }
  const variant = choice === "both" ? clash.next_free.name : name;
  const next = ["qsmxt", ...rest, "--variant", variant, ...(choice === "replace" ? ["--replace"] : [])];
  return command(next.map((w) => quote(w)).join(" "));
}

/**
 * The activity of a qsmxt command that writes files under /data (a conversion, a run): what it
 * writes is looked at once it has finished. The TUI, help and checks write nothing.
 */
function writing(args: string[]): ReturnType<Recogniser["activity"]> | undefined {
  const [sub] = args;
  if (!sub || /^(tui|validate|help|--help|-h|--version|news|recommend)$/.test(sub)) return undefined;
  // It holds back only the folder it writes: its last /data path that is not a file already
  // (a conversion's or run's output); unknown, everything.
  const out = args.slice(1).filter((a) => a.startsWith("/data") && vfs.lookup(a)?.kind !== "file").pop();
  return recogniser.activity(`qsmxt ${sub} is writing files…`, "Being written…", undefined, out);
}

/** Every file under `dir`, as a zip download. */
function downloadZip(dir: string): void {
  if (downloadsOff) return toast(backend.refusal("download"), "info");
  const base = dir.split("/").pop() || "results";
  const items: ZipItem[] = [];
  let skipped = 0;
  for (const [path] of vfs.walk(dir)) {
    // The intermediate images (workflow/, hundreds of MB) stay out; their records and graphs go in.
    if (/\/workflow\/.*\.nii(\.gz)?$/i.test(path)) {
      skipped++;
      continue;
    }
    items.push({ path, name: `${base}/${path.slice(dir.length + 1)}` });
  }
  const name = base === "qsmxt" ? `${dir.split("/").slice(-3, -2)[0] ?? "qsmxt"}-qsmxt-results` : base;
  void zipDownload(downloadHost, items, name, skipped ? `, without the ${skipped} intermediate images in workflow/` : "");
}

const downloadHost = { vfs, note: (text: string, kind: "info" | "error" = "info") => toast(text, kind) };

/** One run's results (of several): the same download, of its outputs and records only. */
function downloadRun(state: RunState, run: string): void {
  if (downloadsOff) return toast(backend.refusal("download"), "info");
  // Its published outputs (the intermediate images stay out, as in "Download all").
  const outputs = state.outputs.filter((o) => o.run === run && o.published).map((o) => o.path);
  const workflow = outputs.map((p) => p.match(/^(.*\/workflow\/[^/]+(?:\/ses-[^/]+)?)\//)?.[1]).find(Boolean);
  const records = workflow ? [...vfs.walk(workflow)].map(([p]) => p).filter((p) => !/\.nii(\.gz)?$/i.test(p)) : [];
  if (!outputs.length) return toast(`${run} has no outputs yet.`, "info");
  const dataset = state.bidsDir.split("/").pop() || "qsmxt";
  const folder = `${dataset}-${run}`;
  const items = [...new Set([...outputs, ...records])].map((path) => ({ path, name: `${folder}/${path.slice(state.outputDir.length + 1)}` }));
  void zipDownload(downloadHost, items, folder);
}

/** A NIfTI file's header, gunzipped as far as needed. */
function niftiHeader(bytes: Uint8Array): DataView | undefined {
  let raw = bytes;
  if (bytes[0] === 0x1f && bytes[1] === 0x8b) {
    const chunks: Uint8Array[] = [];
    let got = 0;
    const stream = new Gunzip((chunk) => { chunks.push(chunk); got += chunk.length; });
    for (let at = 0; at < bytes.length && got < 540; at += 16384) stream.push(bytes.subarray(at, at + 16384));
    raw = new Uint8Array(got);
    let o = 0;
    for (const c of chunks) { raw.set(c, o); o += c.length; }
  }
  return raw.length >= 348 ? new DataView(raw.buffer, raw.byteOffset, raw.length) : undefined;
}

const DATATYPES: Record<number, string> = { 2: "uint8", 4: "int16", 8: "int32", 16: "float32", 64: "float64", 256: "int8", 512: "uint16", 768: "uint32" };

function showMetadata(path: string): void {
  const stored = vfs.lookup(path);
  if (stored?.kind === "file" && !isLoaded(stored)) {
    void vfs.ensure(stored).then(() => showMetadata(path), (error) => toast(`Could not read ${path}: ${errorText(error)}`));
    return;
  }
  const lines: string[] = [path, ""];
  try {
    const h = niftiHeader(vfs.readFile(path));
    if (h) {
      const le = h.getInt32(0, true) === 348;
      const i16 = (o: number) => h.getInt16(o, le);
      const f32 = (o: number) => h.getFloat32(o, le);
      const ndim = i16(40);
      const dims = Array.from({ length: ndim }, (_, i) => i16(42 + 2 * i));
      const pix = Array.from({ length: Math.min(ndim, 3) }, (_, i) => +f32(80 + 4 * i).toFixed(4));
      const descrip = decoder.decode(new Uint8Array(h.buffer, h.byteOffset + 148, 80)).replace(/\0.*$/s, "");
      lines.push("NIfTI header",
        `  dimensions   ${dims.join(" × ")}`,
        `  voxel size   ${pix.join(" × ")} mm`,
        `  data type    ${DATATYPES[i16(70)] ?? i16(70)}`,
        `  scaling      ${f32(112)} × value + ${f32(116)}`,
        `  qform/sform  ${i16(252)} / ${i16(254)}`,
        ...(descrip ? [`  description  ${descrip}`] : []), "");
    }
  } catch (error) {
    lines.push(`Could not read the header: ${errorText(error)}`, "");
  }
  const sidecar = path.replace(/\.nii(\.gz)?$/i, ".json");
  if (vfs.exists(sidecar)) {
    try {
      lines.push(`Sidecar ${sidecar}`, JSON.stringify(JSON.parse(decoder.decode(vfs.readFile(sidecar))), null, 2));
    } catch {
      lines.push(`Sidecar ${sidecar} (not valid JSON)`);
    }
  } else lines.push("No JSON sidecar beside it.");
  const pre = document.createElement("pre");
  pre.className = "view-text";
  pre.textContent = lines.join("\n");
  openView(`meta:${path}`, `${path.split("/").pop()} · metadata`, { element: pre }, `Metadata of ${path}`);
}

/** Picks one of `options` in a small dialog. */
function choose(message: string, options: string[]): Promise<string | undefined> {
  return new Promise((resolve) => {
    const dialog = document.createElement("dialog");
    dialog.className = "ask choose";
    const text = document.createElement("p");
    text.textContent = message;
    const list = document.createElement("div");
    list.className = "choose-list";
    const finish = (answer?: string) => {
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    for (const option of options) list.append(button(option.replace(/^\/data\//, ""), option, () => finish(option)));
    const cancel = button("Cancel", "", () => finish());
    dialog.append(text, list, cancel);
    dialog.addEventListener("cancel", (event) => { event.preventDefault(); finish(); });
    document.body.append(dialog);
    dialog.showModal();
  });
}


async function overlay(path: string): Promise<void> {
  const here = path.split("/").slice(0, -1).join("/");
  const others = [...vfs.walk("/data")].map(([p]) => p).filter((p) => p !== path && /\.nii(\.gz)?$/i.test(p))
    .sort((a, b) => Number(b.startsWith(here)) - Number(a.startsWith(here)) || a.localeCompare(b)).slice(0, 40);
  if (!others.length) return toast("There is no other NIfTI file to overlay it on.", "info");
  const base = await choose(`Overlay ${path.split("/").pop()} on:`, others);
  if (!base) return;
  const view = layeredView([
    { name: base.split("/").pop()!, bytes: await vfs.load(base), ...layerStyle(overlayKind(base), false) },
    { name: path.split("/").pop()!, bytes: await vfs.load(path), ...layerStyle(overlayKind(path) ?? "overlay", true) },
  ]);
  openView(`overlay:${path}:${base}`, `${path.split("/").pop()} on ${base.split("/").pop()}`, view, `${path} over ${base}`);
}

const guide = new Guide({
  vfs, recogniser, command, openFile: (path, mode) => openFile(path, mode), overlay: (path) => void overlay(path),
  metadata: showMetadata, download: downloadZip,
  showRun: () => { if (lastRun && dock.has(lastRun.key)) dock.focus(lastRun.key); },
  buildBids: (files, target) => openBidsBuilder(files, target),
  createBids: (from, inputs, target) => createBids(from, inputs, target),
  viewResults: (deriv) => viewResults(deriv),
  tui,
  runPipeline: (bids, anchor) => {
    const found = recogniser.found.get(bids);
    runMenu(pipelinesHost, anchor ?? $("#tree"), bids, [], found?.kind === "bids" ? found.report : undefined);
  },
  deleteData: (path) => void deleteData(path),
  rerun: (state, runs) => rerunRuns(state, runs),
  viewDataset: (bids, run) => viewDataset(bids, run),
  viewProblems: (bids) => viewProblems(bids),
});

/**
 * A dataset's problems (Details): the Dataset view, its table on the runs with problems and the
 * dataset's own above them; a dataset with no runs at all, its problems in a note.
 */
function viewProblems(bids: string): void {
  const found = recogniser.found.get(bids);
  const report = found?.kind === "bids" ? found.report : undefined;
  if (!report?.runs.length) return toast(report?.problems.join(" · ") || (found?.kind === "bids" && found.error) || "No problems recorded.", "info");
  viewDataset(bids);
  if (report.runs.length < 2) return toast(report.problems.join(" · ") || "No problems recorded.", "info");
  openDatasets.get(bids)?.showProblems();
}

/** A pipeline's details tab (the Pipelines sidebar): a preview the next one replaces, or kept. */
function showPipeline(p: { key: string; arg: string; name: string; dataset?: string; unavailable?: string }, actions: (anchor: HTMLElement) => MenuEntry[], pin: boolean): void {
  const id = `pipeline:${p.key}`;
  if (dock.has(id)) {
    if (pin) dock.pin(id);
    dock.focus(id);
    return;
  }
  const view = new PipelineView({ show: (pipeline, dataset, run) => pipelineShow(pipeline, dataset, run, true), note: (text) => toast(text, "info"), actions }, p.arg, p.dataset, p.unavailable);
  dock.open({
    id, title: `Pipeline · ${p.name}`, tooltip: `${p.name}${p.dataset ? ` (${p.dataset})` : ""}`, preview: !pin, position: dock.mainPosition(),
    view: { element: view.element },
  });
}

/** The bytes under `path` (from the files' sizes; nothing is read). */
function bytesUnder(path: string): number {
  let bytes = 0;
  try {
    for (const [, node] of vfs.walk(path)) bytes += node.size;
  } catch {}
  return bytes;
}

/**
 * Whether nothing uses `path` now (the TUI on it, the terminal's command or a job naming it):
 * when something does, asks whether to stop it first (Stop and delete), and stops it.
 */
async function stopUsersOf(path: string, inside: (p: string | undefined) => boolean, name: string, verb: string): Promise<boolean> {
  const tui = shell.tuiRunning && inside(tuiState?.bids_dir);
  const terminalCommand = shell.busy && !shell.tuiRunning && shell.current.includes(path);
  const jobsOn = jobs.active.filter((j) => j.line.includes(path));
  const users = [...(tui ? ["the TUI"] : []), ...(terminalCommand ? ["the terminal's command"] : []), ...jobsOn.map((j) => `"${j.title}"`)];
  if (!users.length) return true;
  const go = await askChoice(`${name} is in use by ${users.join(", ")}.`, [{ label: `Stop and ${verb}`, value: "stop" as const, danger: true }], "Cancel");
  if (go !== "stop") return false;
  if (tui || terminalCommand) shell.stop();
  for (const j of jobsOn) dock.close(j.id);
  // Until they have ended (a few seconds at most).
  const until = performance.now() + 5000;
  while (performance.now() < until && ((tui || terminalCommand) && shell.busy || jobs.active.some((j) => jobsOn.some((x) => x.id === j.id)))) {
    await new Promise((r) => setTimeout(r, 100));
  }
  return true;
}

/** "Delete this run's results…": run `run`'s outputs in results folder `deriv` and its workflow
 * folder, asking first with their size. */
async function deleteRunResults(deriv: string, run: string): Promise<void> {
  // What QSMxT says the run made there (its published outputs) and its workflow folder.
  const detail = await backend.call("results.get", { folder: fromPage(deriv), runs: [run] }).catch(() => undefined);
  const mine = detail?.runs.find((r) => r.key === run);
  const files = new Set<string>((mine?.outputs ?? []).filter((o) => o.published).map((o) => toPage(o.path)));
  const work = mine?.workflow_dir ? toPage(mine.workflow_dir) : undefined;
  let bytes = 0;
  for (const f of files) bytes += (vfs.lookup(f) as { size?: number } | undefined)?.size ?? 0;
  if (work) bytes += bytesUnder(work);
  if (!files.size && !work) return toast(`No results of ${run.replace(/_/g, " · ")} to delete.`, "info");
  const label = run.replace(/_/g, " · ");
  if (!await stopUsersOf(deriv, (p) => !!p && (deriv.startsWith(`${p}/`) || p === deriv), label, "delete")) return;
  if (!await ask(`Delete the results of ${label} (${formatSize(bytes)})? Its other runs' results stay.`, { confirm: "Delete", danger: true })) return;
  for (const f of files) {
    try {
      vfs.remove(f);
    } catch {}
  }
  if (work) {
    try {
      vfs.remove(work);
    } catch {}
  }
  app.refresh(datasetOf(deriv));
  await explorer.refresh();
  recogniser.scan();
  datasetsSoon();
  void showStoreUse();
  toast(`Deleted the results of ${label}.`, "info");
}

/**
 * Delete… on a dataset, a results folder or a DICOM or NIfTI folder: asks first, with what goes
 * and its size. Deleting a dataset takes its results too. A folder linked from this computer is
 * only removed from QSMxT (unlinked): its files there stay. Refused while a command or the TUI
 * uses it.
 */
async function deleteData(path: string): Promise<void> {
  const inside = (p: string | undefined) => !!p && (p === path || p.startsWith(`${path}/`) || path.startsWith(`${p}/`));
  const name = path.replace(/^\/data\/?/, "");
  if (!await stopUsersOf(path, inside, name, "delete")) return;
  const found = recogniser.found.get(path);
  const linkedName = linked.list().find((f) => path === `/data/${f.name}`)?.name;
  const inLinked = linked.list().find((f) => path.startsWith(`/data/${f.name}/`))?.name;
  const size = formatSize(bytesUnder(path));
  let what = `${name} (${size})`;
  if (found?.kind === "bids") {
    const subjects = found.report?.subjects?.length ?? new Set(found.report?.runs.map((r) => r.key.match(/sub-([^_]+)/)?.[1])).size;
    const results = [...recogniser.found.values()].filter((f) => f.kind === "results" && f.path.startsWith(`${path}/`));
    const resultsSize = results.reduce((sum, r) => sum + bytesUnder(r.path), 0);
    what = `${name} (${subjects ? `${subjects} subject${subjects === 1 ? "" : "s"}, ` : ""}${size})`;
    if (resultsSize) what += `, including its QSMxT results (${formatSize(resultsSize)})`;
  } else if (found?.kind === "results") {
    what = `the QSMxT results in ${name} (${size})`;
  }
  const message = linkedName
    ? `Remove ${what} from QSMxT? The folder on this computer is not touched; link it again to work in it.`
    : backend.host ? `Delete ${what} from ${path.replace(/^\/data/, backend.root)} on ${backend.host}? This can't be undone.`
    : `Delete ${what}? This removes it from this browser's storage.${inLinked ? ` The files in ${inLinked} on this computer stay.` : ""}`;
  if (!await ask(message, { confirm: linkedName ? "Remove from QSMxT" : "Delete", danger: true })) return;
  if (linkedName) await linked.unlink(linkedName);
  for (const id of dock.ids()) {
    const rest = id.replace(/^(results|run|grid|dataset):/, "");
    if (rest === path || rest.startsWith(`${path}/`) || (id === MASK_PANEL && inside(tuiState?.bids_dir))) dock.close(id);
  }
  try {
    vfs.remove(path);
  } catch (error) {
    return toast(`Could not delete ${name}: ${error instanceof Error ? error.message : String(error)}`);
  }
  await explorer.refresh();
  recogniser.scan();
  datasetsSoon();
  void showStoreUse();
  toast(linkedName ? `Removed ${name} from QSMxT.` : `Deleted ${name}.`, "info");
}

// The sidebar's tabs: Files (the explorer) and Datasets (datasets.ts), kept for the session.
/** What the saved pipelines' section and Run pipeline… need (pipelines.ts). */
const pipelinesHost: PipelinesHost = {
  vfs, quiet,
  command: (line) => void command(line),
  note: (text, kind = "info") => toast(text, kind),
  tui: (message) => tuiOn(message as TuiMessage),
  saveTuiSettings,
  download: (bytes, name) => {
    const link = document.createElement("a");
    link.href = blobUrl(bytes, "application/toml");
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  },
  changed: () => datasetsSoon(),
};
const datasets = new DatasetsView({
  results: (bids) => app.listOf(bids),
  vfs, recogniser, guide, pipelines: pipelinesHost, tuiRunning: () => shell.tuiRunning,
  viewResults: (deriv, run) => viewResults(deriv, run),
  openFile: (path) => openFile(path),
  command: (line) => void command(line),
  tui,
  viewDataset: (bids, run) => viewDataset(bids, run),
  deleteRunResults: (deriv, run) => void deleteRunResults(deriv, run),
});
$("#datasets-pane").append(datasets.element);
// The Pipelines tab (pipelinespanel.ts).
const pipelinesPanel = new PipelinesPanel({ ...pipelinesHost, found: () => [...recogniser.found.values()], tuiState: () => tuiState, showDetails: showPipeline });
$("#pipelines-pane").append(pipelinesPanel.element);
datasetsSoon = () => { datasets.soon(); pipelinesPanel.render(); };
function sideTab(which: "files" | "datasets" | "pipelines"): void {
  for (const [id, name] of [["#side-files", "files"], ["#side-datasets", "datasets"], ["#side-pipelines", "pipelines"]] as const) {
    const b = $(id);
    b.classList.toggle("on", name === which);
    b.setAttribute("aria-selected", String(name === which));
  }
  for (const pane of document.querySelectorAll<HTMLElement>(".files-pane")) pane.hidden = which !== "files";
  $("#datasets-pane").hidden = which !== "datasets";
  $("#pipelines-pane").hidden = which !== "pipelines";
  if (which === "datasets") datasets.render();
  if (which === "pipelines") pipelinesPanel.render();
  try {
    sessionStorage.setItem("qsmxt-side-tab", which);
  } catch {}
}
$("#side-files").addEventListener("click", () => sideTab("files"));
$("#side-datasets").addEventListener("click", () => sideTab("datasets"));
$("#side-pipelines").addEventListener("click", () => sideTab("pipelines"));
try {
  const side = sessionStorage.getItem("qsmxt-side-tab");
  if (side === "datasets" || side === "pipelines") sideTab(side);
} catch {}

/**
 * Creating a BIDS dataset happens in the TUI: its NIfTI or DICOM mode with these inputs and the
 * output, scanned at once. A TUI that cannot take it (an older qsmxt.wasm) gets the BIDS builder
 * for NIfTI, and the one-step conversion for DICOM.
 */
function createBids(from: "nifti" | "dicom", inputs: string[], target: string): void {
  const can = tuiState?.capabilities;
  if (shell.tuiRunning && can && !can.includes("convert")) {
    if (from === "nifti") return openBidsBuilder(inputs.flatMap((p) => /\.nii(\.gz)?$/i.test(p) ? [p] : niftiOf(vfs, p)), target);
    void command(["qsmxt", "dicom-convert", quote(inputs[0]), quote(target)].join(" "));
    return;
  }
  tuiOn({ convert: { from, inputs, output: target } });
  // The keyboard goes to the TUI, started or not (after the menu that asked has closed).
  setTimeout(() => terminal.focus(), 50);
}

/** What the TUI's NIfTI conversion has in focus, side by side (tuipreview.ts). */
let tuiPreview: TuiPreviewView | undefined;
const TUI_PREVIEW_PANEL = "tui-preview:";
function showTuiPreview(preview: TuiPreview): void {
  if (!tuiPreview || !dock.has(TUI_PREVIEW_PANEL)) {
    // Opened beside the TUI, which keeps the keyboard.
    const typing = document.activeElement as HTMLElement | null;
    tuiPreview = new TuiPreviewView(vfs);
    // Beside the TUI, never as a tab over it: with the other panels, else to its right.
    const terminalGroup = dock.api.getPanel("terminal")?.group;
    const other = dock.ids().find((id) => id !== "terminal" && dock.api.getPanel(id)?.group !== terminalGroup);
    openPanel({ id: TUI_PREVIEW_PANEL, title: "Images", tooltip: "The images the TUI's NIfTI → BIDS conversion has in focus", view: tuiPreview,
      position: other ? { referencePanel: other, direction: "within" } : { referencePanel: "terminal", direction: "right" },
      onClose: () => { tuiPreview = undefined; } });
    // The dock lays the new panel out over a few frames (the terminal's box can be hidden for one,
    // which drops its focus): the keyboard goes back if nothing else took it.
    const back = typing && typing !== document.body ? typing : terminal;
    for (const wait of [150, 500, 1200]) setTimeout(() => { if (document.activeElement === document.body) back.focus(); }, wait);
  }
  tuiPreview.show(preview);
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
    vfs, quiet, command,
    runQsm: (dir) => void command(runQsm(dir, PRESETS[0][1])),
    tui,
    reveal: (dir) => {
      const rel = dataPath(dir);
      if (rel) explorer.expand(rel);
      void explorer.refresh();
      recogniser.recheck(dir);
    },
  }, files, target);
  openPanel({ id: "bids:", title: "Build BIDS", tooltip: "BIDS builder: qsmxt nifti-convert", view: bidsWizard, onClose: () => { bidsWizard = undefined; } });
}

function newNifti(since: number): string[] {
  const found: string[] = [];
  for (const [path, node] of vfs.walk("/data")) if (node.mtime >= since && /\.nii(\.gz)?$/i.test(path)) found.push(path);
  return found;
}

const shell = new Shell(terminal, vfs, {
  run(args, cwd) {
    const follower = runFollower();
    const process = startProcess(args, cwd, (_fd, data) => terminal.write(data), () => [terminal.cols, terminal.rows], (json) => follower.event(json));
    const activity = writing(args);
    void process.exited.then(() => {
      activity?.done();
      follower.ended(false);
      afterExit(process, follower.emitted);
    });
    return process;
  },
  open: (path) => openFile(path),
  example: fetchExample,
  busy(running) {
    stopButton.disabled = !running;
    // The TUI button stays on while the TUI runs, to bring it back to the keyboard.
    tuiButton.disabled = running && !shell.tuiRunning;
    activity.update();
    if (!running) showTuiState(undefined);
    if (!running && dock.api.getPanel("terminal")?.api.isVisible) terminal.focus();
  },
});

const stopButton = $<HTMLButtonElement>("#stop");
const tuiButton = $<HTMLButtonElement>("#tui");
stopButton.addEventListener("click", () => shell.stop());
tuiButton.addEventListener("click", () => openTui());

// The Welcome tab (welcome.ts): first on each load, unless turned off; the Layout menu reopens it.
function openTui(): void {
  dock.reopen("terminal");
  if (!shell.busy && module) shell.execute("qsmxt tui");
}
// With every tab closed, the Welcome tab comes back.
dock.api.onDidRemovePanel(() => queueMicrotask(() => { if (!dock.api.totalPanels) showWelcome(); }));
/** The command line: the main terminal's prompt, or a new shell tab while it is busy. */
function openShell(): void {
  // qsmxt web --shell full: a real shell; --shell none: none.
  if (backend.shell === "full") return jobs.newShell();
  if (backend.shell === "none") return toast(backend.refusal("shell"), "info");
  if (shell.busy) return jobs.newShell();
  dock.reopen("terminal");
}
// The TUI's settings as a file (pipeline_config.toml): out of the running TUI (save_config), and
// into it (load_config), starting it when it is not running.
const settingsInput = $<HTMLInputElement>("#settings-input");
function importSettings(): void {
  settingsInput.click();
}
settingsInput.addEventListener("change", () => {
  const file = settingsInput.files?.[0];
  settingsInput.value = "";
  if (file) void importSettingsFile(file);
});
async function importSettingsFile(file: File): Promise<void> {
  const path = `/tmp/qsmxt-settings/${file.name.replace(/[^\w.-]/g, "_")}`;
  vfs.mkdirp("/tmp/qsmxt-settings");
  vfs.writeFile(path, new Uint8Array(await file.arrayBuffer()));
  tuiOn({ load_config: path });
  toast(`Loading ${file.name} into the TUI…`, "info");
}
/** The TUI's settings written to `path`: the running TUI's, or a TUI started for it. */
async function saveTuiSettings(path: string): Promise<boolean> {
  vfs.mkdirp(path.slice(0, path.lastIndexOf("/")));
  const starting = !shell.tuiRunning;
  tuiOn({ save_config: path });
  // The TUI takes page messages every pass of its loop (about 0.1 s); starting takes longer.
  for (let i = 0; i < (starting ? 300 : 30) && !vfs.exists(path); i++) await new Promise((r) => setTimeout(r, 100));
  return vfs.exists(path);
}

async function exportSettings(): Promise<void> {
  const path = `/tmp/qsmxt-settings/export-${Date.now().toString(36)}.toml`;
  if (!(await saveTuiSettings(path))) return toast("The TUI did not write its settings: is it a version that can?", "info");
  const link = document.createElement("a");
  link.href = blobUrl(vfs.readFile(path), "application/toml");
  link.download = "pipeline_config.toml";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  vfs.remove(path);
}
$("#tui-settings").addEventListener("click", (event) => {
  event.stopPropagation();
  document.querySelector(".layout-popup")?.remove();
  const anchor = event.currentTarget as HTMLElement;
  const menu = document.createElement("div");
  menu.className = "context-menu layout-popup";
  menu.role = "menu";
  for (const [label, run] of [["Save as pipeline…", () => void saveTuiAsPipeline(pipelinesHost)], ["Import pipeline…", () => pipelinesPanel.chooseFile()],
    ["Import settings file…", importSettings], ["Export settings file", () => void exportSettings()]] as const) {
    const entry = button(label, "", () => { menu.remove(); run(); });
    entry.role = "menuitem";
    menu.append(entry);
  }
  const box = anchor.getBoundingClientRect();
  menu.style.top = `${box.bottom + 4}px`;
  menu.style.left = `${box.left}px`;
  document.body.append(menu);
  const dismiss = () => { menu.remove(); document.removeEventListener("click", dismiss); };
  setTimeout(() => document.addEventListener("click", dismiss), 0);
});

const welcome = new Welcome({
  results: (bids) => app.listOf(bids),
  example: () => $<HTMLButtonElement>("#example").click(),
  uploadFiles: () => uploadInput.click(),
  uploadFolder: () => folderInput.click(),
  linkFolder: linkingSupported() && !backend.filesOnServer ? () => void linkFolder() : undefined,
  vfs,
  processing: () => new Set(app.going().map((i) => i.run.bidsDir)),
  intro: backend.kind === "native" ? `QSMxT runs on ${backend.host}, natively. Your files are in ${backend.root} there: what you upload is copied there, and runs write there.` : undefined,
  openTui,
  openShell,
  found: () => [...recogniser.found.values()].sort((a, b) => b.changed - a.changed),
  card: (found) => guide.card(found),
  pending: () => recogniser.pending,
});
recogniser.onUpdate(() => welcome.refresh());

// The header's activity indicator (activity.ts): every task going now, from the live state.
/** A file QSMxT is fetching now (a model's weights), while it comes. */
let fetching: { name: string; done: number; total: number } | undefined;
function liveTasks(): Task[] {
  const tasks: Task[] = [];
  for (const info of app.going()) {
    const s = liveState(info.run);
    const panel = info.key;
    const step = [...s.steps].reverse().find((x) => x.seconds === undefined) ?? s.steps[s.steps.length - 1];
    const current = step?.run ?? s.runs.find((r) => !s.done?.[r]) ?? s.runs[0] ?? "";
    const at = s.runs.indexOf(current);
    const finishedRuns = s.runs.filter((r) => s.done?.[r]).length;
    const what = step ? (step.seconds === undefined && step.what) || step.label : "Starting";
    tasks.push({
      label: current.replace(/_/g, " · ") || (s.bidsDir.split("/").pop() ?? "QSM"),
      detail: `${what}${s.runs.length > 1 ? ` (${at + 1}/${s.runs.length})` : ""}`,
      progress: s.runs.length > 1 ? finishedRuns / s.runs.length : undefined,
      open: () => dock.has(panel) && dock.focus(panel),
    });
  }
  // Jobs that are not a run with a view (conversions, checks), and the terminal's command.
  const followed = app.going().length > 0;
  for (const j of jobs.active) {
    if (followed && /^QSM run/.test(j.title)) continue;
    tasks.push({ label: j.title, detail: j.queued ? "queued" : undefined, open: () => dock.focus(j.id) });
  }
  if (shell.busy && !shell.tuiRunning && !(followed && /^run\b/.test(shell.current))) {
    tasks.push({ label: `qsmxt ${shell.current}`.trim(), open: () => { dock.reopen("terminal"); terminal.focus(); } });
  }
  for (const p of recogniser.pending) {
    if (p.finished || p.error) continue;
    tasks.push({
      label: `${p.kind === "Upload" ? "Uploading" : "Downloading"} ${p.path.replace(/^\/data\/?/, "") || "/data"}`,
      detail: p.total ? `${p.done} / ${p.total} files${p.bytes ? ` · ${(p.bytes / 1e6).toFixed(0)} MB` : ""}` : undefined,
      progress: p.total ? p.done / p.total : undefined,
      open: () => showWelcome(),
    });
  }
  if (fetching) {
    tasks.push({ label: `Downloading ${fetching.name}`, detail: fetching.total ? `${(fetching.done / 1e6).toFixed(0)} of ${(fetching.total / 1e6).toFixed(0)} MB` : `${(fetching.done / 1e6).toFixed(0)} MB`, progress: fetching.total ? fetching.done / fetching.total : undefined });
  }
  return tasks;
}
const activity = new ActivityIndicator($<HTMLButtonElement>("#activity"), liveTasks);
recogniser.onUpdate(() => activity.update());
jobs.onChange(() => activity.update());
recogniser.onUpdate(() => maskPreview?.datasetsChanged());
guide.onTuiChange(() => welcome.refresh());
function showWelcome(activate = true): void {
  dock.open({
    id: "welcome", title: "Welcome", tooltip: "Welcome: how to start", element: welcome.element, activate, withTerminal: true,
    position: dock.has("terminal") ? { referencePanel: "terminal", direction: "within" } : undefined, index: 0,
  });
  welcome.refresh();
}

$("#help").addEventListener("click", () => {
  if (!shell.busy) shell.execute("help");
  dock.reopen("terminal");
});

// /data kept in the browser between visits (persist.ts): read back on load, stored as it changes.
const store = new DataStore(vfs);
let storeErrorShown = false;
store.onError = (why) => {
  $("#store-note").textContent = `Files could not be stored in this browser (${why}): download what you want to keep.`;
  if (!storeErrorShown) toast(`Storing files in this browser failed: ${why}. Download what you want to keep, or clear stored files.`);
  storeErrorShown = true;
};
const storeOpened = (backend.filesOnServer ? Promise.resolve(undefined) : store.open()).catch((error) => {
  console.warn("qsmxt: the stored files could not be read", error);
  return undefined;
});
const storeUse = $("#store-use");
const storeClear = $<HTMLButtonElement>("#store-clear");
async function showStoreUse(): Promise<void> {
  if (backend.freeBytes) {
    // The root's free space on the server.
    const free = await backend.freeBytes();
    storeUse.textContent = free ? `${formatSize(free)} free` : "";
    return;
  }
  storeUse.textContent = store.unavailable ? "" : (await storageUse()) ?? "";
}
store.onFlushed = () => void showStoreUse();
storeClear.addEventListener("click", async () => {
  // Nothing may be writing /data meanwhile.
  if (jobs.busy || (shell.busy && !shell.tuiRunning)) return toast("Wait for the running commands to finish (or stop them), then clear.", "info");
  const sure = await ask("Remove every file in /data, here and as stored in this browser? Anything you have not downloaded is lost.",
    { confirm: "Clear stored files", danger: true });
  if (!sure) return;
  // The tabs showing those files go too (their views would read files that are gone).
  for (const id of dock.ids()) if (id.startsWith("/data/") || id.startsWith("results:") || id.startsWith("run:") || id.startsWith("dataset:") || id === MASK_PANEL) dock.close(id);
  linked.disconnectAll();
  await store.clear();
  for (const [name] of vfs.list("/data")) vfs.remove(`/data/${name}`);
  await explorer.refresh();
  recogniser.scan();
  void showStoreUse();
  toast("Cleared the files stored in this browser.", "info");
});

// A folder on this computer to work in (linked.ts): read into /data/<folder>, changes written back.
const linked = new LinkedFolders(vfs);
linked.onNote = (text, kind) => toast(text, kind);
const linkedBox = $("#linked-folders");
linked.onChange = () => {
  linkedBox.replaceChildren(...linked.list().map(({ name, connected }) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = `link linked-folder${connected ? " connected" : ""}`;
    b.textContent = connected ? `↔ ${name}` : `Reconnect ${name}`;
    b.title = connected ? `/data/${name} is linked to ${name} on this computer: changes are written back to it. Click to write them now.`
      : `Allow writing to ${name} on this computer again (files new there are read in, changes here are written back)`;
    b.addEventListener("click", async () => {
      if (connected) {
        await linked.flush();
        toast(`${name} on this computer is up to date.`, "info");
      } else if (await linked.reconnect(name)) {
        await explorer.refresh();
        toast(`Reconnected ${name}.`, "info");
      }
    });
    return b;
  }));
};
async function linkFolder(): Promise<void> {
  const name = await linked.pick();
  if (!name) return;
  await explorer.refresh();
  recogniser.scan();
  toast(`Working in ${name}: QSMxT sees it at /data/${name}, and writes results back to it.`, "info");
}
const linkButton = $<HTMLButtonElement>("#link-folder");
linkButton.hidden = !linkingSupported() || backend.filesOnServer;
linkButton.addEventListener("click", () => void linkFolder());
void storeOpened.then(() => linked.load()).then(() => {
  const waiting = linked.list().filter((f) => !f.connected);
  if (waiting.length === 1) {
    const name = waiting[0].name;
    toast(`${name} on this computer needs reconnecting before results are written back to it.`, "info",
      { label: `Reconnect ${name}`, run: () => void linked.reconnect(name).then(() => explorer.refresh()) });
  }
});

/** Reads /data back from the browser's storage, and resumes an example download cut short. */
async function restoreData(): Promise<void> {
  const restored = await storeOpened;
  const note = $("#store-note");
  if (store.unavailable === "other-tab") {
    note.textContent = "QSMxT is open in another tab, which keeps the stored files: files here are kept in this tab's memory only.";
    toast("QSMxT is open in another tab: this one works in memory only, and keeps nothing after it closes.", "info");
    return;
  }
  if (store.unavailable === "skipped") {
    note.textContent = "The files stored in this browser were not loaded: this tab keeps its files in memory only. Reload to load them.";
    return;
  }
  if (store.unavailable) {
    note.textContent = "Files are kept in this tab's memory only (this browser cannot store them): download what you want to keep.";
    return;
  }
  storeClear.hidden = false;
  // Kept unless the browser is short of space (Chromium grants this without asking).
  void navigator.storage.persist?.().catch(() => false);
  void showStoreUse();
  if (restored) {
    console.info(`qsmxt: restored ${restored.files} stored files (${formatSize(restored.bytes)}) in ${restored.ms} ms`);
    (window as unknown as { qsmxtRestored?: unknown }).qsmxtRestored = restored;
    recogniser.settledNow();
  }
  if (vfs.exists(`${EXAMPLE_DIR}/${EXAMPLE_MARKER}`)) $<HTMLButtonElement>("#example").click();
}

/** Fetches and compiles qsmxt.wasm, showing how much has arrived. */
async function loadModule(): Promise<WebAssembly.Module> {
  const response = await fetch(WASM_URL);
  if (!response.ok || !response.body) throw new Error(`HTTP ${response.status} fetching ${WASM_URL}`);
  const total = Number(response.headers.get("content-length") ?? 0);
  let loaded = 0;
  let last = 0;
  const counted = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      loaded += chunk.length;
      if (performance.now() - last > 100) {
        showProgress("Loading QSMxT", loaded, total);
        last = performance.now();
      }
      controller.enqueue(chunk);
    },
  }));
  const started = performance.now();
  const compiled = await WebAssembly.compileStreaming(new Response(counted, { headers: { "Content-Type": "application/wasm" } }));
  hideProgress();
  console.info(`qsmxt.wasm: ${formatSize(loaded)} loaded and compiled in ${((performance.now() - started) / 1000).toFixed(1)} s`);
  return compiled;
}

async function start(): Promise<void> {
  if (nativeLink) return startNative(nativeLink);
  terminal.writeln("\x1b[1;38;5;141mQSMxT\x1b[0m in your browser \x1b[2m(qsmxt compiled to WebAssembly)\x1b[0m");
  if (!await isolate()) {
    moduleSettled(undefined);
    setStatus("This browser cannot run QSMxT here", "failed");
    terminal.writeln("\r\nQSMxT needs shared memory for its threads (a cross-origin isolated page), which this browser did not allow. Try a current Chrome, Edge or Firefox.");
    return;
  }
  const t0 = performance.now();
  try {
    module = await loadModule();
    moduleSettled(module);
  } catch (error) {
    moduleSettled(undefined);
    setStatus("QSMxT failed to load", "failed");
    terminal.writeln(`\r\nCould not load ${WASM_URL}: ${errorText(error)}`);
    return;
  }
  const seconds = ((performance.now() - t0) / 1000).toFixed(1);
  (window as unknown as Record<string, unknown>).qsmxtLoadSeconds = Number(seconds);
  setStatus("Ready", "ready");
  terminal.writeln(`\x1b[2mLoaded in ${seconds} s. Type \x1b[0;1mhelp\x1b[0;2m for commands; the TUI starts now (press q to leave it).\x1b[0m\r\n`);
  // /data as it was stored in this browser, before anything looks at it.
  await restoreData();
  await explorer.refresh();
  recogniser.scan();
  if (!dock.has("welcome")) dock.reopen("terminal");
  if (params.get("start") === "shell") shell.showPrompt();
  else shell.execute("qsmxt tui");
}

/** Stops every QSMxT this page runs (the TUI, the terminal's command, jobs), for a folder switch. */
async function stopEverything(): Promise<void> {
  if (shell.busy) shell.stop();
  for (const j of jobs.active) dock.close(j.id);
  for (const id of dock.ids()) if (id.startsWith("shell:")) dock.close(id);
  const until = performance.now() + 5000;
  while (performance.now() < until && (shell.busy || jobs.active.length)) await new Promise((r) => setTimeout(r, 150));
  await new Promise((r) => setTimeout(r, 600));
}

/** With `qsmxt web`: connected to it, its files as /data, then as ever. */
async function startNative(link: NativeLink): Promise<void> {
  const h = link.hello;
  setRealRoot(h.root);
  const where = `${h.host} · native`;
  terminal.writeln(`\x1b[1;38;5;141mQSMxT\x1b[0m on ${h.host} \x1b[2m(native, ${h.cpus} CPUs${h.memory_bytes ? `, ${gb(h.memory_bytes)}` : ""}; /data is ${h.root})\x1b[0m`);
  setStatus("Connecting…", "busy");
  link.onState = (up) => {
    if (up) setStatus(where, "native");
    else {
      setStatus(`Connection to ${h.host} lost · reconnecting…`, "failed");
      const runs = jobs.active.filter((j) => /^QSM run/.test(j.title)).length;
      toast(runs
        ? `The connection to qsmxt web on ${h.host} was lost: reconnecting. ${runs} run${runs === 1 ? "" : "s"} keep${runs === 1 ? "s" : ""} going after the server stops, and show here again when it is back.`
        : `The connection to qsmxt web on ${h.host} was lost: reconnecting.`, "error");
    }
  };
  // Runs going on there that this page did not start (a reload, or the server restarted).
  const adopted = new Set<number>();
  link.onJobs = (found) => {
    for (const j of found) {
      if (adopted.has(j.proc)) continue;
      adopted.add(j.proc);
      jobs.adopt(j.args, j.proc, j.events, j.log);
    }
  };
  await link.connect();
  void link.findJobs();
  // Not WebAssembly: no module to compile (the page's "loaded" checks see one).
  module = {} as WebAssembly.Module;
  moduleSettled(module);
  setStatus(where, "native");
  status.title = `QSMxT runs on ${h.host}, natively; /data is ${h.root} there`;
  // What only the in-browser files have: their storage, its footer, linked folders.
  $(".subtitle").textContent = `on ${h.host}`;
  const filesHeading = $("#explorer h2");
  filesHeading.title = `The folder qsmxt web serves on ${h.host} (QSMxT sees it as /data)`;
  const filesPath = filesHeading.querySelector<HTMLElement>(".muted");
  const short = h.home && (h.root === h.home || h.root.startsWith(`${h.home}/`)) ? `~${h.root.slice(h.home.length)}` : h.root;
  link.onRoot = () => {
    toast(`Opening the new folder…`, "info");
    setTimeout(() => location.reload(), 300);
  };
  if (filesPath && h.browse) {
    // The path opens the folder picker (qsmxt web --browse).
    filesPath.classList.add("files-root-pick");
    filesPath.setAttribute("role", "button");
    filesPath.tabIndex = 0;
    const pick = () => pickFolder(link, stopEverything, (t, k) => toast(t, k ?? "info"));
    filesPath.addEventListener("click", pick);
    filesPath.addEventListener("keydown", (e) => { if (e.key === "Enter") pick(); });
  }
  if (filesPath) {
    // Cut from the start (the end names the folder), the whole path on hover.
    filesPath.classList.add("files-root");
    filesPath.replaceChildren(Object.assign(document.createElement("bdi"), { textContent: short }));
    filesPath.title = h.browse ? `${h.root}\nClick: open another folder` : h.root;
  }
  $("#store-note").textContent = `Files are in ${short} on ${h.host}.`;
  $<HTMLButtonElement>("#store-clear").hidden = true;
  void showStoreUse();
  await link.attach(vfs);
  terminal.writeln("\x1b[2mType \x1b[0;1mhelp\x1b[0;2m for commands; the TUI starts now (press q to leave it).\x1b[0m\r\n");
  await explorer.refresh();
  recogniser.scan();
  if (!dock.has("welcome")) dock.reopen("terminal");
  if (params.get("start") === "shell") shell.showPrompt();
  else shell.execute("qsmxt tui");
}

// A long run keeps going: the screen stays awake while something runs, leaving the page asks
// first, and the tab's title says how far it has got ("▶ 2/3 · 45% · QSMxT", "✓ Done", "✗ Failed").
const BASE_TITLE = document.title;
let wakeLock: { release(): Promise<void> } | undefined;
let wantAwake = false;
async function keepAwake(on: boolean): Promise<void> {
  wantAwake = on;
  const wake = (navigator as unknown as { wakeLock?: { request(type: "screen"): Promise<{ release(): Promise<void>; addEventListener(t: string, f: () => void): void }> } }).wakeLock;
  if (on && !wakeLock && wake && document.visibilityState === "visible") {
    try {
      const lock = await wake.request("screen");
      wakeLock = lock;
      lock.addEventListener("release", () => { if (wakeLock === lock) wakeLock = undefined; });
    } catch {
      // Not allowed now (a hidden tab, a battery saver): asked again when the tab shows.
    }
  } else if (!on && wakeLock) {
    const lock = wakeLock;
    wakeLock = undefined;
    await lock.release().catch(() => {});
  }
}
// A hidden tab loses its wake lock: it is asked for again when the tab shows.
document.addEventListener("visibilitychange", () => { if (wantAwake) void keepAwake(true); });

/** Whether a command (or a run) is going now: the main terminal's (not the idle TUI's) or a job's. */
function somethingRuns(): boolean {
  return jobs.busy || (shell.busy && !shell.tuiRunning);
}

window.addEventListener("beforeunload", (event) => {
  if (!somethingRuns()) return;
  // The browser shows its own "leave the page?" (no text of ours): only while something runs.
  event.preventDefault();
  event.returnValue = "";
});

let lastTitleState = "";
function showProgressInTitle(): void {
  const running = somethingRuns();
  void keepAwake(running);
  const s = lastRun && liveState(lastRun.run);
  let title = BASE_TITLE;
  if (s && !s.saved && !s.finished && running) {
    // Runs done, and the running run's steps against a run's usual number (the first one done's).
    const finishedRuns = s.runs.filter((r) => s.done?.[r]).length;
    const perRun = Math.max(9, ...s.runs.filter((r) => s.done?.[r]).map((r) => s.steps.filter((x) => x.run === r).length));
    const current = s.runs.find((r) => !s.done?.[r]) ?? s.runs[s.runs.length - 1];
    const stepsDone = s.steps.filter((x) => x.run === current && x.seconds !== undefined).length;
    const fraction = (finishedRuns + Math.min(1, stepsDone / perRun)) / Math.max(1, s.runs.length);
    title = `▶ ${s.runs.length > 1 ? `${Math.min(s.runs.length, finishedRuns + 1)}/${s.runs.length} · ` : ""}${Math.round(100 * fraction)}% · ${BASE_TITLE}`;
  } else if (s?.finished && !s.saved && lastTitleState.startsWith("▶")) {
    title = `${s.finished.ok ? "✓ Done" : s.finished.stopped ? "■ Stopped" : "✗ Failed"} · ${BASE_TITLE}`;
  } else if (running) title = `▶ ${BASE_TITLE}`;
  else if (/^[✓✗■]/.test(lastTitleState)) title = lastTitleState;
  lastTitleState = title;
  if (document.title !== title) document.title = title;
}
setInterval(showProgressInTitle, 1500);
// The finished mark stays until the tab is come back to (focused again), then goes.
window.addEventListener("focus", () => setTimeout(() => {
  if (/^[✓✗■]/.test(lastTitleState)) {
    lastTitleState = BASE_TITLE;
    document.title = BASE_TITLE;
  }
}, 4000));

// For automated tests: the file system and the shell.
Object.assign(window as unknown as Record<string, unknown>, { qsmxt: { results: () => lastResults?.deref(), store, vfs, shell, terminal, openFile, dock, openPanel, designMask, maskPreview: () => maskPreview, VfsError, recogniser, guide, command, quiet, run: () => lastRun && liveState(lastRun.run), app, jobs, tui, tuiState: () => tuiState, sendTui, showWelcome, explorer, buildBids: openBidsBuilder, bidsWizard: () => bidsWizard, linked, exportSettings, importSettingsFile, native: nativeLink } });

// Set up: the app shows (qsmxt.html hides it until now, so no unstyled frame is painted).
document.body.classList.add("ready");
if (welcomeOnStart()) showWelcome();
void start();
