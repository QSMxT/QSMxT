/**
 * QSMxT in the browser (qsmxt.html): the qsmxt CLI and TUI, compiled to WebAssembly (WASI with
 * threads), in an xterm.js terminal, with the files at /data in an explorer and NiiVue tabs, all
 * in a docking layout (dock.ts).
 *
 * This module puts the page together: its parts are in wiring/, each made from what it needs of
 * the page (wiring/page.ts), in the order they were always set up.
 */
import { toast } from "../app/ui.ts";
import { readBack, type Backend } from "../backend/backend.ts";
import { nativeBackend } from "../backend/native.ts";
import { wasiBackend } from "../backend/wasi.ts";
import { liveState } from "../model/reducer.ts";
import { fromPage } from "../protocol/index.ts";
import { datasetState as resultsState, folderState } from "../model/results.ts";
import { AppStore } from "../store/app.ts";
import { blobUrl } from "../app/viewers.ts";
import { DatasetsView } from "./datasets.ts";
import { createDicompare } from "./dicompare/index.ts";
import { Dock, type PanelHandle, type PanelSpec } from "./dock.ts";
import { Guide } from "./guide.ts";
import { Jobs } from "./jobs.ts";
import { linkingSupported } from "./linked.ts";
import { NativeLink, probeNative } from "./native.ts";
import { type PipelinesHost } from "./pipelines.ts";
import { openRunModal, type RunModalHost } from "./runmodal.ts";
import { PipelinesPanel } from "./pipelinespanel.ts";
import { Recogniser } from "./recognise.ts";
import { Shell } from "./shell.ts";
import { Splash } from "./splash.ts";
import type { TuiMessage } from "./tuilink.ts";
import { Vfs, VfsError } from "./vfs.ts";
import { Welcome, welcomeOnStart } from "./welcome.ts";
import { neurodeskHosted } from "./neurodesk.ts";
import { createActivity, createSidebar, createSideTabs, createStatus, createTitle } from "./wiring/chrome.ts";
import { conversions } from "./wiring/convert.ts";
import { createDatasetViews } from "./wiring/datasets.ts";
import { createDelete } from "./wiring/delete.ts";
import { createFiles } from "./wiring/files.ts";
import { createCommands } from "./wiring/jobs.ts";
import { createMask } from "./wiring/mask.ts";
import { $, dataPath, errorText, type Page } from "./wiring/page.ts";
import { createQuiet } from "./wiring/quiet.ts";
import { createRuns } from "./wiring/runs.ts";
import { createStartup } from "./wiring/startup.ts";
import { createStorage } from "./wiring/storage.ts";
import { createTerminal } from "./wiring/terminal.ts";
import { createPhone } from "./wiring/phone.ts";
import { longPressMenus } from "../app/longpress.ts";
import { createTasks } from "./wiring/tasks.ts";
import { createTui } from "./wiring/tui.ts";

const params = new URLSearchParams(location.search);
// Served by `qsmxt web` (native.ts): QSMxT runs on the server, natively, on its files.
const nativeHello = params.get("backend") === "wasm" ? undefined : await probeNative();
const nativeLink = nativeHello ? new NativeLink(nativeHello) : undefined;
const statusLine = createStatus();

// The file system: /data is the workspace, /tmp and the caches are QSMxT's own.
const vfs = new Vfs();
vfs.mkdirp("/data");
vfs.mkdirp("/tmp");
vfs.mkdirp("/home/qsmxt");
vfs.mkdirp("/cache/models");

/** Where QSMxT runs (backend/): natively on the server, else in this browser. */
const backend: Backend = nativeLink && nativeHello ? nativeBackend(nativeLink, nativeHello) : wasiBackend(vfs, () => startup.module, () => checks.host, () => checks.environment(), () => startup.moduleReady);
const downloadsOff = !backend.canDownload;
const uploadsOff = !backend.canUpload;
if (downloadsOff) document.body.classList.add("no-download");
if (uploadsOff) document.body.classList.add("no-upload");

// The dock: every content area (files, a run, metadata, the terminal) is a panel with a tab.

const dock = new Dock($("#dock"));

