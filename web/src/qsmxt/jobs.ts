/**
 * Terminals besides the main one: job tabs, which run the commands the page issues (Convert,
 * Validate, Run QSM, init, …) so they never interrupt the main terminal's TUI or shell, and extra
 * shell tabs ("New terminal", the "+" on a group). Each runs its own qsmxt process (its own wasm
 * instance and threads) on the page's one /data file system, with its own run events.
 *
 * Each qsmxt can reserve up to 4 GB of wasm memory, so at most `CAP` of these run at once (the
 * main terminal is not counted); the rest wait, saying for what. A finished job's tab stays as a
 * preview tab (italic) that the next job replaces unless it was kept (a double-click on its tab)
 * or failed.
 */
import { FitAddon } from "@xterm/addon-fit";
import { shownPaths } from "../app/paths.ts";
import { Terminal } from "@xterm/xterm";
import { fitWhole, terminalOptions, whenFontReady } from "./termstyle.ts";
import { touchKeys } from "./touchkeys.ts";
import { toast } from "../app/ui.ts";
import type { View } from "../app/viewers.ts";
import type { Dock, PanelSpec } from "./dock.ts";
import type { QsmxtProcess } from "../backend/backend.ts";
import { Shell, words, type Running, type ShellHost } from "./shell.ts";
import type { Vfs } from "./vfs.ts";

/** Page jobs and extra shells' commands running at once, besides the main terminal. */
const CAP = 1;

