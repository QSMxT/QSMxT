/**
 * The TUI and the page: what it has chosen (shown in the terminal's header), its events, messages
 * to it, starting it on a dataset, its NIfTI conversion's images, and its settings as a file.
 */
import { toast } from "../../app/ui.ts";
import { readBack } from "../../backend/backend.ts";
import { blobUrl } from "../../app/viewers.ts";
import { quote } from "../guide.ts";
import { saveTuiAsPipeline } from "../pipelines.ts";
import { niftiOf } from "../recognise.ts";
import { lineOf } from "../split.ts";
import { chooseIn, type TuiMessage, type TuiState } from "../tuilink.ts";
import { TuiLink } from "../tuisession.ts";
import { DatasetTui } from "../datasettui.ts";
import type { ExtraView } from "../views/dataset/extras.ts";
import type { RunView } from "../views/dataset/view.ts";
import { TuiPreviewView, type TuiPreview } from "../tuipreview.ts";
import { $, button, type Page } from "./page.ts";

export type TuiWiring = ReturnType<typeof createTui>;

export function createTui(page: Page) {
  const { vfs, dock, backend } = page;

  // The main terminal's TUI (tuilink.ts, tuisession.ts): what it has chosen, shown in the terminal's header.
  const tuiStateElement = $("#tui-state");
  const main = new TuiLink({
    send: (message) => page.shell.sendToTui(message),
    state: (state, before) => {
      // The Pipelines tab shows the TUI's draft and the pipeline it has open.
      if (JSON.stringify([state?.draft, state?.pipeline_open]) !== JSON.stringify([before?.draft, before?.pipeline_open])) setTimeout(() => page.pipelinesPanel.render(), 0);
      tuiStateElement.hidden = !state;
      if (state) {
        const dir = state.input_mode === "bids" ? (state.bids_dir ? state.bids_dir.replace(/^\/data\//, "") : "no BIDS directory yet") : `${state.input_mode} input`;
        tuiStateElement.textContent = `TUI: ${dir} · ${state.tab}`;
        tuiStateElement.title = `The TUI has: input ${state.input_mode}, BIDS directory ${state.bids_dir || "(none)"}, output ${state.output_dir || "(beside it)"}${state.config_file ? `, config ${state.config_file}` : ""}`;
      }
      page.guide.tuiChanged(state);
    },
    // A conversion asked for from the files: the keyboard is the TUI's.
    linked: (pending) => { if (pending?.convert) setTimeout(() => page.terminal.focus(), 100); },
    gone: () => {
      delete page.terminalElement.dataset.cursor;
      page.mask.tuiGone();
    },
    mask: (event) => page.mask.followTuiMask(event),
    preview: (event) => showTuiPreview(event),
    pipelines: () => page.datasetsSoon(),
    cursor: (cursor) => { page.terminalElement.dataset.cursor = cursor; },
    handedOver: (args) => void page.commands.command(lineOf(args)),
  });

  // The main terminal, when these open it, is a tab where the button was (beside the Welcome tab),
  // not a split below the main area.

  /**
   * The TUI with `message` (a section to open): a dataset's (`set.bids_dir` one QSMxT has checked)
   * its own TUI in its Dataset tab; else the main terminal's, running or started with it.
   */
  function tuiOn(message: TuiMessage): void {
    const bids = message.set?.bids_dir ? datasetTuiFor(message.set.bids_dir) : undefined;
    if (bids) return onDataset(bids, message);
    dock.reopenHere("terminal");
    if (page.shell.sendToTui(message)) {
      page.terminal.focus();
      return;
    }
    if (page.shell.busy) return toast("The TUI cannot start while a command runs in the terminal.", "info");
    main.pending = message;
    page.shell.execute("qsmxt tui");
  }

  /** What the main TUI says it has chosen (undefined: it has gone). */
  function showTuiState(state: TuiState | undefined): void {
    main.setState(state);
  }

  /** One of the main TUI's events. */
  function followTui(json: string): void {
    main.follow(json);
  }

  /** Hands the main TUI `message` and shows it; false when it is not running. */
  function sendTui(message: TuiMessage): boolean {
    if (!page.shell.sendToTui(message)) return false;
    dock.reopenHere("terminal");
    return true;
  }

  /**
   * Settings for `dir` in a TUI: a dataset's own TUI in its Dataset tab (its TUI view); another
   * folder in the main terminal's, the running one taking them at once, else a new one started on it.
   */
  function tui(dir: string): void {
    const bids = datasetTuiFor(dir);
    if (bids) return onDataset(bids, chooseIn(bids));
    if (sendTui(chooseIn(dir))) return;
    const line = `qsmxt tui ${quote(dir)}`;
    if (!page.module) return toast("QSMxT is still loading.", "info");
    // The main terminal starts it; while that is busy with something else, a new shell tab does.
    if (page.shell.busy) return page.jobs.newShell(undefined, line);
    dock.reopenHere("terminal");
    page.shell.execute(line);
  }

  // Each dataset's own TUI (datasettui.ts), shown in its Dataset tab's TUI view.
  const datasetTuis = new Map<string, DatasetTui>();
  const STORE_KEY = "qsmxt-dataset-tuis";

  /** The dataset `path` is, when it gets a TUI of its own (one QSMxT has checked, with runs). */
  function datasetTuiFor(path: string): string | undefined {
    const bids = page.views.viewableDataset(path.replace(/\/+$/, ""));
    return bids === path.replace(/\/+$/, "") ? bids : undefined;
  }

  /** The TUIs to find again after a reload (natively): each dataset's process. */
  function remember(): void {
    const list = [...datasetTuis.values()].filter((t) => t.running && t.proc !== undefined).map((t) => ({ bids: t.bids, proc: t.proc }));
    try {
      sessionStorage.setItem(STORE_KEY, JSON.stringify(list));
    } catch {}
  }

  /** The dataset TUI's view in its Dataset tab (if that is open). */
  function extraOf(t: DatasetTui): ExtraView {
    return {
      label: "TUI", tooltip: `The TUI on ${t.bids.replace(/^\/data\/?/, "")} (its own; ✕ ends it)`, element: t.element,
      shown: () => t.shown(), focus: () => t.focus(), close: () => t.stop(),
    };
  }

  function makeDatasetTui(bids: string, adopt?: number): DatasetTui {
    const t = new DatasetTui({
      start: (args, output, size, event) => page.runs.startProcess(args, "/data", (_fd, data) => output(data), size, event),
      adopt: backend.adopt ? (proc, output, size, event) => backend.adopt!(proc, (_fd, data) => output(data), size, event, true) : undefined,
      decorate: (term) => page.linkPaths(term, () => "/data"),
      link: { pipelines: () => page.datasetsSoon() },
      handedOver: (args) => void page.commands.command(lineOf(args)),
      mask: (tui, event) => page.mask.followDatasetMask(tui, event),
      remember: () => remember(),
      ended: (tui, handedOver) => {
        if (datasetTuis.get(tui.bids) !== tui) return;
        datasetTuis.delete(tui.bids);
        remember();
        const view = page.views.openDatasets.get(tui.bids);
        view?.setExtra("tui", undefined);
        // Its run handed to the page: the Data view follows it.
        if (handedOver && view) view.showTab("images");
        tui.dispose();
        page.activity.update();
      },
    }, bids, adopt);
    datasetTuis.set(bids, t);
    page.activity.update();
    return t;
  }

  /**
   * Dataset `bids`'s own TUI with `message`: started if need be, shown in its Dataset tab's TUI
   * view (the tab opened first), then `then` (the Mask preview beside it).
   */
  function onDataset(bids: string, message?: TuiMessage, then?: (t: DatasetTui) => void): void {
    if (!page.module) return toast("QSMxT is still loading.", "info");
    let t = datasetTuis.get(bids);
    if (!t) {
      t = makeDatasetTui(bids);
      // Its own TUI starts on the dataset: the rest of the message with its hello.
      if (message) t.link.pending = message;
    } else if (message) t.send(message);
    const tui = t;
    page.views.withView(bids, (view) => {
      view.setExtra("tui", extraOf(tui));
      then?.(tui);
    });
  }

  /** The dataset TUI of `bids`, if one runs. */
  function datasetTui(bids: string): DatasetTui | undefined {
    return datasetTuis.get(bids);
  }

  /** A Dataset tab is made: its TUI (one running) in its header, not shown until chosen. */
  function attach(view: RunView): void {
    const t = datasetTuis.get(view.state.bidsDir);
    if (t) view.setExtra("tui", extraOf(t), false);
  }

  /** The dataset TUIs of `path` (a folder deleted) end. */
  function endUnder(path: string): void {
    for (const t of [...datasetTuis.values()]) if (t.bids === path || t.bids.startsWith(`${path}/`)) t.stop();
  }

  /** After a reload (natively): the dataset TUIs this page had, found running on the server, followed again. */
  async function findDatasetTuis(): Promise<void> {
    let saved: { bids: string; proc: number }[] = [];
    try {
      saved = JSON.parse(sessionStorage.getItem(STORE_KEY) ?? "[]");
    } catch {}
    if (!saved.length || !backend.adopt) return;
    const list = await backend.call("process.list").catch(() => undefined);
    for (const { bids, proc } of saved) {
      const info = list?.info?.find((i) => i.proc === proc);
      // The same TUI (a server restarted since numbers its processes again).
      if (!info || info.args[0] !== "tui" || info.args[1]?.replace(/\/+$/, "") !== bids || datasetTuis.has(bids)) continue;
      makeDatasetTui(bids, proc);
      page.views.openDatasets.get(bids)?.setExtra("tui", extraOf(datasetTuis.get(bids)!), false);
    }
    remember();
  }

  /**
   * Creating a BIDS dataset happens in the TUI: its NIfTI or DICOM mode with these inputs and the
   * output, scanned at once. A TUI that cannot take it (an older qsmxt.wasm) gets the BIDS builder
   * for NIfTI, and the one-step conversion for DICOM.
   */
  function createBids(from: "nifti" | "dicom", inputs: string[], target: string): void {
    const can = main.state?.capabilities;
    if (page.shell.tuiRunning && can && !can.includes("convert")) {
      if (from === "nifti") return page.views.openBidsBuilder(inputs.flatMap((p) => /\.nii(\.gz)?$/i.test(p) ? [p] : niftiOf(vfs, p)), target);
      void page.commands.command(["qsmxt", "dicom-convert", quote(inputs[0]), quote(target)].join(" "));
      return;
    }
    tuiOn({ convert: { from, inputs, output: target } });
    // The keyboard goes to the TUI, started or not (after the menu that asked has closed).
    setTimeout(() => page.terminal.focus(), 50);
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
      page.openPanel({ id: TUI_PREVIEW_PANEL, title: "Images", tooltip: "The images the TUI's NIfTI → BIDS conversion has in focus", view: tuiPreview,
        position: other ? { referencePanel: other, direction: "within" } : { referencePanel: "terminal", direction: "right" },
        onClose: () => { tuiPreview = undefined; } });
      // The dock lays the new panel out over a few frames (the terminal's box can be hidden for one,
      // which drops its focus): the keyboard goes back if nothing else took it.
      const back = typing && typing !== document.body ? typing : page.terminal;
      for (const wait of [150, 500, 1200]) setTimeout(() => { if (document.activeElement === document.body) back.focus(); }, wait);
    }
    tuiPreview.show(preview);
  }

  function openTui(): void {
    dock.reopenHere("terminal");
    if (!page.shell.busy && page.module) page.shell.execute("qsmxt tui");
  }

  /** The command line: the main terminal's prompt, or a new shell tab while it is busy. */
  function openShell(): void {
    // qsmxt web --shell full: a real shell; --shell none: none.
    if (backend.shell === "full") return page.jobs.newShell();
    if (backend.shell === "none") return toast(backend.refusal("shell"), "info");
    if (page.shell.busy) return page.jobs.newShell();
    dock.reopenHere("terminal");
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
  /** The TUI's settings written to `path` (the running TUI's, or a TUI started for it), read
   * back; undefined when they were not written. */
  async function saveTuiSettings(path: string): Promise<Uint8Array | undefined> {
    vfs.mkdirp(path.slice(0, path.lastIndexOf("/")));
    const starting = !page.shell.tuiRunning;
    tuiOn({ save_config: path });
    // The TUI takes page messages every pass of its loop (about 0.1 s); starting takes longer.
    for (let i = 0; i < (starting ? 300 : 30); i++) {
      const bytes = await readBack(backend, vfs, path);
      if (bytes) return bytes;
      await new Promise((r) => setTimeout(r, 100));
    }
    return undefined;
  }

  async function exportSettings(): Promise<void> {
    const path = `/tmp/qsmxt-settings/export-${Date.now().toString(36)}.toml`;
    const bytes = await saveTuiSettings(path);
    if (!bytes) return toast("The TUI did not write its settings: is it a version that can?", "info");
    const link = document.createElement("a");
    link.href = blobUrl(bytes, "application/toml");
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
    for (const [label, run] of [["Save as pipeline…", () => void saveTuiAsPipeline(page.pipelinesHost)], ["Import pipeline…", () => page.pipelinesPanel.chooseFile()],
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
  return {
    tuiOn, followTui, sendTui, tui, showTuiState, createBids, openTui, openShell, importSettingsFile, saveTuiSettings, exportSettings,
    datasetTuiFor, onDataset, datasetTui, attach, endUnder, findDatasetTuis,
    /** The dataset TUIs running (the activity indicator). */
    get datasetTuis(): DatasetTui[] { return [...datasetTuis.values()]; },
    /** What the main TUI has chosen (none when it is not running). */
    get state(): TuiState | undefined { return main.state; },
    /** Messages for a main TUI that is starting. */
    get pending(): TuiMessage | undefined { return main.pending; },
    set pending(message: TuiMessage | undefined) { main.pending = message; },
  };
}
