/**
 * `qsmxt mask preview`, kept running out of sight: one JSON request a line on its stdin, one
 * JSON answer a line on its stdout (see QSMxT's src/commands/mask_preview.rs). QSMxT does every
 * computation (the mask, its statistics, the histogram, the command); this only talks to it.
 * Requests go one at a time, and while one runs only the newest waiting one is kept, so a
 * dragged slider never queues up stale masks.
 */

/** QSMxT's mask schema (`qsmxt_engine::schema::mask_schema`): the part the page reads. */
export interface MaskSchema {
  inputs: { value: string; label: string; help: string }[];
}

/** A configuration's `[masking]`, as QSMxT writes it. */
export type Masking = Record<string, unknown> & { inhomogeneity_correction: boolean };

export interface Ready {
  event: "ready";
  runs: string[];
  run: string;
  schema: MaskSchema;
  masking: Masking;
  command: string;
  custom_mask: string;
  custom_mask_tool: string;
}

export interface Histogram {
  min: number;
  max: number;
  low: number;
  high: number;
  counts: number[];
  /** The percentile threshold's value at 0, 0.1, …, 100. */
  percentiles: number[];
  otsu: number;
}

export interface MaskStats {
  voxels: number;
  volume_ml: number;
  fraction: number;
  islands: number;
  largest_island: number;
  holes: number;
  hole_voxels: number;
  slices: number[];
  slice_voxels: number;
}

export type Upto = "recipe" | { section: { index: number; ops: number } };

export interface PreviewRequest {
  run?: string;
  /** The whole configuration (the TUI's, from `tui_mask`), in place of the one the server started with. */
  settings?: unknown;
  flags?: string[];
  masking?: unknown;
  upto?: Upto;
  mask?: string;
  image?: string;
  config?: string;
}

export interface Preview {
  id: number;
  ok: true;
  run: string;
  input: string;
  dims: [number, number, number];
  voxel_size_mm: [number, number, number];
  stats: MaskStats;
  scanner_masked_removed: number;
  threshold: number | null;
  image_changed: boolean;
  histogram: Histogram | null;
  masking: Masking;
  command: string;
  /** The command's words, unquoted. */
  args: string[];
  custom_mask: string;
  custom_mask_tool: string;
  seconds: number;
}

interface Failed {
  id?: number;
  ok: false;
  error: string;
}

/** Starts `qsmxt <args>` out of sight: lines it prints go to `line`; its stdin is `write`. */
export type Spawn = (args: string[], line: (fd: number, text: string) => void) => {
  write(text: string): void;
  kill(): void;
  exited: Promise<number>;
};

export class MaskServer {
  readonly ready: Promise<Ready>;
  private readonly process: ReturnType<Spawn>;
  private resolveReady!: (ready: Ready) => void;
  private rejectReady!: (error: Error) => void;
  private nextId = 1;
  private busy: { id: number; resolve: (p: Preview) => void; reject: (e: Error) => void } | undefined;
  private waiting: { request: PreviewRequest; resolve: (p: Preview) => void; reject: (e: Error) => void } | undefined;
  private log: string[] = [];
  private closed = false;

  constructor(spawn: Spawn, args: string[]) {
    this.ready = new Promise((resolve, reject) => {
      this.resolveReady = resolve;
      this.rejectReady = reject;
    });
    this.process = spawn(["mask", "preview", ...args], (fd, text) => (fd === 1 ? this.answer(text) : this.logLine(text)));
    void this.process.exited.then((code) => {
      this.closed = true;
      const why = new Error(this.log.filter((l) => /ERROR|error/.test(l)).pop()?.replace(/^\[\w+\s+[\w:]+\]\s*/, "")
        ?? `qsmxt mask preview stopped (exit code ${code})`);
      this.rejectReady(why);
      this.busy?.reject(why);
      this.waiting?.reject(why);
      this.busy = this.waiting = undefined;
    });
  }

  /** Whether a newer request is waiting for the one running. */
  get hasWaiting(): boolean {
    return !!this.waiting;
  }

  /** The last lines QSMxT logged. */
  get recentLog(): string[] {
    return this.log.slice(-20);
  }

  /**
   * Previews `request`. While another preview runs, this one waits; a newer request replaces
   * it, and the replaced one is rejected with `superseded`.
   */
  preview(request: PreviewRequest): Promise<Preview> {
    if (this.closed) return Promise.reject(new Error("qsmxt mask preview has stopped"));
    return new Promise((resolve, reject) => {
      if (!this.busy) return this.send(request, resolve, reject);
      this.waiting?.reject(new Superseded());
      this.waiting = { request, resolve, reject };
    });
  }

  close(): void {
    this.closed = true;
    this.process.kill();
  }

  private send(request: PreviewRequest, resolve: (p: Preview) => void, reject: (e: Error) => void): void {
    const id = this.nextId++;
    this.busy = { id, resolve, reject };
    this.process.write(`${JSON.stringify({ id, ...request })}\n`);
  }

  private logLine(text: string): void {
    this.log.push(text);
    if (this.log.length > 200) this.log.splice(0, 100);
  }

  private answer(text: string): void {
    let message: Ready | Preview | Failed;
    try {
      message = JSON.parse(text) as Ready | Preview | Failed;
    } catch {
      this.logLine(text);
      return;
    }
    if ("event" in message) {
      this.resolveReady(message);
      return;
    }
    const busy = this.busy;
    if (!busy || (message.id !== undefined && message.id !== busy.id)) return;
    this.busy = undefined;
    if (message.ok) busy.resolve(message);
    else busy.reject(new Error(message.error));
    const next = this.waiting;
    this.waiting = undefined;
    if (next) this.send(next.request, next.resolve, next.reject);
  }
}

/** A preview a newer one replaced before it ran. */
export class Superseded extends Error {
  constructor() {
    super("superseded");
  }
}
