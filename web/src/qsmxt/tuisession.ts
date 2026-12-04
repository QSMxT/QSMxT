/**
 * The page's link to one running TUI (tuilink.ts has the messages): the page's hello once the TUI
 * says what it has chosen (its colours, that the page runs what it starts, the messages waiting
 * for it), and its events handed to whoever shows that TUI. The main terminal's TUI has one; so
 * does each dataset's own TUI (datasettui.ts).
 */
import { tokens } from "./termstyle.ts";
import type { TuiMask, TuiMessage, TuiState } from "./tuilink.ts";
import type { TuiPreview } from "./tuipreview.ts";

export interface TuiLinkHost {
  /** Hands the TUI `message`; false when it is not running. */
  send(message: TuiMessage): boolean;
  /** What it has chosen changed (undefined: it has gone). */
  state?(state: TuiState | undefined, before: TuiState | undefined): void;
  mask?(event: TuiMask): void;
  preview?(event: TuiPreview): void;
  pipelines?(): void;
  cursor?(cursor: string): void;
  /** The TUI handed its run over (`page_runs`): the page runs `args` (without `qsmxt`); the TUI leaves. */
  handedOver?(args: string[]): void;
  /** It said hello (with `pending` sent). */
  linked?(pending: TuiMessage | undefined): void;
  /** It has gone (after it had linked). */
  gone?(): void;
}

/** The capabilities of a TUI from before it listed them. */
const OLD_CAPABILITIES = ["set", "input_mode", "load_config", "flags", "set_mask", "tab", "run"];

export class TuiLink {
  /** Messages for a TUI that is starting: sent with the page's hello once it says what it has chosen. */
  pending: TuiMessage | undefined;
  private linkedNow = false;
  private current: TuiState | undefined;

  constructor(private readonly host: TuiLinkHost) {}

  /** What the TUI has chosen (none when it is not running). */
  get state(): TuiState | undefined {
    return this.current;
  }

  get linked(): boolean {
    return this.linkedNow;
  }

  send(message: TuiMessage): boolean {
    return this.host.send(message);
  }

  /** A message for the TUI: at once while it is up, else with the hello (merged with what waits). */
  sendOrQueue(message: TuiMessage): void {
    if (this.linkedNow && this.host.send(message)) return;
    this.pending = { ...this.pending, ...message };
  }

  /** What the TUI says it has chosen (undefined: it has gone, or handed over). */
  setState(state: TuiState | undefined): void {
    const before = this.current;
    this.current = state;
    if (state && !this.linkedNow) {
      this.linkedNow = true;
      const pending = this.pending;
      this.pending = undefined;
      // Only what this TUI says it takes is sent, so an older or newer qsmxt and the page still get on.
      const can = new Set(state.capabilities ?? OLD_CAPABILITIES);
      // Its colours (the page's), the page runs what it starts (a process per run), it shows the
      // conversion's images and has a mask viewer.
      const hello: TuiMessage = Object.fromEntries(Object.entries({ ...pending, theme: tokens(), page_runs: true, previews: true, viewer: pending?.viewer ?? true })
        .filter(([key]) => can.has(key)));
      if (Object.keys(hello).length) this.host.send(hello);
      this.host.linked?.(pending);
    } else if (!state && this.linkedNow) {
      this.linkedNow = false;
      this.host.gone?.();
    }
    this.host.state?.(state, before);
  }

  /** One of the TUI's events (JSON text). */
  follow(json: string): void {
    let event: { event?: string };
    try {
      event = JSON.parse(json);
    } catch {
      return;
    }
    switch (event.event) {
      case "tui_state": return this.setState(event as TuiState);
      case "tui_mask": return this.host.mask?.(event as TuiMask);
      case "tui_preview": return this.host.preview?.(event as TuiPreview);
      case "tui_pipelines": return this.host.pipelines?.();
      case "tui_cursor": return this.host.cursor?.((event as { cursor?: string }).cursor ?? "default");
      case "tui_run_started": {
        this.setState(undefined);
        // Handed over: the page runs it, the TUI has left.
        const started = event as { in_page?: boolean; args?: string[] };
        if (started.in_page && started.args?.length) this.host.handedOver?.(started.args[0] === "qsmxt" ? started.args.slice(1) : started.args);
      }
    }
  }
}