/** What the page's parts (wiring/) reach of each other: read when used. */
const page: Page = {
  params, nativeLink, vfs, backend, downloadsOff, uploadsOff, dock,
  status: statusLine,
  get app() { return app; },
  get module() { return startup.module; },
  get moduleReady() { return startup.moduleReady; },
  get terminal() { return xterm.terminal; },
  get terminalElement() { return xterm.element; },
  linkPaths: (term, cwd) => xterm.linkPaths(term, cwd),
  get files() { return files; },
  get views() { return views; },
  get checks() { return checks; },
  get mask() { return mask; },
  get runs() { return runs; },
  get tui() { return tui; },
  get tasks() { return tasks; },
  get commands() { return commands; },
  get deleting() { return deleting; },
  get storage() { return storage; },
  get title() { return title; },
  get qsmxtSays() { return qsmxtSays; },
  get recogniser() { return recogniser; },
  get jobs() { return jobs; },
  get guide() { return guide; },
  get shell() { return shell; },
  get datasets() { return datasets; },
  get pipelinesHost() { return pipelinesHost; },
  get pipelinesPanel() { return pipelinesPanel; },
  get welcome() { return welcome; },
  get activity() { return activity; },
  get dicompare() { return dicompare; },
  openPanel: (spec) => openPanel(spec),
  datasetsSoon: () => datasetsSoon(),
  showWelcome: (activate) => showWelcome(activate),
  sideTab: (which) => sideTab(which),
};

dock.onActive((id) => {
  if (id !== undefined) files.explorer.highlight(dataPath(id));
});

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
      return { state: resultsState(list, details, bids, views.inputsOf(bids)), list };
    },
    async folder(deriv, bids) {
      const detail = await backend.call("results.get", { folder: fromPage(deriv), runs: null });
      return folderState(detail, bids);
    },
    list: (bids) => backend.call("results.list", { dataset: fromPage(bids) }),
  },
);

// The Dataset tabs, the run views' host, the BIDS builder (wiring/datasets.ts).
const views = createDatasetViews(page);

/** Opens a panel of another module's (e.g. a tool): see dock.ts for `PanelSpec`. */
function openPanel(spec: PanelSpec): PanelHandle {
  return dock.open(spec);
}

/** The Datasets tab again (set once it exists). */
let datasetsSoon = () => {};
// Explorer, file panels, uploads, the example (wiring/files.ts).
const files = createFiles(page);

// The terminal (wiring/terminal.ts).
const xterm = createTerminal(page);
const terminal = xterm.terminal;

// The file sidebar's size and the Layout menu; on a phone, the sidebar as a drawer and one tab at a
// time; on a touch screen, a long press for a right-click.
const sidebar = createSidebar(page);
createPhone(page, sidebar.layoutItems);
longPressMenus();

// QSMxT itself: loading it, and asking it things out of sight.
const startup = createStartup(page);
const checks = createQuiet(page);

// The Mask preview beside the TUI.
const mask = createMask(page);

/** What QSMxT says of datasets and conversions (dataset.inspect, convert.*). */
const qsmxtSays = conversions(backend.call);
const recogniser = new Recogniser(vfs, qsmxtSays);
recogniser.onUpdate(() => files.refreshSoon(50));
// A dataset checked again (its runs known now, or changed): its open tab's model follows.
recogniser.onUpdate(() => {
  for (const bids of views.openDatasets.keys()) if (dock.has(AppStore.datasetKey(bids))) views.refreshIfChanged(bids);
});

// Runs, from their events (wiring/runs.ts).
const runs = createRuns(page);

// Job tabs and extra shells (jobs.ts): the page's commands never take over the main terminal.
const jobs = new Jobs({
  dock, vfs, start: runs.startProcess, follower: runs.runFollower, exited: runs.afterExit,
  adopt: backend.adopt,
  decorate: (term, cwd) => xterm.linkPaths(term, cwd), open: (path) => files.openFile(path), example: () => files.fetchExample(),
  startShell: backend.loginShell,
  // A command on a dataset: its log in the Dataset tab's Log tab (no dock tab).
  showLog: (bids, id) => views.showLog(bids, id),
  datasetFor: (path) => views.datasetFor(path),
  rehomed: (bids, id, title) => toast(`${title}: done. Its log is in ${bids.replace(/^\/data\/?/, "")}'s Dataset tab.`, "info", { label: "Open dataset", run: () => views.showLog(bids, id) }),
  save: (text, name) => {
    const link = document.createElement("a");
    link.href = blobUrl(new TextEncoder().encode(text), "text/plain");
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  },
});
dock.newTerminal = (group) => jobs.newShell({ referenceGroup: group, direction: "within" });

// The running TUI (tuilink.ts), and the page's commands.
const tui = createTui(page);
// TUI tasks in tabs of their own: New pipeline…, Edit, Create BIDS dataset… (wiring/tasks.ts).
const tasks = createTasks(page);
const commands = createCommands(page);