export interface JobsHost {
  dock: Dock;
  vfs: Vfs;
  /** Starts `qsmxt args` in `cwd`; its events go to `event`. Throws when it cannot start. */
  start(args: string[], cwd: string, output: (fd: number, data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess;
  /** Follows process `proc`, already running on the server (qsmxt web: a run found again). */
  adopt?(proc: number, output: (fd: number, data: Uint8Array) => void, size: () => [number, number], event: (json: string) => void): QsmxtProcess;
  /** A follower of one process's run events (the run viewer and the activity indicator): `event`, and
   * whether any arrived. */
  follower(): { event(json: string): void; readonly emitted: boolean; ended?(stopped: boolean): void; attach?(log: string): void };
  /** After a process ends (the explorer, the "files written" toast unless its events showed them). */
  exited(process: QsmxtProcess, emitted: boolean): void;
  /** Sets up a new terminal: options and clickable paths (relative to `cwd()`). */
  decorate(term: Terminal, cwd: () => string): void;
  open(path: string): void;
  example(): Promise<void>;
  /** A real login shell (qsmxt web --shell full): its process, in place of the page's shell. */
  startShell?(output: (fd: number, data: Uint8Array) => void, size: () => [number, number]): QsmxtProcess;
  /**
   * Shows log `id` in its dataset's Dataset tab (its Log tab). Given, a command on a dataset (a
   * run, a check, a mask, any command naming one of its paths) gets no dock tab: its log lives in
   * the Dataset tab (`Jobs.logsOf`).
   */
  showLog?(bids: string, id: string): void;
  /** The dataset folder `path` is (or is inside), if QSMxT has recognised one there. */
  datasetFor?(path: string): string | undefined;
  /** A conversion's log moved into the dataset it made (its dock tab closed). */
  rehomed?(bids: string, id: string, title: string): void;
  /** Saves text as a file (Download log). */
  save?(text: string, name: string): void;
}

/** A command's log shown in its dataset's Dataset tab's Log tab (not a dock tab). */
export interface RunLog {
  readonly id: string;
  readonly bids: string;
  readonly title: string;
  readonly started: number;
  /** Running or queued. */
  readonly live: boolean;
  /** Its status line ("Running…", "✓ finished in 12 s"). */
  readonly statusText: string;
  /** Its bar and terminal: moved into the Log tab that shows it. */
  readonly element: HTMLElement;
  /** Fits the terminal to where it is now. */
  shown(): void;
  /** The buffer row of the last line holding `needle` (wrapped lines joined), if any. */
  find?(needle: string): number | undefined;
  /** Scrolls to buffer row `row` and marks that line. */
  scrollTo?(row: number): void;
}

/** The folder a conversion writes (its output, the dataset it makes). */
export function conversionTarget(args: string[]): string | undefined {
  const [sub, ...rest] = args;
  if (sub !== "dicom-convert" && sub !== "nifti-convert") return undefined;
  const plain = rest.filter((a, i) => !a.startsWith("-") && !(i > 0 && rest[i - 1] === "--mapping"));
  const out = plain[plain.length - 1];
  return plain.length > 1 && out?.startsWith("/data/") ? out.replace(/\/+$/, "") : undefined;
}

/**
 * The dataset a qsmxt command line works on, whose Dataset tab shows its log: a run's dataset (its
 * first path), a conversion's target once it is a dataset, else the dataset the command's first
 * `/data` path is in (validate, mask, init, …). `datasetFor` says which folders are datasets.
 */
export function datasetOf(args: string[], datasetFor: (path: string) => string | undefined): string | undefined {
  const [sub, ...rest] = args;
  if (!sub || /^(tui|help|--help|-h|--version|news|example|update)$/.test(sub)) return undefined;
  const conversion = conversionTarget(args);
  if (conversion) return datasetFor(conversion);
  if (/^(dicom-convert|nifti-convert)$/.test(sub)) return undefined;
  const first = rest.find((a) => a.startsWith("/data/"));
  if (!first) return undefined;
  // A run is on a dataset even before QSMxT has looked at it (its first path).
  return datasetFor(first) ?? (sub === "run" ? first.replace(/\/+$/, "") : undefined);
}

/** Ended logs a dataset keeps (the oldest goes first); the live ones are always kept. */
const ENDED_LOGS = 6;

const RESET = "\x1b[0m";

/** What a process that ran out of memory prints. */
const OUT_OF_MEMORY = /memory allocation of \d+ bytes failed|out of memory|Cannot allocate memory/i;

/**
 * A job of several qsmxt processes one after another in one tab (a run split into a process per
 * run, then their aggregation): `next` gives the first command's words, then each next one from
 * how the one before ended, until none; one follower sees every process's events.
 */
export interface JobScript {
  next(previous?: { args: string[]; code: number; memory: number }): string[] | undefined;
  follower: { event(json: string): void; readonly emitted: boolean; ended?(stopped: boolean): void; attach?(log: string): void };
  /** After the last process (or a stop), with the last one's exit code. */
  done?(code: number | undefined): void;
  /** A process ran out of memory: its run's failure says so (the script goes on). */
  outOfMemory?(args: string[]): void;
}

function newTerminal(): [Terminal, FitAddon] {
  const term = new Terminal(terminalOptions());
  const fit = new FitAddon();
  term.loadAddon(fit);
  return [term, fit];
}

function base(path: string | undefined): string {
  return path ? path.replace(/\/+$/, "").split("/").pop() || path : "";
}

/** A job's tab title, from its command. */
export function jobTitle(args: string[]): string {
  const [sub, ...rest] = args;
  const plain = rest.filter((a) => !a.startsWith("-"));
  const option = (name: string) => rest[rest.indexOf(name) + 1];
  switch (sub) {
    case "run": return `QSM run: ${base(plain[0])}`;
    case "dicom-convert": return `Convert: ${base(plain[1] ?? plain[0])}`;
    case "nifti-convert": return `Convert: ${base(plain[plain.length - 1] === option("--mapping") ? plain[plain.length - 2] : plain[plain.length - 1])}`;
    case "validate": return `Validate: ${base(plain[0])}`;
    case "init": return "Init";
    case "mask": return `Mask: ${base(plain[0])}`;
    default: return `qsmxt ${sub ?? ""}`.trim();
  }
}

/** The page's terminals and jobs. */
export class Jobs {
  /** What holds each slot (a token per job: two jobs may share a label). */
  private readonly running = new Map<symbol, string>();
  private readonly waiting: { label: string; go: () => void; cancelled: boolean }[] = [];
  private readonly listeners = new Set<() => void>();
  private count = 0;
  /** The last job tab opened: new ones go into its group. */
  private lastJob: string | undefined;
  /** The job tabs open now. */
  private readonly tabs = new Map<string, JobTab>();

  /** The jobs running or waiting now (their tab's id and title). */
  get active(): { id: string; title: string; line: string; queued: boolean }[] {
    return [...this.tabs.values()].filter((t) => t.jobState === "running" || t.jobState === "queued")
      .map((t) => ({ id: t.id, title: t.title, line: t.commandLine, queued: t.jobState === "queued" }));
  }

  /** Stops job `id` (its tab's Stop). */
  stop(id: string): void {
    this.tabs.get(id)?.stop();
  }

  /** A job tab closed (or a run log dropped). */
  forget(id: string): void {
    this.tabs.delete(id);
    const log = this.logs.get(id);
    if (log) {
      this.logs.delete(id);
      this.logsChanged(log.bids);
    }
  }

  /** Commands' logs on datasets (shown in their Dataset tab's Log tab), by job id. */
  private readonly logs = new Map<string, JobTab>();
  private readonly logListeners = new Set<(bids: string) => void>();

  /** The run logs of dataset `bids`, oldest first. */
  logsOf(bids: string): RunLog[] {
    return [...this.logs.values()].filter((t) => t.bids === bids);
  }

  /** Told the dataset whose run logs changed (one came, went, or its state moved). */
  onLogs(listener: (bids: string) => void): () => void {
    this.logListeners.add(listener);
    return () => this.logListeners.delete(listener);
  }

  logsChanged(bids: string): void {
    for (const l of this.logListeners) l(bids);
  }

  /** A run log no longer kept: its terminal goes (a run still going is stopped). */
  dropLog(id: string): void {
    this.logs.get(id)?.dispose();
  }

  /** The Dataset tab of `bids` closed: the logs of its runs that have ended go. */
  datasetClosed(bids: string): void {
    for (const t of this.logsOf(bids)) if (!t.live) this.dropLog(t.id);
  }

  /** Shows job `id`'s output: its dock tab, or its run log in its Dataset tab. */
  reveal(id: string): void {
    const log = this.logs.get(id);
    if (log && this.host.showLog) this.host.showLog(log.bids, id);
    else if (this.host.dock.has(id)) this.host.dock.focus(id);
  }

  /** Whether job `id` still has its output to show (a dock tab or a run log). */
  has(id: string): boolean {
    return this.logs.has(id) || this.host.dock.has(id);
  }

  /** Ends job `id`: its dock tab closed (stopping it), or its run stopped. */
  end(id: string): void {
    if (this.logs.has(id)) this.stop(id);
    else this.host.dock.close(id);
  }

  /** A command on a dataset: its log kept for its Dataset tab (the oldest ended ones beyond a few go). */
  private addLog(tab: JobTab, bids: string): void {
    const ended = this.logsOf(bids).filter((t) => !t.live);
    for (const t of ended.slice(0, Math.max(0, ended.length - ENDED_LOGS + 1))) this.dropLog(t.id);
    tab.bids = bids;
    this.logs.set(tab.id, tab);
    this.logsChanged(bids);
  }

  /** The dataset a command's log goes to (none: a dock tab). */
  private datasetOf(args: string[]): string | undefined {
    if (!this.host.showLog) return undefined;
    return datasetOf(args, (path) => this.host.datasetFor?.(path));
  }

  /**
   * A conversion that made a dataset: its log moves into that dataset's Log tab, its dock tab
   * closes (the dataset is its home now). False while the target is not a dataset yet.
   */
  rehome(id: string): boolean {
    const tab = this.tabs.get(id);
    const target = tab?.target ?? tab?.keptFor;
    if (!tab || !target || tab.bids || tab.jobState !== "ok") return false;
    const bids = this.host.datasetFor?.(target);
    if (!bids || !this.host.showLog) return false;
    tab.moving = true;
    this.host.dock.close(id);
    tab.moving = false;
    this.tabs.set(id, tab);
    this.addLog(tab, bids);
    tab.refresh();
    // A kept log's Dataset tab opens on its own (wiring/tasks.ts): no toast.
    if (!tab.keptFor) this.host.rehomed?.(bids, id, tab.title);
    return true;
  }

  /**
   * A command that ran elsewhere and finished well (a TUI task's conversion): its output kept as a
   * log, moved into the Dataset tab of `target` once that is a dataset (as a conversion's job tab).
   */
  keepLog(line: string, args: string[], text: string, target: string): void {
    const id = `job:${++this.count}`;
    const tab = new JobTab(this, id, jobTitle(args), line, args);
    tab.ended(text, target);
    this.tabs.set(id, tab);
    this.rehome(id);
  }

  /** Conversions that have finished well, waiting for their target to be recognised as a dataset. */
  rehomeAll(): void {
    for (const t of [...this.tabs.values()]) if ((t.target || t.keptFor) && !t.bids && t.jobState === "ok") this.rehome(t.id);
  }

  constructor(readonly host: JobsHost) {}

  /** What is running now, by label (for a queued job's message). */
  get holders(): string[] {
    return [...this.running.values()];
  }

  /** Whether a job runs or waits now. */
  get busy(): boolean {
    return this.running.size > 0 || this.waiting.some((w) => !w.cancelled);
  }

  /** Waits for a slot; `release` frees it. `onWait` is told what it waits for. */
  acquire(label: string, onWait: (holders: string[]) => void): { ready: Promise<() => void>; cancel(): void } {
    const item = { label, go: () => {}, cancelled: false };
    const ready = new Promise<() => void>((resolve) => {
      item.go = () => {
        const token = Symbol(label);
        this.running.set(token, label);
        let freed = false;
        resolve(() => {
          if (freed) return;
          freed = true;
          this.running.delete(token);
          this.next();
        });
      };
    });
    if (this.running.size < CAP && !this.waiting.length) item.go();
    else {
      this.waiting.push(item);
      onWait(this.holders);
      this.changed();
    }
    return {
      ready,
      cancel: () => {
        item.cancelled = true;
        const at = this.waiting.indexOf(item);
        if (at >= 0) this.waiting.splice(at, 1);
      },
    };
  }

  private next(): void {
    while (this.running.size < CAP && this.waiting.length) {
      const item = this.waiting.shift()!;
      if (!item.cancelled) item.go();
    }
    this.changed();
  }

  onChange(listener: () => void): void {
    this.listeners.add(listener);
  }

  private changed(): void {
    for (const listener of this.listeners) listener();
  }

  /** Where a new terminal tab goes: beside the last job, else beside a terminal. */
  private position(): PanelSpec["position"] {
    const dock = this.host.dock;
    const beside = [this.lastJob, "terminal", ...dock.ids().filter((id) => id.startsWith("job:") || id.startsWith("shell:"))]
      .find((id) => id && dock.has(id));
    return beside ? { referencePanel: beside, direction: "within" } : undefined;
  }

  /** Runs `line` (a qsmxt command line) in a job tab; its exit code, or undefined when it did not run. */
  run(line: string, script?: JobScript, title?: string): Promise<number | undefined> {
    const args = words(line);
    if (args[0] === "qsmxt") args.shift();
    const id = `job:${++this.count}`;
    const tab = new JobTab(this, id, title ?? jobTitle(args), line, args, script);
    this.tabs.set(id, tab);
    const bids = this.datasetOf(args);
    if (bids) {
      this.addLog(tab, bids);
      const started = tab.start();
      // A check, a mask, …: its output shown in the dataset's Log tab (a run's opens its Dataset tab on its own).
      if (args[0] !== "run") this.host.showLog?.(bids, id);
      return started;
    }
    this.host.dock.open({
      id, title: tab.title, tooltip: line, view: tab, preview: true, withTerminal: true,
      replaceable: () => tab.replaceable, position: this.position(),
      confirmClose: () => tab.confirmClose(),
    });
    this.lastJob = id;
    return tab.start();
  }

  /**
   * A run going on on the server that this page did not start (qsmxt web, after a reload or a
   * restart of the server): a job tab following it, its run view rebuilt from its events so far.
   */
  adopt(args: string[], proc: number, events: string[], log = ""): void {
    const line = ["qsmxt", ...args].join(" ");
    const id = `job:${++this.count}`;
    const tab = new JobTab(this, id, jobTitle(args), line, args, undefined, { proc, events, log });
    this.tabs.set(id, tab);
    const bids = this.datasetOf(args);
    if (bids) {
      this.addLog(tab, bids);
      void tab.start();
      return;
    }
    this.host.dock.open({
      id, title: tab.title, tooltip: line, view: tab, preview: true, withTerminal: true,
      replaceable: () => tab.replaceable, position: this.position(), activate: false,
      confirmClose: () => tab.confirmClose(),
    });
    this.lastJob = id;
    void tab.start();
  }

  /** Opens a new shell tab (`position`: where; default beside the terminals), running `line` in it
   * if given. */
  newShell(position?: PanelSpec["position"], line?: string): void {
    const id = `shell:${++this.count}`;
    if (this.host.startShell && !line) {
      const tab = new RealShellTab(this, id);
      this.host.dock.open({ id, title: "Shell", tooltip: "A shell on the server (qsmxt web --shell full)", view: tab, withTerminal: true, position: position ?? this.position() });
      return;
    }
    const tab = new ShellTab(this, id, line);
    this.host.dock.open({
      id, title: tab.title, tooltip: "A qsmxt shell", view: tab, withTerminal: true,
      position: position ?? this.position(), confirmClose: () => tab.confirmClose(),
    });
  }
}

/**
 * Closing a tab stops what runs in it at once. A QSM run stopped that way says so, with Re-run
 * (`rerun`), rather than asking first.
 */
export function stopAndClose(where: string, line: string | undefined, stop: () => void, rerun: (line: string) => void): boolean {
  stop();
  if (line && /(^|\s)qsmxt\s+run\b/.test(line)) {
    toast(`Stopped the run in ${where}`, "info", { label: "Re-run", run: () => rerun(line) });
  }
  return true;
}

/** A terminal in a dock panel, fitted to it. */
abstract class TermView implements View {
  readonly element = document.createElement("div");
  protected readonly term: Terminal;
  private readonly fit: FitAddon;
  protected readonly screen = document.createElement("div");

  constructor(protected readonly jobs: Jobs, readonly id: string, cwd: () => string) {
    [this.term, this.fit] = newTerminal();
    this.element.className = "job-view";
    this.screen.className = "job-screen";
    this.term.open(this.screen);
    // The DOM renderer here: WebGL contexts are few, and the viewers need theirs.
    whenFontReady(this.term, () => this.shown());
    jobs.host.decorate(this.term, cwd);
    this.resize.observe(this.screen);
  }

  private readonly resize = new ResizeObserver(() => this.shown());

  shown(): void {
    if (this.screen.offsetWidth < 40 || this.screen.offsetHeight < 20) return;
    fitWhole(this.term, this.fit);
  }

  focus(): void {
    this.term.focus();
  }

  dispose(): void {
    this.resize.disconnect();
    this.term.dispose();
  }
}

type JobState = "queued" | "running" | "ok" | "failed" | "stopped";

/** One command the page ran: its output, then a status line, Stop/Re-run/Copy command/Close. */
class JobTab extends TermView implements RunLog {
  readonly title: string;
  /** A log on this dataset (shown in its Dataset tab), else "" (a dock tab). */
  bids = "";
  /** A conversion's output folder: once it is a dataset, the log moves there (Jobs.rehome). */
  readonly target: string | undefined;
  /** Its dock tab is closing to move it into a Dataset tab: nothing is stopped or disposed. */
  moving = false;
  /** A log kept from a command run elsewhere (`Jobs.keepLog`): the folder it made. */
  keptFor: string | undefined;
  readonly started = Date.now();
  private readonly closeButton: HTMLButtonElement;
  private state: JobState = "queued";
  private process: QsmxtProcess | undefined;
  private cancelWait: (() => void) | undefined;
  private readonly status = document.createElement("span");
  private readonly stopButton: HTMLButtonElement;
  private readonly rerunButton: HTMLButtonElement;
  private tail = "";

  constructor(jobs: Jobs, id: string, title: string, private readonly line: string, private readonly args: string[], private readonly script?: JobScript,
    private adopted?: { proc: number; events: string[]; log: string }) {
    super(jobs, id, () => "/data");
    this.title = title;
    this.target = conversionTarget(args);
    const bar = document.createElement("div");
    bar.className = "job-bar";
    this.status.className = "job-status";
    const button = (label: string, run: () => void, title = "") => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = label;
      b.title = title;
      b.addEventListener("click", run);
      return b;
    };
    this.stopButton = button("Stop", () => this.stop(), "Stop this command");
    this.rerunButton = button("Re-run", () => void this.start(true), "Run the same command again here");
    const command = document.createElement("code");
    command.className = "job-command";
    command.textContent = shownPaths(line);
    this.closeButton = button("Close", () => void this.close());
    // A run log (in its Dataset tab): its output copied or saved; a dock tab: its command copied.
    const copyLog = button("Copy", () => void navigator.clipboard.writeText(this.text()).then(() => toast("Log copied", "info"), () => toast("Could not copy")), "Copy this output");
    const saveLog = button("Download log", () => this.jobs.host.save?.(this.text(), `${this.title.replace(/^QSM run: /, "").replace(/[^\w.-]+/g, "_")}-qsmxt-${args[0] ?? "log"}.log`), "Save this output as a text file");
    const copyCommand = button("Copy command", () => void navigator.clipboard.writeText(shownPaths(line)).then(() => toast("Command copied", "info"), () => toast("Could not copy")));
    copyLog.dataset.log = saveLog.dataset.log = "1";
    copyCommand.dataset.tab = "1";
    bar.append(this.status, command, this.stopButton, this.rerunButton, copyLog, saveLog, copyCommand, this.closeButton);
    this.element.append(bar, this.screen);
  }

  get jobState(): JobState {
    return this.state;
  }

  get live(): boolean {
    return this.state === "running" || this.state === "queued";
  }

  get statusText(): string {
    return this.status.textContent ?? "";
  }

  /** Its output as plain text (the terminal's whole buffer). */
  text(): string {
    const buffer = this.term.buffer.active;
    const lines: string[] = [];
    for (let i = 0; i < buffer.length; i++) {
      const line = buffer.getLine(i);
      if (!line) continue;
      const t = line.translateToString(true);
      if (line.isWrapped && lines.length) lines[lines.length - 1] += t;
      else lines.push(t);
    }
    while (lines.length && !lines[lines.length - 1]) lines.pop();
    return `${lines.join("\n")}\n`;
  }

  find(needle: string): number | undefined {
    const buffer = this.term.buffer.active;
    let found: number | undefined;
    for (let i = 0; i < buffer.length; i++) {
      const line = buffer.getLine(i);
      if (!line || line.isWrapped) continue;
      let text = line.translateToString(true);
      for (let j = i + 1; j < buffer.length && buffer.getLine(j)?.isWrapped; j++) text += buffer.getLine(j)!.translateToString(true);
      if (text.includes(needle)) found = i;
    }
    return found;
  }

  scrollTo(row: number): void {
    const buffer = this.term.buffer.active;
    let end = row;
    while (end + 1 < buffer.length && buffer.getLine(end + 1)?.isWrapped) end++;
    this.term.scrollToLine(Math.max(0, row - 3));
    this.term.selectLines(row, end);
  }

  get commandLine(): string {
    return this.line;
  }

  /** Whether the next job may take this tab's place: it finished, and well. */
  get replaceable(): boolean {
    return this.state === "ok";
  }

  private show(state: JobState, text: string): void {
    this.state = state;
    this.status.textContent = text;
    this.status.className = `job-status ${state}`;
    this.stopButton.hidden = state !== "running" && state !== "queued";
    this.rerunButton.hidden = !this.stopButton.hidden;
    // A log in a Dataset tab: Stop while it goes, Close (stopping it first) always; Copy and Download log.
    const log = !!this.bids;
    for (const b of this.element.querySelectorAll<HTMLElement>(".job-bar [data-log]")) b.hidden = !log;
    for (const b of this.element.querySelectorAll<HTMLElement>(".job-bar [data-tab]")) b.hidden = log;
    this.element.dataset.state = state;
    if (log) this.jobs.logsChanged(this.bids);
  }

  async start(again = false): Promise<number | undefined> {
    if (again) {
      this.term.reset();
      if (this.jobs.host.dock.has(this.id)) this.jobs.host.dock.pin(this.id);
    }
    this.term.write(`\x1b[2m$ ${this.line}${RESET}\r\n`);
    this.show("queued", "Queued");
    const slot = this.jobs.acquire(this.title, (holders) => {
      const what = holders.map((h) => `"${h}"`).join(", ");
      this.show("queued", `Queued: waiting for ${what} to finish`);
      this.term.write(`\x1b[2mWaiting for ${what} to finish (one QSMxT job runs at a time besides the main terminal)…${RESET}\r\n`);
    });
    this.cancelWait = slot.cancel;
    // A run already going on the server (found again): it does not wait for a slot.
    const release = this.adopted ? () => {} : await slot.ready;
    if (this.adopted) slot.cancel();
    this.cancelWait = undefined;
    if (this.state === "stopped") {
      release();
      return undefined;
    }
    const follower = this.script?.follower ?? this.jobs.host.follower();
    // The run view this job's run opens shows this tab as its log.
    follower.attach?.(this.id);
    const started = performance.now();
    // One process, or (a script) one after another, each told how the last one ended.
    let args: string[] | undefined = this.script ? this.script.next() : this.args;
    let code: number | undefined;
    let step = 0;
    while (args) {
      if (this.script) this.term.write(`\r\n\x1b[2m$ qsmxt ${args.join(" ")}${RESET}\r\n`);
      let process: QsmxtProcess;
      try {
        const adopted = this.adopted;
        this.adopted = undefined;
        if (adopted && this.jobs.host.adopt) {
          // Its run so far, then on as it goes.
          this.term.write(`\x1b[2m(found running on the server)${RESET}\r\n`);
          this.output(new TextEncoder().encode(adopted.log.replace(/\r?\n/g, "\r\n")));
          for (const json of adopted.events) follower.event(json);
          process = this.jobs.host.adopt(adopted.proc, (_fd, data) => this.output(data), () => [this.term.cols, this.term.rows], (json) => follower.event(json));
        } else process = this.jobs.host.start(args, "/data", (_fd, data) => this.output(data), () => [this.term.cols, this.term.rows], (json) => follower.event(json));
      } catch (error) {
        release();
        const memory = error instanceof RangeError || /memory/i.test(String(error));
        const why = memory
          ? "the browser could not reserve memory for another QSMxT (each can use up to 4 GB, the Mask preview up to 2 GB). Close other terminals, jobs or the Mask preview, then Re-run."
          : String(error instanceof Error ? error.message : error);
        this.term.write(`\r\n\x1b[31m✗ Could not start: ${why}${RESET}\r\n`);
        this.show("failed", `✗ could not start`);
        this.script?.done?.(undefined);
        return undefined;
      }
      this.process = process;
      step++;
      this.show("running", this.script ? `Running… (${step})` : "Running…");
      this.tail = "";
      code = await process.exited;
      this.process = undefined;
      this.jobs.host.exited(process, follower.emitted);
      if (code !== 0 && OUT_OF_MEMORY.test(this.tail)) this.script?.outOfMemory?.(args);
      if (this.disposed || (this.state as JobState) === "stopped" || !this.script) break;
      args = this.script.next({ args, code, memory: process.memoryBytes });
    }
    // Stopped, closed, killed or crashed without its run's end: the run view ends it (no next run starts).
    release();
    follower.ended?.((this.state as JobState) === "stopped");
    this.script?.done?.(code);
    if (code === undefined) return undefined;
    if (this.disposed) return code;
    const seconds = Math.round((performance.now() - started) / 100) / 10;
    if ((this.state as JobState) === "stopped") {
      this.term.write(`\r\n\x1b[33m■ Stopped${RESET}\r\n`);
      return code;
    }
    if (code === 0) {
      this.term.write(`\r\n\x1b[32m✓ Finished in ${seconds} s${RESET}\r\n`);
      this.show("ok", `✓ finished in ${seconds} s`);
      // A conversion that made a dataset: its log goes there (now, or once QSMxT has looked at it).
      if (this.target && !this.bids) this.jobs.rehome(this.id);
    } else {
      const memory = OUT_OF_MEMORY.test(this.tail);
      const why = memory ? "ran out of memory (each QSMxT has at most 4 GB, and all of them share the computer's memory with the TUI and the Mask preview; close the Mask preview, or try fewer runs at once)" : `exit ${code}`;
      this.term.write(`\r\n\x1b[31m✗ Failed: ${why}${RESET}\r\n`);
      this.show("failed", `✗ failed: ${why}`);
      // A log in a Dataset tab whose command never got going (a run refused, a bad setting): nothing else says so.
      if (this.bids && !follower.emitted) toast(`${this.title} failed${this.args[0] === "run" ? " before it started" : ""}`, "error", { label: "Show log", run: () => this.jobs.reveal(this.id) });
    }
    return code;
  }

  /** Shows `text`, the output of the command run elsewhere, as finished well (`Jobs.keepLog`). */
  ended(text: string, target: string): void {
    this.keptFor = target;
    this.term.write(`\x1b[2m$ ${this.line}${RESET}\r\n${text.replace(/\r?\n/g, "\r\n")}\r\n\x1b[32m✓ Finished${RESET}\r\n`);
    this.show("ok", "✓ finished");
  }

  private output(data: Uint8Array): void {
    if (this.disposed) return;
    this.term.write(data);
    this.tail = (this.tail + new TextDecoder().decode(data)).slice(-4096);
  }

  stop(): void {
    if (this.state === "queued") {
      this.cancelWait?.();
      this.show("stopped", "■ Stopped before it started");
      return;
    }
    if (this.state !== "running") return;
    this.state = "stopped";
    this.show("stopped", "■ Stopped");
    this.process?.kill();
  }

  async confirmClose(): Promise<boolean> {
    if (this.state !== "running" && this.state !== "queued") return true;
    return stopAndClose(`"${this.title}"`, this.line, () => this.stop(), (line) => void this.jobs.run(line));
  }

  private async close(): Promise<void> {
    if (!await this.confirmClose()) return;
    if (this.bids) this.jobs.dropLog(this.id);
    else this.jobs.host.dock.close(this.id);
  }

  /** Its buttons again (moved between a dock tab and a Dataset tab). */
  refresh(): void {
    this.show(this.state, this.statusText);
  }

  dispose(): void {
    // Its dock tab closed to move it into a Dataset tab: it goes on there.
    if (this.moving) return;
    if (this.disposed) return;
    this.disposed = true;
    if (this.state === "running" || this.state === "queued") this.stop();
    this.jobs.forget(this.id);
    super.dispose();
  }

  /** Its tab has closed: what the job does after that writes nowhere. */
  private disposed = false;
}

/** A shell of its own ("New terminal"): its commands wait for a slot like jobs. */
class ShellTab extends TermView {
  readonly title = "Shell";
  private readonly shell: Shell;

