/**
 * The terminal's command line: a small line shell for running `qsmxt …` (and `ls`, `cd` and a
 * few other file commands) on the page's file system. While a program runs, keystrokes go to its
 * stdin instead, and terminal resizes reach it as `CSI 8 ; rows ; cols t` reports.
 */
import type { Terminal } from "@xterm/xterm";
import { resolvePath, type Vfs } from "./vfs.ts";
import { formatSize } from "../app/files.ts";

export interface Running {
  writeStdin(data: Uint8Array): void;
  /** Queues a message for the program (the TUI's page link, tuilink.ts). */
  send?(json: string): void;
  kill(): void;
  readonly exited: Promise<number>;
}

export interface ShellHost {
  /** Starts `qsmxt` with `args` in `cwd`. */
  run(args: string[], cwd: string): Running;
  open(path: string): void;
  /** Fetches the example dataset. */
  example(): Promise<void>;
  /** Called when a program starts (true) or the prompt comes back (false). */
  busy(running: boolean, args?: string[]): void;
}

/** `qsmxt`'s subcommands, which also run without typing `qsmxt` first. */
const SUBCOMMANDS = new Set(["run", "init", "validate", "dicom-convert", "slurm", "aggregate", "mask", "combine", "unwrap",
  "fieldmap", "bgremove", "invert", "separate", "qsmart", "swi", "segment", "r2star", "t2star", "r2", "r2prime",
  "homogeneity", "resample", "quality-map", "example", "tui", "update", "news"]);

const BOLD = "\x1b[1m";
const DIM = "\x1b[2m";
const RESET = "\x1b[0m";
const encoder = new TextEncoder();

/** Splits a command line into words, with '…', "…" and backslash quoting. */
export function words(line: string): string[] {
  const out: string[] = [];
  let word = "";
  let has = false;
  let quote: string | undefined;
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (quote) {
      if (c === quote) quote = undefined;
      else if (c === "\\" && quote === '"' && i + 1 < line.length) word += line[++i];
      else word += c;
    } else if (c === "'" || c === '"') {
      quote = c;
      has = true;
    } else if (c === "\\" && i + 1 < line.length) {
      word += line[++i];
      has = true;
    } else if (/\s/.test(c)) {
      if (has || word) out.push(word);
      word = "";
      has = false;
    } else {
      word += c;
    }
  }
  if (has || word) out.push(word);
  return out;
}

export class Shell {
  cwd = "/data";
  private line = "";
  private cursor = 0;
  private history: string[] = [];
  private historyAt = 0;
  private running: Running | undefined;
  private runningArgs: string[] = [];
  private lastInterrupt = 0;
  /** A built-in command that takes a while (fetching the example data). */
  private working = false;
  /** Waiting for the prompt to come back: `run`'s callers, and `idle`'s. */
  private waiting: ((code: number) => void)[] = [];
  private lastCode = 0;

  constructor(private readonly term: Terminal, private readonly vfs: Vfs, private readonly host: ShellHost) {
    term.onData((data) => this.input(data));
    term.onResize(({ cols, rows }) => {
      // The browser build's TUI learns its size from a report on its stdin; a native one (qsmxt
      // web) from its terminal, which is resized (native.ts): no report, which it would take as keys.
      if (this.running && this.isTui() && !(this.running as { resizesItself?: boolean }).resizesItself) this.running.writeStdin(encoder.encode(`\x1b[8;${rows};${cols}t`));
    });
  }

  get busy(): boolean {
    return this.running !== undefined || this.working;
  }

  /** Whether the TUI is what is running. */
  get tuiRunning(): boolean {
    return this.running !== undefined && this.isTui();
  }

  /** Hands the running TUI a message (tuilink.ts); false when no TUI is running. */
  sendToTui(message: object): boolean {
    if (!this.running?.send || !this.isTui()) return false;
    this.running.send(JSON.stringify(message));
    return true;
  }

  /** What is running, as typed (without `qsmxt`). */
  get current(): string {
    return this.runningArgs.join(" ");
  }

  private isTui(): boolean {
    return this.runningArgs[0] === "tui";
  }

  /** Resolves when the prompt is back (at once when nothing runs). */
  idle(): Promise<void> {
    if (!this.busy) return Promise.resolve();
    return new Promise((resolve) => this.waiting.push(() => resolve()));
  }