const guide = new Guide({
  vfs, recogniser, command: commands.command, openFile: (path, mode) => files.openFile(path, mode), overlay: (path) => void files.overlay(path),
  metadata: files.showMetadata, download: files.downloadZip,
  showRun: () => { const lastRun = runs.lastRun; if (lastRun && dock.has(lastRun.key)) dock.focus(lastRun.key); },
  buildBids: (files, target) => tasks.convert("nifti", files, target),
  // The Convert task in a tab of its own; from DICOM, the dicompare report offered first (dicompare/).
  createBids: (from, inputs, target) => from === "dicom" ? void dicompare.createBids(inputs, target, () => tasks.convert(from, inputs, target)) : tasks.convert(from, inputs, target),
  viewResults: (deriv) => views.viewResults(deriv),
  tui: tui.tui,
  runPipeline: (bids, slug) => pipelinesHost.run({ bids, ...(slug ? { sets: [slug] } : {}) }),
  deleteData: (path) => void deleting.deleteData(path),
  rerun: (state, runs) => views.rerunRuns(state, runs),
  viewDataset: (bids, run) => views.viewDataset(bids, run),
  viewProblems: (bids) => views.viewProblems(bids),
});

// dicompare reports for DICOM → BIDS conversions (dicompare/).
const dicompare = createDicompare(page);

// Deleting data (wiring/delete.ts).
const deleting = createDelete(page);

// The sidebar's tabs: Files (the explorer) and Datasets (datasets.ts), kept for the session.
/** What the saved pipelines' section and the Run modal need (pipelines.ts). */
const pipelinesHost: PipelinesHost = {
  vfs, quiet: checks.quiet, call: backend.call,
  command: (line) => void commands.command(line),
  note: (text, kind = "info") => toast(text, kind),
  tui: (message) => tui.tuiOn(message as TuiMessage),
  newPipeline: (bids) => tasks.newPipeline(bids),
  editPipeline: (arg, name, bids) => tasks.editPipeline(arg, name, bids),
  saveTuiSettings: tui.saveTuiSettings,
  readBack: (path) => readBack(backend, vfs, path),
  download: (bytes, name) => {
    const link = document.createElement("a");
    link.href = blobUrl(bytes, "application/toml");
    link.download = name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  },
  changed: () => datasetsSoon(),
  run: (target) => openRunModal(runModalHost, target),
};
/** What the Run modal needs (runmodal.ts). */
const runModalHost: RunModalHost = {
  call: backend.call,
  command: (line) => commands.command(line),
  newPipeline: (bids) => tasks.newPipeline(bids),
  // A server from before compose.offers does not list it: no building blocks.
  ...(nativeLink?.server && !nativeLink.server.capabilities.includes("compose.offers") ? {}
    : { offers: (bids: string, sets: string[], runs: string[] = []) => backend.call("compose.offers", { dataset: fromPage(bids), sets, runs }) }),
  report: (bids) => { const f = recogniser.found.get(bids); return f?.kind === "bids" ? f.report : undefined; },
  datasets: () => [...recogniser.found.values()].filter((f) => f.kind === "bids" && f.status === "done").map((f) => f.path).sort(),
};
const datasets = new DatasetsView({
  results: (bids) => app.listOf(bids),
  vfs, recogniser, guide, pipelines: pipelinesHost, tuiRunning: () => shell.tuiRunning,
  viewResults: (deriv, run) => views.viewResults(deriv, run),
  openFile: (path) => files.openFile(path),
  command: (line) => void commands.command(line),
  tui: tui.tui,
  viewDataset: (bids, run) => views.viewDataset(bids, run),
  deleteRunResults: (deriv, run) => void deleting.deleteRunResults(deriv, run),
});
$("#datasets-pane").append(datasets.element);
// The Pipelines tab (pipelinespanel.ts).
const pipelinesPanel = new PipelinesPanel({ ...pipelinesHost, found: () => [...recogniser.found.values()], tuiState: () => tui.state, showDetails: views.showPipeline });
$("#pipelines-pane").append(pipelinesPanel.element);
datasetsSoon = () => { datasets.soon(); pipelinesPanel.render(); };
const sideTab = createSideTabs(page);

const shell = new Shell(terminal, vfs, {
  run(args, cwd) {
    const follower = runs.runFollower();
    const process = runs.startProcess(args, cwd, (_fd, data) => terminal.write(data), () => [terminal.cols, terminal.rows], (json) => follower.event(json));
    const activity = commands.writing(args);
    void process.exited.then(() => {
      activity?.done();
      follower.ended(false);
      runs.afterExit(process, follower.emitted);
    });
    return process;
  },
  open: (path) => files.openFile(path),
  example: files.fetchExample,
  busy(running) {
    stopButton.disabled = !running;
    // The TUI button stays on while the TUI runs, to bring it back to the keyboard.
    tuiButton.disabled = running && !shell.tuiRunning;
    activity.update();
    if (!running) tui.showTuiState(undefined);
    if (!running && dock.api.getPanel("terminal")?.api.isVisible) terminal.focus();
  },
});

