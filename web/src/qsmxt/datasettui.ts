/**
 * A TUI in a terminal of its own: a dataset's (`qsmxt tui <dataset>`), or a TUI task's
 * (`qsmxt pipelines new --tui`, `qsmxt dicom-convert --tui`, …; wiring/tasks.ts, `args`).
 *
 * A dataset's own TUI: `qsmxt tui <dataset>` in a terminal of its own, shown as its Dataset tab's
 * TUI view (views/dataset/extras.ts), with the Mask preview (or the conversion's images) beside it.
 * It lives outside the tab's view, so the tab can close and open again (and the page reload,
 * natively: the process is found again by `process.list`) without the TUI ending; its ✕ ends it.
 * The main terminal's TUI is another, not tied to a dataset (wiring/tui.ts).
 */
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import type { QsmxtProcess } from "../backend/backend.ts";
import type { View } from "../app/viewers.ts";
import { fitWhole, terminalOptions, whenFontReady } from "./termstyle.ts";
import { touchKeys } from "./touchkeys.ts";
import type { TuiMask, TuiMessage } from "./tuilink.ts";
import { TuiLink, type TuiLinkHost } from "./tuisession.ts";

const RESET = "\x1b[0m";
const encoder = new TextEncoder();

export interface DatasetTuiHost {
  /** Starts `qsmxt tui <bids>` in a terminal; its events (JSON text) to `event`. Throws when it cannot. */
  start(args: string[], output: (data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess;
  /** Follows TUI process `proc`, already running on the server (found again after a reload). */
  adopt?(proc: number, output: (data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess;
  /** Clickable paths in its terminal. */
  decorate(term: Terminal): void;
  /** The rest of the link's events (the pipelines changed, a run handed over). */
  link: Omit<TuiLinkHost, "send" | "mask" | "cursor" | "gone" | "handedOver">;
  /** The TUI handed its run over: the page runs it (its log in the dataset's Log tab). */
  handedOver(args: string[]): void;
  /** Its mask settings (the Mask preview beside it follows them). */
  mask(tui: DatasetTui, event: TuiMask): void;
  /** It has gone (`handedOver`: it handed a run to the page first; `code`: its exit status, when known). */
  ended(tui: DatasetTui, handedOver: boolean, code?: number): void;
  /** Its process number is known (natively), or it has gone: kept for a reload. */
  remember(tui: DatasetTui): void;
}

export class DatasetTui {
  readonly element = document.createElement("div");
  private readonly screen = document.createElement("div");
  /** Beside the TUI: the Mask preview, or a conversion's images. */
  private readonly side = document.createElement("div");
  private sideView: View | undefined;
  private readonly term: Terminal;
  private readonly fit = new FitAddon();
  private process: QsmxtProcess | undefined;
  private handed = false;
  private done = false;
  readonly link: TuiLink;
  /** Its process on the server (natively), for finding it again after a reload. */
  proc: number | undefined;
  /** Its mask settings as last said. */
  lastMask: TuiMask | undefined;

  /** `args`: qsmxt's arguments (a TUI task's); by default `tui <bids>`. */
  constructor(private readonly host: DatasetTuiHost, readonly bids: string, adopt?: number, readonly args: string[] = ["tui", bids]) {
    this.element.className = "dataset-tui";
    this.screen.className = "dataset-tui-screen";
    this.side.className = "dataset-tui-side";
    this.side.hidden = true;
    this.element.append(this.screen, this.side);
    this.term = new Terminal(terminalOptions());
    this.term.loadAddon(this.fit);
    this.term.open(this.screen);
    this.screen.after(touchKeys(this.term));
    whenFontReady(this.term, () => this.shown());
    host.decorate(this.term);
    new ResizeObserver(() => this.shown()).observe(this.screen);
    this.link = new TuiLink({
      ...host.link,
      send: (message) => this.sendNow(message),
      mask: (event) => {
        this.lastMask = event;
        host.mask(this, event);
      },
      cursor: (cursor) => { this.screen.dataset.cursor = cursor; },
      handedOver: (args) => {
        this.handed = true;
        host.handedOver(args);
      },
    });
    this.term.onData((text) => this.process?.writeStdin(encoder.encode(text)));
    this.term.onResize(({ cols, rows }) => {
      // In the browser the TUI learns its size from a report on its stdin; natively its terminal is resized.
      if (this.process && !this.process.resizesItself) this.process.writeStdin(encoder.encode(`\x1b[8;${rows};${cols}t`));
    });
    this.begin(adopt);
  }

  private begin(adopt: number | undefined): void {
    const output = (data: Uint8Array) => { if (!this.done) this.term.write(data); };
    const size = (): [number, number] => [this.term.cols, this.term.rows];
    const event = (json: string) => this.link.follow(json);
    try {
      if (adopt !== undefined && this.host.adopt) {
        this.process = this.host.adopt(adopt, output, size, event);
        this.proc = adopt;
      } else this.process = this.host.start(this.args, output, size, event);
    } catch (error) {
      this.term.write(`\r\n\x1b[31m✗ The TUI could not start: ${error instanceof Error ? error.message : String(error)}${RESET}\r\n`);
      this.done = true;
      queueMicrotask(() => this.host.ended(this, false));
      return;
    }
    const process = this.process;
    void (process as { procReady?: Promise<number | undefined> }).procReady?.then((proc) => {
      if (proc === undefined || this.done) return;
      this.proc = proc;
      this.host.remember(this);
    });
    void process.exited.then((code) => {
      this.done = true;
      this.link.setState(undefined);
      this.host.ended(this, this.handed, code);
    });
  }

  get running(): boolean {
    return !this.done;
  }

  /** Hands the TUI `message` now; false while it is not up. */
  private sendNow(message: TuiMessage): boolean {
    if (this.done || !this.process) return false;
    this.process.send(JSON.stringify(message));
    return true;
  }

  /** `message` for this TUI: at once once it is up, else when it says hello. */
  send(message: TuiMessage): void {
    this.link.sendOrQueue(message);
  }

  /** Beside the TUI: `view` (the Mask preview, a conversion's images); undefined takes it away. */
  setSide(view: View | undefined): void {
    if (this.sideView && this.sideView !== view) this.sideView.dispose?.();
    this.sideView = view;
    this.side.hidden = !view;
    this.element.classList.toggle("with-side", !!view);
    this.side.replaceChildren(...(view ? [view.element] : []));
    requestAnimationFrame(() => {
      this.shown();
      view?.shown?.();
    });
  }

  get sideShown(): View | undefined {
    return this.sideView;
  }

  shown(): void {
    if (this.screen.offsetWidth < 40 || this.screen.offsetHeight < 20) return;
    fitWhole(this.term, this.fit);
    this.sideView?.shown?.();
  }

  focus(): void {
    this.term.focus();
  }

  /** Its terminal's text (the normal screen: what the process printed once the TUI had left). */
  text(): string {
    const buffer = this.term.buffer.normal;
    const lines: string[] = [];
    for (let i = 0; i < buffer.length; i++) {
      const line = buffer.getLine(i);
      if (!line) continue;
      const t = line.translateToString(true);
      if (line.isWrapped && lines.length) lines[lines.length - 1] += t;
      else lines.push(t);
    }
    while (lines.length && !lines[lines.length - 1]) lines.pop();
    return lines.join("\n");
  }

  /** Stops its process, whatever else has happened (its tab closed). */
  kill(): void {
    this.process?.kill();
  }

  /** Ends the TUI (its ✕): its process stops, and `ended` follows. */
  stop(): void {
    if (this.done) return this.host.ended(this, false);
    this.process?.kill();
  }

  dispose(): void {
    this.done = true;
    this.setSide(undefined);
    this.term.dispose();
  }
}