  /** Runs `line` as if typed and resolves with its exit code once the prompt is back. */
  run(line: string): Promise<number> {
    if (this.busy) return Promise.reject(new Error("a command is running"));
    const done = new Promise<number>((resolve) => this.waiting.push(resolve));
    this.execute(line);
    return done;
  }

  private prompt(): string {
    return `${BOLD}\x1b[38;5;69mqsmxt${RESET}:${BOLD}\x1b[38;5;75m${this.cwd}${RESET}$ `;
  }

  private promptWidth(): number {
    return `qsmxt:${this.cwd}$ `.length;
  }

  showPrompt(): void {
    this.line = "";
    this.cursor = 0;
    this.term.write(this.prompt());
    const code = this.lastCode;
    this.lastCode = 0;
    for (const resolve of this.waiting.splice(0)) resolve(code);
  }

  private redraw(): void {
    this.term.write(`\r\x1b[K${this.prompt()}${this.line}`);
    const back = this.line.length - this.cursor;
    if (back > 0) this.term.write(`\x1b[${back}D`);
  }

  /** Types `text` at the prompt, or into the running program. */
  type(text: string): void {
    this.input(text);
  }

  /** Runs `line` as if it were typed, when nothing is running. */
  execute(line: string): void {
    if (this.busy) return;
    this.line = line;
    this.cursor = line.length;
    this.redraw();
    this.enter();
  }

  /** Stops the running program. */
  stop(): void {
    this.running?.kill();
  }