const stopButton = $<HTMLButtonElement>("#stop");
const tuiButton = $<HTMLButtonElement>("#tui");
stopButton.addEventListener("click", () => shell.stop());
tuiButton.addEventListener("click", () => tui.openTui());

// The Welcome tab (welcome.ts): first on each load, unless turned off; the Layout menu reopens it.
// With every tab closed, the Welcome tab comes back.
dock.api.onDidRemovePanel(() => queueMicrotask(() => { if (!dock.api.totalPanels) showWelcome(); }));

const welcome = new Welcome({
  results: (bids) => app.listOf(bids),
  example: () => $<HTMLButtonElement>("#example").click(),
  uploadFiles: () => files.uploadInput.click(),
  uploadFolder: () => files.folderInput.click(),
  linkFolder: linkingSupported() && !backend.filesOnServer ? () => void storage.linkFolder() : undefined,
  vfs,
  processing: () => new Set(app.going().map((i) => i.run.bidsDir)),
  intro: backend.kind === "native" ? `QSMxT runs on ${backend.host}, natively. Your files are in ${backend.root} there: what you upload is copied there, and runs write there.` : undefined,
  openTui: tui.openTui,
  openShell: tui.openShell,
  found: () => [...recogniser.found.values()].sort((a, b) => b.changed - a.changed),
  card: (found) => guide.card(found),
  pending: () => recogniser.pending,
});
recogniser.onUpdate(() => welcome.refresh());
// A conversion that made a dataset QSMxT has now recognised: its log moves into that dataset's tab.
recogniser.onUpdate(() => jobs.rehomeAll());

// The header's activity indicator (activity.ts): every task going now, from the live state.
const activity = createActivity(page);
recogniser.onUpdate(() => activity.update());
jobs.onChange(() => activity.update());
recogniser.onUpdate(() => mask.preview?.datasetsChanged());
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

// /data kept in the browser, and folders linked from this computer (wiring/storage.ts).
const storage = createStorage(page);

// The tab's title and the wake lock while something runs.
const title = createTitle(page);

// For automated tests: the file system and the shell.
Object.assign(window as unknown as Record<string, unknown>, { qsmxt: { results: () => views.lastResults?.deref(), store: storage.store, vfs, shell, terminal, openFile: files.openFile, dock, openPanel, designMask: mask.designMask, maskPreview: () => mask.preview, VfsError, recogniser, guide, command: commands.command, quiet: checks.quiet, run: () => runs.lastRun && liveState(runs.lastRun.run), app, backend, jobs, tui: tui.tui, tuiState: () => tui.state, sendTui: tui.sendTui, showWelcome, explorer: files.explorer, buildBids: views.openBidsBuilder, bidsWizard: () => views.bidsWizard, linked: storage.linked, exportSettings: tui.exportSettings, importSettingsFile: tui.importSettingsFile, native: nativeLink, tasks } });

// QSMbly's splash (splash.ts): the front door of the in-browser page only, never with `qsmxt web`
// (no native back end answered api/hello, or ?backend=wasm). The header's logo brings it back.
// A site with its own front door names it (`<meta name="qsmxt-home" content="../">`, qsmbly's
// landing page): no splash here then, and the logo goes there.
// "#example" opens the app and fetches the example data (a front door's "Try the example data").
// In a Neurodesk catalogue (neurodesk.ts) its bar carries the branding: no splash, no logo here.
const hosted = neurodeskHosted();
if (hosted) document.body.classList.add("neurodesk");
if (!nativeLink && hosted) {
  if (location.hash === "#example") {
    history.replaceState(null, "", `${location.pathname}${location.search}#app`);
    $<HTMLButtonElement>("#example").click();
  }
} else if (!nativeLink) {
  const exampleWanted = location.hash === "#example";
  if (exampleWanted) history.replaceState(null, "", `${location.pathname}${location.search}#app`);
  const example = () => $<HTMLButtonElement>("#example").click();
  const home = document.querySelector<HTMLMetaElement>('meta[name="qsmxt-home"]')?.content;
  const splash = home ? undefined : new Splash({ example });
  const back = () => { if (splash) splash.show(); else location.href = home!; };
  document.body.classList.add("has-splash");
  const logo = $("header h1");
  logo.title = "QSMbly: back to the start page";
  logo.tabIndex = 0;
  logo.setAttribute("role", "link");
  logo.addEventListener("click", back);
  logo.addEventListener("keydown", (e) => { if (e.key === "Enter") back(); });
  if (exampleWanted) example();
}

// Set up: the app shows (qsmxt.html hides it until now, so no unstyled frame is painted).
document.body.classList.add("ready");
if (welcomeOnStart()) showWelcome();
startup.start().catch((error) => startup.failed("QSMxT could not start", `QSMxT could not start: ${errorText(error)}`));