  constructor(jobs: Jobs, id: string, line?: string) {
    let shell: Shell | undefined;
    super(jobs, id, () => shell?.cwd ?? "/data");
    this.screen.classList.add("shell-screen");
    this.element.append(this.screen, touchKeys(this.term));
    const host: ShellHost = {
      run: (args, cwd) => this.gated(args, cwd),
      open: (path) => jobs.host.open(path),
      example: () => jobs.host.example(),
      busy: () => {},
    };
    shell = this.shell = new Shell(this.term, jobs.host.vfs, host);
    if (line) this.shell.execute(line);
    else this.shell.showPrompt();
  }

  /** A process that starts once a slot is free. */
  private gated(args: string[], cwd: string): Running {
    const label = `${this.title}: qsmxt ${args[0] ?? ""}`.trim();
    let process: QsmxtProcess | undefined;
    let killed = false;
    const pending: Uint8Array[] = [];
    let release: (() => void) | undefined;
    const slot = this.jobs.acquire(label, (holders) => {
      this.term.write(`\x1b[2mWaiting for ${holders.map((h) => `"${h}"`).join(", ")} to finish (one QSMxT job runs at a time besides the main terminal)…${RESET}\r\n`);
    });
    let resolveEarly: (code: number) => void = () => {};
    const early = new Promise<number>((resolve) => { resolveEarly = resolve; });
    const started = slot.ready.then(async (free) => {
      release = free;
      if (killed) return 130;
      const follower = this.jobs.host.follower();
      try {
        process = this.jobs.host.start(args, cwd, (_fd, data) => this.term.write(data), () => [this.term.cols, this.term.rows], (json) => follower.event(json));
      } catch (error) {
        this.term.write(`\x1b[31mqsmxt could not start: ${error instanceof RangeError ? "the browser could not reserve memory for it (each QSMxT can use up to 4 GB)" : error}${RESET}\r\n`);
        return 1;
      }
      for (const data of pending.splice(0)) process.writeStdin(data);
      const code = await process.exited;
      this.jobs.host.exited(process, follower.emitted);
      return code;
    }).finally(() => release?.());
    return {
      writeStdin: (data) => (process ? process.writeStdin(data) : pending.push(data)),
      send: (json) => process?.send(json),
      kill: () => {
        killed = true;
        slot.cancel();
        if (process) process.kill();
        else resolveEarly(130);
      },
      exited: Promise.race([started, early]),
    };
  }

  async confirmClose(): Promise<boolean> {
    if (!this.shell.busy) return true;
    return stopAndClose("the shell tab", this.shell.current, () => this.shell.stop(), (line) => void this.jobs.run(line));
  }

  dispose(): void {
    this.shell.stop();
    super.dispose();
  }
}

/** A real shell on the server (qsmxt web --shell full): the terminal is the process's. */
class RealShellTab extends TermView {
  private readonly process: QsmxtProcess;

  constructor(jobs: Jobs, id: string) {
    super(jobs, id, () => "/data");
    this.element.append(this.screen, touchKeys(this.term));
    this.process = jobs.host.startShell!((_fd, data) => this.term.write(data), () => [this.term.cols, this.term.rows]);
    this.term.onData((text) => this.process.writeStdin(new TextEncoder().encode(text)));
    void this.process.exited.then((code) => this.term.write(`\r\n\x1b[2m[the shell ended${code ? ` with ${code}` : ""}]${RESET}\r\n`));
  }

  dispose(): void {
    this.process.kill();
    super.dispose();
  }
}
