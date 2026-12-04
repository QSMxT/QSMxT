/**
 * The TUI and the page: what it has chosen (shown in the terminal's header), its events, messages
 * to it, starting it on a dataset, its NIfTI conversion's images, and its settings as a file.
 */
import { toast } from "../../app/ui.ts";
import { blobUrl } from "../../app/viewers.ts";
import { quote } from "../guide.ts";
import { saveTuiAsPipeline } from "../pipelines.ts";
import { niftiOf } from "../recognise.ts";
import { lineOf } from "../split.ts";
import { tokens } from "../termstyle.ts";
import { chooseIn, type TuiMask, type TuiMessage, type TuiState } from "../tuilink.ts";
import { TuiPreviewView, type TuiPreview } from "../tuipreview.ts";
import { $, button, type Page } from "./page.ts";

export type TuiWiring = ReturnType<typeof createTui>;

export function createTui(page: Page) {
  const { vfs, dock, backend } = page;
  // Messages for a TUI that is starting: sent with the page's hello once it says what it has chosen.
  let pendingTui: TuiMessage | undefined;
  let tuiLinked = false;

  /** The TUI with `message` (a section to open): the running one, or a new one started with it. */
  function tuiOn(message: TuiMessage): void {
    // A new pipeline gets the TUI as a tab of its own in the main area (not split off beside it).
    if ((message as Record<string, unknown>).new_pipeline === true) dock.reopenAsTab("terminal");
    else dock.reopen("terminal");
    if (page.shell.sendToTui(message)) {
      page.terminal.focus();
      return;
    }
    if (page.shell.busy) return toast("The TUI cannot start while a command runs in the terminal.", "info");
    pendingTui = message;
    page.shell.execute("qsmxt tui");
  }

  // The running TUI (tuilink.ts): what it has chosen, shown in the terminal's header.
  let tuiState: TuiState | undefined;
  const tuiStateElement = $("#tui-state");
  function showTuiState(state: TuiState | undefined): void {
    // The Pipelines tab shows the TUI's draft and the pipeline it has open.
    const pipelinesChanged = JSON.stringify([state?.draft, state?.pipeline_open]) !== JSON.stringify([tuiState?.draft, tuiState?.pipeline_open]);
    tuiState = state;
    if (pipelinesChanged) setTimeout(() => page.pipelinesPanel.render(), 0);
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
      if (Object.keys(hello).length) page.shell.sendToTui(hello);
      // A conversion asked for from the files: the keyboard is the TUI's.
      if (pending?.convert) setTimeout(() => page.terminal.focus(), 100);
    } else if (!state && tuiLinked) {
      tuiLinked = false;
      delete page.terminalElement.dataset.cursor;
      page.mask.tuiGone();
    }
    tuiStateElement.hidden = !state;
    if (state) {
      const dir = state.input_mode === "bids" ? (state.bids_dir ? state.bids_dir.replace(/^\/data\//, "") : "no BIDS directory yet") : `${state.input_mode} input`;
      tuiStateElement.textContent = `TUI: ${dir} · ${state.tab}`;
      tuiStateElement.title = `The TUI has: input ${state.input_mode}, BIDS directory ${state.bids_dir || "(none)"}, output ${state.output_dir || "(beside it)"}${state.config_file ? `, config ${state.config_file}` : ""}`;
    }
    page.guide.tuiChanged(state);
  }
  function followTui(json: string): void {
    let event: { event?: string };
    try {
      event = JSON.parse(json);
    } catch {
      return;
    }
    if (event.event === "tui_state") showTuiState(event as TuiState);
    else if (event.event === "tui_mask") page.mask.followTuiMask(event as TuiMask);
    else if (event.event === "tui_preview") showTuiPreview(event as TuiPreview);
    else if (event.event === "tui_pipelines") page.datasetsSoon();
    else if (event.event === "tui_cursor") page.terminalElement.dataset.cursor = (event as { cursor?: string }).cursor ?? "default";
    else if (event.event === "tui_run_started") {
      showTuiState(undefined);
      // Handed over: the page runs it, the TUI has left.
      const started = event as { in_page?: boolean; args?: string[] };
      if (started.in_page && started.args?.length) {
        const args = started.args[0] === "qsmxt" ? started.args.slice(1) : started.args;
        void page.commands.command(lineOf(args));
      }
    }
  }

  /** Hands the running TUI `message` and shows it; false when the TUI is not running. */
  function sendTui(message: TuiMessage): boolean {
    if (!page.shell.sendToTui(message)) return false;
    dock.reopen("terminal");
    return true;
  }

  /** Settings for `dir` in the TUI: the running one takes them at once, else a new one starts on it. */
  function tui(dir: string): void {
    if (sendTui(chooseIn(dir))) return;
    const line = `qsmxt tui ${quote(dir)}`;
    if (!page.module) return toast("QSMxT is still loading.", "info");
    // The main terminal starts it; while that is busy with something else, a new shell tab does.
    if (page.shell.busy) return page.jobs.newShell(undefined, line);
    dock.reopen("terminal");
    page.shell.execute(line);
  }

  /**
   * Creating a BIDS dataset happens in the TUI: its NIfTI or DICOM mode with these inputs and the
   * output, scanned at once. A TUI that cannot take it (an older qsmxt.wasm) gets the BIDS builder
   * for NIfTI, and the one-step conversion for DICOM.
   */
  function createBids(from: "nifti" | "dicom", inputs: string[], target: string): void {
    const can = tuiState?.capabilities;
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
    dock.reopen("terminal");
    if (!page.shell.busy && page.module) page.shell.execute("qsmxt tui");
  }

  /** The command line: the main terminal's prompt, or a new shell tab while it is busy. */
  function openShell(): void {
    // qsmxt web --shell full: a real shell; --shell none: none.
    if (backend.shell === "full") return page.jobs.newShell();
    if (backend.shell === "none") return toast(backend.refusal("shell"), "info");
    if (page.shell.busy) return page.jobs.newShell();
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
    const starting = !page.shell.tuiRunning;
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
    /** What the running TUI has chosen (none when it is not running). */
    get state(): TuiState | undefined { return tuiState; },
    /** Messages for a TUI that is starting. */
    get pending(): TuiMessage | undefined { return pendingTui; },
    set pending(message: TuiMessage | undefined) { pendingTui = message; },
  };
}
