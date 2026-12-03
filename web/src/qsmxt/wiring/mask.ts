/**
 * The Mask preview panel (mask/preview.ts) beside the TUI, following its `tui_mask` events, and
 * the TUI opened on its Masking section to design a mask.
 */
import { toast } from "../../app/ui.ts";
import { quote } from "../guide.ts";
import { MaskPreview } from "../mask/preview.ts";
import type { TuiMask, TuiMessage } from "../tuilink.ts";
import { $, type Page } from "./page.ts";

// The mask is edited in the TUI; the Mask preview panel (mask/preview.ts) is its visual companion,
// following the TUI's `tui_mask` events.
export const MASK_PANEL = "mask-preview";

export type Mask = ReturnType<typeof createMask>;

export function createMask(page: Page) {
  const { vfs, dock, backend } = page;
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
      vfs, spawn: page.checks.spawnQuiet,
      // Quietly: a preview's messages must not take the keyboard from the TUI.
      sendTui: (message) => page.shell.sendToTui(message),
      readFresh: backend.readFresh,
      editInTui: (dir) => designMask(dir),
      datasets: () => page.guide.readyDatasets(),
      getExample: () => $<HTMLButtonElement>("#example").click(),
      masks: page.views.customMaskHost(),
    });
    const position = dock.hasContentGroup() ? undefined : { referencePanel: "terminal", direction: "right" as const };
    page.openPanel({
      id: MASK_PANEL, title: "Mask preview", tooltip: "Mask preview: the TUI's mask settings, shown as you edit them", view: preview, position,
      onClose: () => { if (maskPreview === preview) maskPreview = undefined; },
    });
    if (awaiting) preview.awaitRequest(lastTuiMask?.request);
    else if (lastTuiMask) preview.follow(lastTuiMask);
    // The TUI keeps the keyboard: its keys edit the mask.
    if (page.shell.tuiRunning) page.terminal.focus();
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


  /**
   * The TUI on its Masking section, and the Mask preview beside it, previewing: the
   * panel's "Edit mask settings" and a run's "tune this mask…". `config` (a run's pipeline_config.toml) is loaded into the TUI first; `run` is the run
   * previewed.
   */
  function designMask(dir?: string, options: { config?: string; run?: string } = {}): void {
    if (!page.module) return toast("QSMxT is still loading.", "info");
    const message: TuiMessage = {
      ...(dir ? { set: { bids_dir: dir } } : {}), ...(options.config ? { load_config: options.config } : {}),
      section: "masking", viewer: { preview: true },
    };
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
    openMaskPreview, followTuiMask, designMask,
    get preview() { return maskPreview; },
    /** The TUI has gone: the panel stops following it. */
    tuiGone(): void {
      lastTuiMask = undefined;
      maskPreview?.tuiGone();
    },
  };
}