  private input(data: string): void {
    if (this.working) return;
    if (this.running) {
      // Ctrl+C stops a command-line program; the TUI reads it as a key, and a second Ctrl+C
      // within a second stops it too.
      if (data === "\x03" && (!this.isTui() || Date.now() - this.lastInterrupt < 1000)) {
        this.term.write("^C\r\n");
        this.running.kill();
        return;
      }
      if (data === "\x03") this.lastInterrupt = Date.now();
      this.running.writeStdin(encoder.encode(data));
      return;
    }
    // Pasted text and typed keys alike, one sequence at a time.
    for (const match of data.matchAll(/\x1b\[[0-9;]*[A-Za-z~]|\x1bO[A-Za-z]|[\s\S]/g)) this.key(match[0]);
  }

  private key(key: string): void {
    switch (key) {
      case "\r":
        this.enter();
        return;
      case "\n":
        return;
      case "\x7f":
      case "\b":
        if (this.cursor > 0) {
          this.line = this.line.slice(0, this.cursor - 1) + this.line.slice(this.cursor);
          this.cursor--;
          this.redraw();
        }
        return;
      case "\x1b[3~":
        if (this.cursor < this.line.length) {
          this.line = this.line.slice(0, this.cursor) + this.line.slice(this.cursor + 1);
          this.redraw();
        }
        return;
      case "\x03":
        this.term.write("^C\r\n");
        this.showPrompt();
        return;
      case "\x0c":
        this.term.clear();
        this.redraw();
        return;
      case "\x15":
        this.line = this.line.slice(this.cursor);
        this.cursor = 0;
        this.redraw();
        return;
      case "\x01":
      case "\x1b[H":
      case "\x1bOH":
        this.cursor = 0;
        this.redraw();
        return;
      case "\x05":
      case "\x1b[F":
      case "\x1bOF":
        this.cursor = this.line.length;
        this.redraw();
        return;
      case "\x1b[D":
      case "\x1bOD":
        if (this.cursor > 0) { this.cursor--; this.term.write("\x1b[D"); }
        return;
      case "\x1b[C":
      case "\x1bOC":
        if (this.cursor < this.line.length) { this.cursor++; this.term.write("\x1b[C"); }
        return;
      case "\x1b[A":
      case "\x1bOA":
        if (this.historyAt > 0) {
          this.historyAt--;
          this.line = this.history[this.historyAt];
          this.cursor = this.line.length;
          this.redraw();
        }
        return;
      case "\x1b[B":
      case "\x1bOB":
        if (this.historyAt < this.history.length) {
          this.historyAt++;
          this.line = this.history[this.historyAt] ?? "";
          this.cursor = this.line.length;
          this.redraw();
        }
        return;
      case "\t":
        this.complete();
        return;
    }
    if (key.startsWith("\x1b") || key < " ") return;
    this.line = this.line.slice(0, this.cursor) + key + this.line.slice(this.cursor);
    this.cursor += key.length;
    if (this.cursor === this.line.length) this.term.write(key);
    else this.redraw();
  }

  /** Completes the path being typed. */
  private complete(): void {
    const before = this.line.slice(0, this.cursor);
    const start = Math.max(before.lastIndexOf(" ") + 1, 0);
    const partial = before.slice(start);
    const slash = partial.lastIndexOf("/");
    const dirPart = slash >= 0 ? partial.slice(0, slash + 1) : "";
    const prefix = partial.slice(slash + 1);
    const dir = this.vfs.lookup(resolvePath(this.cwd, dirPart || "."));
    if (dir?.kind !== "dir") return;
    const matches = [...dir.children].filter(([name]) => name.startsWith(prefix)).map(([name, node]) => name + (node.kind === "dir" ? "/" : ""));
    if (!matches.length) return;
    let common = matches[0];
    for (const m of matches) while (!m.startsWith(common)) common = common.slice(0, -1);
    if (common.length > prefix.length) {
      const insert = common.slice(prefix.length) + (matches.length === 1 && !common.endsWith("/") ? " " : "");
      this.line = this.line.slice(0, this.cursor) + insert + this.line.slice(this.cursor);
      this.cursor += insert.length;
      this.redraw();
    } else if (matches.length > 1) {
      this.term.write(`\r\n${matches.join("  ")}\r\n`);
      this.redraw();
    }
  }

  private enter(): void {
    const line = this.line.trim();
    this.term.write("\r\n");
    if (line && this.history[this.history.length - 1] !== line) this.history.push(line);
    this.historyAt = this.history.length;
    this.line = "";
    this.cursor = 0;
    if (!line) {
      this.showPrompt();
      return;
    }
    let args: string[];
    try {
      args = words(line);
    } catch {
      args = line.split(/\s+/);
    }
    void this.command(args);
  }

  private print(text = ""): void {
    this.term.write(`${text.replace(/\n/g, "\r\n")}\r\n`);
  }

  private async command(args: string[]): Promise<void> {
    const [name, ...rest] = args;
    try {
      switch (name) {
        case "qsmxt":
          return this.launch(rest.length ? rest : ["--help"]);
        case "help":
          this.help();
          break;
        case "ls":
          this.ls(rest.filter((a) => !a.startsWith("-")));
          break;
        case "cd": {
          const target = resolvePath(this.cwd, rest[0] ?? "/data");
          const node = this.vfs.lookup(target);
          if (node?.kind !== "dir") this.print(`cd: ${rest[0]}: no such directory`);
          else this.cwd = target;
          break;
        }
        case "pwd":
          this.print(this.cwd);
          break;
        case "clear":
          this.term.clear();
          break;
        case "mkdir":
          for (const dir of rest.filter((a) => !a.startsWith("-"))) this.vfs.mkdirp(resolvePath(this.cwd, dir));
          break;
        case "rm":
          for (const path of rest.filter((a) => !a.startsWith("-"))) {
            const abs = resolvePath(this.cwd, path);
            const node = this.vfs.lookup(abs);
            if (!node) this.print(`rm: ${path}: no such file or directory`);
            else if (node.kind === "dir" && !rest.some((a) => /^-[a-z]*r/.test(a))) this.print(`rm: ${path}: is a directory (use rm -r)`);
            else this.vfs.remove(abs);
          }
          break;
        case "mv":
          if (rest.length !== 2) this.print("usage: mv FROM TO");
          else this.vfs.rename(resolvePath(this.cwd, rest[0]), resolvePath(this.cwd, rest[1]));
          break;
        case "cat":
          for (const path of rest) {
            const node = this.vfs.lookup(resolvePath(this.cwd, path));
            if (node?.kind === "file" && node.loaded === false) {
              this.print(`${path}: kept in this browser and not read yet: open it, or run a command on it, first`);
              continue;
            }
            const bytes = this.vfs.readFile(resolvePath(this.cwd, path));
            this.print(new TextDecoder().decode(bytes.subarray(0, 200_000)));
          }
          break;
        case "open":
          for (const path of rest) {
            const abs = resolvePath(this.cwd, path);
            if (!this.vfs.exists(abs)) this.print(`open: ${path}: no such file`);
            else this.host.open(abs);
          }
          break;
        case "example":
          if (rest.length) return this.launch(args);
          this.print(`${DIM}Fetching the example dataset into /data/qsm-example…${RESET}`);
          this.working = true;
          try {
            await this.host.example();
          } finally {
            this.working = false;
          }
          this.print("Done: /data/qsm-example is a BIDS dataset (one subject, 5 echoes).");
          this.print(`Try:  ${BOLD}qsmxt run /data/qsm-example /data/qsm-example-out${RESET}   or   ${BOLD}qsmxt tui${RESET}`);
          break;
        default:
          if (SUBCOMMANDS.has(name)) return this.launch(args);
          this.print(`${name}: not a command here. Type ${BOLD}help${RESET} for what this terminal runs.`);
      }
    } catch (error) {
      this.print(`${name}: ${error instanceof Error ? error.message : error}`);
    }
    this.showPrompt();
  }

  private help(): void {
    this.print(`${BOLD}QSMbly${RESET}: QSMxT in your browser, its qsmxt command line and TUI compiled to WebAssembly.
Files are at /data (the panel on the left), kept in this browser until you clear them there
(Clear stored files); download results you want to keep elsewhere.

  ${BOLD}qsmxt tui${RESET}               the interactive pipeline builder (also just ${BOLD}tui${RESET})
  ${BOLD}qsmxt <command> …${RESET}       any qsmxt command, e.g. ${BOLD}qsmxt invert rts --help${RESET}
                          (the ${BOLD}qsmxt${RESET} may be left out: ${BOLD}invert rts …${RESET})
  ${BOLD}example${RESET}                 fetch a 5-echo GRE example dataset to /data/qsm-example
  ${BOLD}ls cd pwd mkdir rm mv cat${RESET}  file commands
  ${BOLD}open FILE${RESET}               show a file (NIfTI opens in NiiVue)
  ${BOLD}clear${RESET}                   clear the terminal

Ctrl+C stops a running command (press it twice in the TUI). Click a file path to open it.
Not in the browser: qsmxt slurm and qsmxt update.`);
  }

  private ls(paths: string[]): void {
    for (const path of paths.length ? paths : ["."]) {
      const abs = resolvePath(this.cwd, path);
      const node = this.vfs.lookup(abs);
      if (!node) {
        this.print(`ls: ${path}: no such file or directory`);
        continue;
      }
      if (paths.length > 1) this.print(`${path}:`);
      if (node.kind === "file") {
        this.print(`${path}  ${DIM}${formatSize(node.size)}${RESET}`);
        continue;
      }
      const entries = [...node.children].sort(([a], [b]) => a.localeCompare(b));
      for (const [name, child] of entries) {
        if (child.kind === "dir") this.print(`${BOLD}\x1b[38;5;75m${name}/${RESET}`);
        else this.print(`${name}  ${DIM}${formatSize(child.size)}${RESET}`);
      }
    }
  }

  private launch(args: string[]): void {
    let running: Running;
    try {
      running = this.host.run(args, this.cwd);
    } catch (error) {
      this.print(`qsmxt: ${error instanceof Error ? error.message : error}`);
      this.showPrompt();
      return;
    }
    this.running = running;
    this.runningArgs = args;
    this.host.busy(true, args);
    void running.exited.then((code) => {
      // Leave whatever screen and modes the program set.
      const screen = this.term.buffer.active.type === "alternate" ? "\x1b[?1049l" : "";
      this.term.write(`${screen}\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?25h\x1b[0m`, () => {
        if (this.term.buffer.active.cursorX > 0) this.term.write("\r\n");
        if (code !== 0) this.print(`${DIM}[exit ${code}]${RESET}`);
        this.lastCode = code;
        this.running = undefined;
        this.runningArgs = [];
        this.host.busy(false, args);
        this.showPrompt();
      });
    });
  }

  /** Width of the prompt, for callers that place things after it. */
  get promptColumns(): number {
    return this.promptWidth();
  }
}
