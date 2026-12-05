/**
 * The Mask preview (mask/preview.ts) beside a TUI, following its `tui_mask` events, and the TUI
 * opened on its Masking section to design a mask. The main terminal's TUI has one in a dock panel
 * beside the Terminal; a dataset's own TUI has one beside it in its Dataset tab's TUI view.
 */
import { toast } from "../../app/ui.ts";
import { quote } from "../guide.ts";
import { MaskPreview } from "../mask/preview.ts";
import type { DatasetTui } from "../datasettui.ts";
import type { TuiMask, TuiMessage } from "../tuilink.ts";
import { $, type Page } from "./page.ts";

// The mask is edited in the TUI; the Mask preview panel (mask/preview.ts) is its visual companion,
// following the TUI's `tui_mask` events.
export const MASK_PANEL = "mask-preview";

export type Mask = ReturnType<typeof createMask>;

/** One TUI's Mask preview: where it shows, and the TUI it follows. */
interface Companion {
  preview: MaskPreview | undefined;
  last: TuiMask | undefined;
}

export function createMask(page: Page) {
  const { vfs, dock, backend } = page;
  const main: Companion = { preview: undefined, last: undefined };
  /** Each dataset TUI's (by the TUI). */
  const beside = new WeakMap<DatasetTui, Companion>();

  /** A Mask preview whose messages go to `send` (quietly: they must not take the keyboard from the TUI). */
  function newPreview(send: (message: TuiMessage) => boolean): MaskPreview {
    return new MaskPreview({
      vfs, spawn: page.checks.spawnQuiet, sendTui: send,
      readFresh: backend.readFresh,
      editInTui: (dir) => designMask(dir),
      datasets: () => page.guide.readyDatasets(),
      getExample: () => $<HTMLButtonElement>("#example").click(),
      masks: page.views.customMaskHost(),
    });
  }

  /** Waits for the TUI's answer (`awaiting`), else follows what it last said. */
  function prime(c: Companion, preview: MaskPreview, awaiting: boolean): void {
    if (awaiting) preview.awaitRequest(c.last?.request);
    else if (c.last) preview.follow(c.last);
  }

  /**
   * The Mask preview panel, opened beside the terminal (or in the group files open in) when it is not
   * open. `awaiting`: a preview was just asked of the TUI, so the panel waits for its answer.
   */
  function openMaskPreview(awaiting = false): MaskPreview {
    if (main.preview && dock.has(MASK_PANEL)) {
      if (awaiting) main.preview.awaitRequest(main.last?.request);
      return main.preview;
    }
    const preview = main.preview = newPreview((message) => page.shell.sendToTui(message));
    const position = dock.hasContentGroup() ? undefined : { referencePanel: "terminal", direction: "right" as const };
    page.openPanel({
      id: MASK_PANEL, title: "Mask preview", tooltip: "Mask preview: the TUI's mask settings, shown as you edit them", view: preview, position,
      onClose: () => { if (main.preview === preview) main.preview = undefined; },
    });
    prime(main, preview, awaiting);
    // The TUI keeps the keyboard: its keys edit the mask.
    if (page.shell.tuiRunning) page.terminal.focus();
    return preview;
  }

  /** A dataset TUI's Mask preview, beside it. */
  function previewBeside(tui: DatasetTui, awaiting = false): MaskPreview {
    let c = beside.get(tui);
    if (!c) beside.set(tui, c = { preview: undefined, last: tui.lastMask });
    if (c.preview && tui.sideShown === c.preview) {
      if (awaiting) c.preview.awaitRequest(c.last?.request);
      return c.preview;
    }
    const preview = c.preview = newPreview((message) => { tui.send(message); return tui.running; });
    tui.setSide(preview);
    prime(c, preview, awaiting);
    tui.focus();
    return preview;
  }

  /** A mask event (`tui_mask`): its preview follows it, and opens when the TUI's Preview mask button asks. */
  function follow(c: Companion, event: TuiMask, open: () => void, isOpen: boolean): void {
    const before = c.last;
    c.last = event;
    if (c.preview && isOpen) return c.preview.follow(event);
    const asked = before ? event.request !== before.request : event.request > 0;
    // Only the button opens it (and not without a dataset, which is a normal state).
    if (event.bids_dir && asked) open();
  }

  /** The main TUI's mask settings. */
  function followTuiMask(event: TuiMask): void {
    follow(main, event, () => openMaskPreview(), !!main.preview && dock.has(MASK_PANEL));
  }

  /** A dataset TUI's mask settings. */
  function followDatasetMask(tui: DatasetTui, event: TuiMask): void {
    let c = beside.get(tui);
    if (!c) beside.set(tui, c = { preview: undefined, last: undefined });
    follow(c, event, () => previewBeside(tui), !!c.preview && tui.sideShown === c.preview);
  }

  /**
   * The TUI on its Masking section, and the Mask preview beside it, previewing: the panel's "Edit
   * mask settings" and a run's "Tune mask". A dataset's: its own TUI in its Dataset tab. `config`
   * (a run's pipeline_config.toml) is loaded into the TUI first; `run` is the run previewed.
   */
  function designMask(dir?: string, options: { config?: string; run?: string } = {}): void {
    if (!page.module) return toast("QSMxT is still loading.", "info");
    const message: TuiMessage = {
      ...(dir ? { set: { bids_dir: dir } } : {}), ...(options.config ? { load_config: options.config } : {}),
      section: "masking", viewer: { preview: true },
    };
    if (dir && page.tui.datasetTuiFor(dir)) {
      page.tui.onDataset(dir, message, (tui) => previewBeside(tui, true).preferRun(options.run));
      return;
    }
    if (!page.shell.tuiRunning && page.shell.busy) return toast("The mask is edited in the TUI: finish or stop the running command first.", "info");
    dock.reopen("terminal");
    openMaskPreview(true).preferRun(options.run);
    if (page.shell.sendToTui(message)) {
      page.terminal.focus();
      return;
    }
    page.tui.pending = message;
    page.shell.execute(dir ? `qsmxt tui ${quote(dir)}` : "qsmxt tui");
  }
  return {
    openMaskPreview, followTuiMask, followDatasetMask, designMask,
    get preview() { return main.preview; },
    /** The main TUI has gone: its panel stops following it. */
    tuiGone(): void {
      main.last = undefined;
      main.preview?.tuiGone();
    },
    /** Every Mask preview open (the main one's and the dataset TUIs'): the datasets changed. */
    datasetsChanged(): void {
      main.preview?.datasetsChanged();
    },
  };
}
