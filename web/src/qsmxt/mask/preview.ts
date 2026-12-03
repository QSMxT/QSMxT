/**
 * The Mask preview panel: NiiVue beside the TUI, showing the mask the TUI's Masking section holds.
 * The TUI is where the mask is edited; this panel follows it (tuilink.ts). Each `tui_mask` event
 * carries the TUI's whole configuration; the panel previews it with `qsmxt mask preview` (kept
 * running, so the expensive bases such as BET or a DL mask are kept between previews) when the
 * TUI asks (its Preview mask button), on every change while its Live box is ticked, or after a change made
 * here. What the preview found goes back to the TUI (`mask_stats`), which shows it next to the
 * settings; a failure goes to the TUI's footer (`mask_error`).
 *
 * The panel keeps the visual tools a terminal cannot offer: filled or outlined mask and its
 * opacity, the histogram whose threshold line can be dragged (the new value is set in the TUI,
 * which stays the source of truth), the per-slice coverage (click to go to a slice), pin and
 * compare (Dice, flicker), and painting a mask by hand, which the TUI is told to use
 * (`--use-custom-masks`).
 */
import { CustomMaskButton } from "../custommasks.ts";
import { toast } from "../../app/ui.ts";
import type { View } from "../../app/viewers.ts";
import type { TuiMask, TuiMessage } from "../tuilink.ts";
import type { Vfs } from "../vfs.ts";
import { CoverageChart, HistogramChart, short } from "./charts.ts";
import { MaskServer, Superseded, type Histogram, type Preview, type Ready, type Spawn } from "./server.ts";
import { MaskViewer, withVoxels, type CompareView } from "./viewer.ts";
import { MaskControl } from "../maskcontrol.ts";
import "./mask.css";

export interface MaskPreviewHost {
  vfs: Vfs;
  spawn: Spawn;
  /** Hands the running TUI a message; false when no TUI is running. */
  sendTui(message: TuiMessage): boolean;
  /** A file just written, read from where it is (qsmxt web's server), not this page's copy. */
  readFresh?(path: string): Promise<Uint8Array>;
  /** Opens (or focuses) the TUI on its Masking section. */
  editInTui(bidsDir: string | undefined): void;
  /** The BIDS datasets ready in /data, to offer while the TUI has none. */
  datasets(): string[];
  /** Fetches the example dataset. */
  getExample(): void;
  /** What the custom masks' list needs (custommasks.ts). */
  masks?: import("../custommasks.ts").CustomMaskHost;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

function action(label: string, title: string, run: () => void, className = ""): HTMLButtonElement {
  const b = el("button", className, label);
  b.type = "button";
  b.title = title;
  b.addEventListener("click", run);
  return b;
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** The recipe in a line: the sections (and how they combine), then the steps after combining. */
export function recipeText(m: TuiMask): string {
  const sections = m.mask ?? [];
  if (!sections.length) return "no mask";
  let text = sections.join(m.combine === "and" ? " ∩ " : " ∪ ");
  if (m.refine?.length) text += ` → ${m.refine.join(", ")}`;
  return text;
}

/** The slow mask methods, by op: what the badge says while one is computed for the first time. */
const SLOW: Record<string, string> = {
  "bet": "Computing the BET brain mask…",
  "hd-bet": "Computing the HD-BET mask… the first time can take ~30 s",
  "mindgrab": "Computing the MindGrab mask… the first time can take ~30 s",
  "rs2-net": "Computing the RS2-Net mask… the first time can take ~30 s",
};

/** The first section's method in a few words: "Otsu threshold", "percentile 66.4", "HD-BET". */
export function methodText(m: TuiMask): string {
  const generator = m.mask?.[0]?.split(",")[1] ?? "";
  const [op, method, value] = generator.split(":");
  if (op === "threshold") {
    if (!method || method === "otsu") return "Otsu threshold";
    if (method === "percentile") return `percentile ${value ?? ""}`.trim();
    if (method === "fixed") return `fixed threshold ${value ?? ""}`.trim();
    return `${method} threshold`;
  }
  return { "bet": "BET", "hd-bet": "HD-BET", "mindgrab": "MindGrab", "rs2-net": "RS2-Net" }[op] ?? (op || "the recipe");
}

let sessions = 0;

export class MaskPreview implements View {
  readonly element = el("div", "mask-preview");
  get niivue() { return this.viewer.nv; }
  private readonly dir = `/tmp/qsmxt-mask/${++sessions}`;
  private readonly viewer = new MaskViewer();
  private readonly histogram: HistogramChart;
  private readonly coverage: CoverageChart;
  private readonly headline = el("div", "mask-headline", "Mask preview");
  /** Over the viewer: what is being computed (with a spinner and the seconds), or why it failed. */
  private readonly badge = el("div", "mask-badge");
  private readonly badgeText = el("span", "mask-badge-text");
  /** In place of the viewer until there is an image. */
  private readonly placeholder = el("div", "mask-placeholder");
  private busySince = 0;
  private busyWhat = "";
  private busyTimer: ReturnType<typeof setInterval> | undefined;
  /** The slow methods computed already in this session (their bases are kept by the server). */
  private readonly computed = new Set<string>();
  private readonly status = el("div", "mask-status", "Waiting for the TUI's mask settings…");
  private readonly stats = el("div", "mask-stats");
  private readonly runSelect = el("select", "mask-run");
  private readonly live = el("input");
  private readonly editButton: HTMLButtonElement;
  private readonly useRecipe: HTMLButtonElement;
  private server: MaskServer | undefined;
  private serverDir = "";
  private serverFilter = "";
  private ready: Ready | undefined;
  private state: TuiMask | undefined;
  private last: Preview | undefined;
  private lastHistogram: Histogram | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private run: string | undefined;
  private preferredRun: string | undefined;
  private imageShown = false;
  private seenRequest = -1;
  /** Events up to this request are older than a message just sent to the TUI: they wait. */
  private holdUpTo: number | undefined;
  private previewedKey: string | undefined;
  /** A change made here: preview once the TUI has it, live or not. */
  private wantNext = false;
  private dragSent = 0;
  private pinnedLabel = "";
  private pinnedStats: Preview["stats"] | undefined;
  private shownVoxels = 0;
  /** Lets go of the pinned mask (set up with the compare tools). */
  private unpin: () => void = () => {};
  private readonly runFilter = el("input", "mask-run-filter");
  private shownEdited = false;
  /** The dataset's masks edited by hand, Open and Remove. */
  private readonly maskList: CustomMaskButton | undefined;

  constructor(private readonly host: MaskPreviewHost) {
    host.vfs.mkdirp(this.dir);
    this.histogram = new HistogramChart((value, done) => this.dragThreshold(value, done));
    this.coverage = new CoverageChart((z) => this.viewer.goToSlice(z));
    this.viewer.onSlice = (z) => this.coverage.mark(z);
    this.editButton = action("Edit mask settings", "The mask is edited in the TUI: open it on its Masking section", () => host.editInTui(this.state?.bids_dir || this.serverDir || undefined), "primary");
    this.useRecipe = action("Use the recipe", "Stop using the mask edited by hand: the TUI's recipe makes the mask again", () => this.tell({ flags: ["--use-custom-masks="] }));
    this.useRecipe.hidden = true;
    if (host.masks) this.maskList = new CustomMaskButton(host.masks, () => this.state?.bids_dir || this.serverDir || undefined);
    this.layout();
  }

  private get maskPath(): string {
    return `${this.dir}/mask.nii`;
  }

  private get imagePath(): string {
    return `${this.dir}/image.nii`;
  }

  shown(): void {
    this.viewer.shown();
    this.histogram.draw();
    this.coverage.draw();
  }

  dispose(): void {
    clearTimeout(this.timer);
    clearInterval(this.busyTimer);
    this.server?.close();
    this.viewer.dispose();
    try {
      this.host.vfs.remove(this.dir);
    } catch {}
  }

  /** Previews this run of the dataset (a run's key), when it has one. */
  preferRun(run: string | undefined): void {
    this.preferredRun = run;
    if (run && this.ready?.runs.includes(run) && run !== this.run) {
      this.run = this.runSelect.value = run;
      this.imageShown = false;
      this.schedule(0);
    }
  }

  /**
   * A message that asks the TUI for a preview (`viewer.preview`) has just gone: events from before
   * it (`request` up to `request`) are not previewed, the one that answers it is.
   */
  awaitRequest(request: number | undefined): void {
    this.holdUpTo = request ?? -1;
    clearTimeout(this.timer);
    this.timerPending = false;
    this.setBusy("Waiting for the TUI's mask settings…");
  }

  /** The TUI's mask settings changed (`tui_mask`): previews when it is due. */
  follow(event: TuiMask): void {
    if (this.holdUpTo !== undefined) {
      if (event.request <= this.holdUpTo) return;
      this.holdUpTo = undefined;
    }
    const before = this.state;
    this.state = event;
    this.live.checked = event.live;
    this.live.disabled = false;
    this.editButton.textContent = event.focus ? "Mask settings are open in the TUI" : "Edit mask settings";
    this.headline.textContent = `Mask: ${recipeText(event)}`;
    this.headline.title = [...(event.mask ?? []).map((s) => `--mask ${s}`), ...(event.refine ?? []).map((s) => `--mask-refine ${s}`)].join(" ");
    const asked = event.request !== this.seenRequest;
    this.seenRequest = event.request;
    // No dataset yet is a normal state: a calm way to choose one, and no preview.
    if (!event.bids_dir) return this.showNoData();
    if (this.element.dataset.state === "empty") this.resetPlaceholder();
    const changed = event.key !== this.previewedKey;
    // While the panel is open, live preview (its Live box) follows every change.
    const due = asked || this.wantNext || (event.live && changed);
    if (!due) {
      if (changed && this.last) this.setStatus("The TUI's mask settings changed: press Preview mask in the TUI (or tick Live) to update", "");
      return;
    }
    // A run of live changes waits for a pause; a request goes at once. Either way the panel says
    // it is updating from now on, so the old mask is not taken for the new one.
    this.setBusy(this.busyText(event));
    this.schedule(!before || asked ? 0 : 150);
  }

  /** The placeholder as it is while the first image loads. */
  private resetPlaceholder(): void {
    this.placeholder.className = "mask-placeholder";
    this.placeholder.replaceChildren(el("span", "mask-spinner"), el("span", "", "Waiting for the TUI's mask settings…"));
    if (this.element.dataset.state === "empty") this.element.dataset.state = "idle";
  }

  /**
   * The TUI has no dataset: not an error. The viewer offers the datasets in /data (or the
   * example), which set the TUI's BIDS directory; nothing is previewed until one is chosen.
   */
  showNoData(): void {
    clearTimeout(this.timer);
    this.timerPending = false;
    this.clearBusy();
    this.element.dataset.state = "empty";
    this.setStatus("No dataset yet: the mask is previewed once the TUI has a BIDS directory.", "");
    const box = el("div", "mask-empty");
    box.append(el("p", "", "The mask preview needs a dataset. Choose one for the TUI:"));
    const actions = el("div", "mask-empty-actions");
    const datasets = this.host.datasets();
    for (const dir of datasets) {
      actions.append(action(`Use ${dir.replace(/^\/data\//, "")}`, `Set the TUI's BIDS directory to ${dir}`,
        () => this.tell({ set: { bids_dir: dir }, section: "masking" }), datasets.length === 1 ? "primary" : ""));
    }
    if (!datasets.length) actions.append(action("Get the example data", "Download the example dataset (a 5-echo 3D GRE scan, about 100 MB)", () => this.host.getExample(), "primary"));
    box.append(actions);
    this.placeholder.className = "mask-placeholder empty";
    this.placeholder.replaceChildren(box);
    this.placeholder.hidden = false;
  }

  /** The datasets in /data changed: the choice offered while there is none is brought up to date. */
  datasetsChanged(): void {
    if (this.element.dataset.state === "empty") this.showNoData();
  }

  /** The TUI has gone: the panel keeps the last preview and offers to open it again. */
  tuiGone(): void {
    if (this.element.dataset.state === "updating" && !this.server) this.clearBusy();
    this.live.disabled = true;
    this.editButton.textContent = "Edit mask settings";
    this.setStatus("The TUI is closed. Edit mask settings opens it again on the Masking section.", "");
  }

  private tell(message: TuiMessage): boolean {
    const sent = this.host.sendTui(message);
    if (!sent) toast("The TUI is not running: Edit mask settings opens it.", "info");
    return sent;
  }

  private setStatus(text: string, kind: "" | "busy" | "failed"): void {
    this.status.className = `mask-status ${kind}`.trim();
    this.status.textContent = text;
  }

  private layout(): void {
    const head = el("div", "mask-head");
    const liveLabel = el("label", "mask-check");
    this.live.type = "checkbox";
    this.live.disabled = true;
    this.live.addEventListener("change", () => {
      if (!this.tell({ viewer: { live: this.live.checked } })) this.live.checked = !this.live.checked;
    });
    liveLabel.title = "Preview every change of the TUI's mask settings while this panel is open";
    liveLabel.append(this.live, " Live");
    this.runSelect.title = "The run whose mask is previewed";
    this.runSelect.hidden = true;
    this.runSelect.addEventListener("change", () => {
      this.run = this.runSelect.value;
      this.imageShown = false;
      this.unpin();
      this.schedule(0);
    });
    this.runFilter.type = "search";
    this.runFilter.placeholder = "Filter runs";
    this.runFilter.hidden = true;
    this.runFilter.addEventListener("input", () => this.fillRuns());
    head.append(this.headline, this.runFilter, this.runSelect, liveLabel, this.editButton);

    const tools = el("div", "mask-tools");
    const mode = el("select");
    mode.title = "Show the mask filled, or only its outline";
    for (const [value, label] of [["fill", "Filled"], ["outline", "Outline"]]) {
      const o = el("option", "", label);
      o.value = value;
      mode.append(o);
    }
    mode.addEventListener("change", () => {
      this.viewer.outline = mode.value === "outline";
      this.viewer.setCompare(this.viewer.compare);
    });
    // Show or hide the mask, and its opacity: the same control as the run view's.
    const control = new MaskControl("qsmxt-preview-mask", { visible: true, opacity: this.viewer.opacity }, () => this.viewer.setOpacity(control.opacity));
    this.viewer.setOpacity(control.opacity);
    tools.append(mode, control.element, ...this.compareTools(), this.editTools());

    const charts = el("div", "mask-charts");
    charts.append(this.histogram.element, this.coverage.element);
    const stage = el("div", "mask-stage");
    this.badge.hidden = true;
    this.badge.setAttribute("role", "status");
    this.badge.setAttribute("aria-live", "polite");
    this.badge.append(el("span", "mask-spinner"), this.badgeText);
    this.resetPlaceholder();
    stage.append(this.viewer.element, this.placeholder, this.badge);
    this.element.dataset.state = "idle";
    this.element.append(head, tools, stage, this.status, this.stats, charts);
  }

  private compareTools(): HTMLElement[] {
    const compare = el("select", "mask-compare");
    compare.title = "Compare with the pinned mask";
    for (const [value, label] of [["current", "This mask"], ["pinned", "Pinned mask"], ["both", "Both (red: this only, cyan: pinned only, yellow: both)"], ["flicker", "Flicker between them"]]) {
      const o = el("option", "", label);
      o.value = value;
      compare.append(o);
    }
    compare.disabled = true;
    compare.addEventListener("change", () => this.viewer.setCompare(compare.value as CompareView));
    const unpin = () => {
      this.viewer.pin(undefined);
      this.pinnedStats = undefined;
      pin.textContent = "Pin";
      compare.disabled = true;
      compare.value = "current";
    };
    // Another run's mask is on another grid (or another head): nothing to compare it with.
    this.unpin = () => {
      if (this.viewer.hasPinned) unpin();
    };
    const pin = action("Pin", "Keep this mask to compare the next ones with", () => {
      const current = this.viewer.currentMask;
      if (!current || !this.last) return;
      if (this.viewer.hasPinned) unpin();
      else {
        this.viewer.pin(current.data);
        this.pinnedStats = this.last.stats;
        this.pinnedLabel = `${this.state ? recipeText(this.state) : ""} · ${this.last.run}`;
        pin.textContent = "Unpin";
        compare.disabled = false;
        compare.value = "both";
        this.viewer.setCompare("both");
      }
      this.showStats();
    });
    return [pin, compare];
  }

  private editTools(): HTMLElement {
    const box = el("span", "mask-edit");
    const paint = action("Paint", "Paint mask voxels by hand (draw on a slice)", () => void this.viewer.startEditing(1));
    const erase = action("Erase", "Erase mask voxels by hand", () => void this.viewer.startEditing(0));
    const undo = action("Undo", "Undo the last stroke", () => this.viewer.undoEdit());
    const save = action("Save and use", "Save the edited mask and have the TUI use it (--use-custom-masks)", () => void this.saveEdits());
    const cancel = action("Cancel", "Drop the edits", () => this.viewer.stopEditing());
    box.append(paint, erase, undo, save, cancel, this.useRecipe);
    if (this.maskList) box.append(this.maskList.element);
    return box;
  }

  /** Previews after `delay` ms of quiet (the server drops stale requests in any case). */
  private schedule(delay: number): void {
    clearTimeout(this.timer);
    this.timerPending = true;
    this.timer = setTimeout(() => {
      this.timerPending = false;
      void this.preview();
    }, delay);
  }

  /** A preview is scheduled and has not started. */
  private timerPending = false;

  /** The run list, filtered by the filter box (shown when there are more than 8 runs). */
  private fillRuns(): void {
    const runs = this.ready?.runs ?? [];
    const filter = this.runFilter.value.toLowerCase();
    this.runSelect.replaceChildren(...runs.filter((r) => !filter || r.toLowerCase().includes(filter) || r === this.run).map((run) => {
      const o = el("option", "", run);
      o.value = run;
      return o;
    }));
    this.runSelect.value = this.run ?? "";
  }

  /**
   * The preview server for `dir` and the TUI's run selection (`include`/`exclude`), started
   * (again) when either changes: it lists only the runs the TUI would run.
   */
  private async serverFor(dir: string, include?: string[] | null, exclude?: string[] | null): Promise<MaskServer> {
    const filter = JSON.stringify([include ?? null, exclude ?? null]);
    if (this.server && this.serverDir === dir && this.serverFilter === filter) {
      await this.server.ready;
      return this.server;
    }
    this.serverFilter = filter;
    this.unpin();
    this.server?.close();
    this.serverDir = dir;
    this.ready = undefined;
    this.imageShown = false;
    this.last = undefined;
    this.placeholder.hidden = false;
    this.setStatus(`Starting qsmxt mask preview on ${dir}…`, "busy");
    const selection = [...(include?.length ? ["--include", ...include] : []), ...(exclude?.length ? ["--exclude", ...exclude] : [])];
    this.server = new MaskServer(this.host.spawn, [dir, "--work-dir", `${this.dir}/work`, ...selection]);
    const server = this.server;
    const ready = await server.ready;
    // Another dataset's preview started meanwhile: this one is superseded, not failed.
    if (this.server !== server || this.serverDir !== dir) throw new Superseded();
    this.ready = ready;
    this.run = ready.runs.includes(this.preferredRun ?? "") ? this.preferredRun : ready.run;
    this.fillRuns();
    this.runSelect.hidden = ready.runs.length < 2;
    this.runFilter.hidden = ready.runs.length <= 8;
    return this.server;
  }

  /** What the next preview of `m` computes, in words. */
  private busyText(m: TuiMask): string {
    if (!this.imageShown) return "Reading the run's echoes and building the mask… the first preview takes longest";
    const ops = new Set((m.mask ?? []).map((s) => s.split(",")[1]?.split(":")[0] ?? ""));
    for (const op of ops) if (SLOW[op] && !this.computed.has(op)) return SLOW[op];
    return `Updating mask preview… (${methodText(m)})`;
  }

  /** The updating state: the overlay dimmed, the badge with a spinner (and the seconds past 2 s). */
  private setBusy(what: string): void {
    if (this.element.dataset.state !== "updating") this.busySince = performance.now();
    this.busyWhat = what;
    this.element.dataset.state = "updating";
    this.element.classList.add("updating");
    this.element.classList.remove("failed");
    this.badge.hidden = false;
    this.badge.className = "mask-badge";
    this.renderBusy();
    if (!this.busyTimer) this.busyTimer = setInterval(() => this.renderBusy(), 500);
  }

  private renderBusy(): void {
    const seconds = (performance.now() - this.busySince) / 1000;
    this.badgeText.textContent = seconds >= 2 ? `${this.busyWhat} · ${Math.floor(seconds)} s` : this.busyWhat;
  }

  /** Done: the badge goes, or shows `error`. */
  private clearBusy(error?: string): void {
    clearInterval(this.busyTimer);
    this.busyTimer = undefined;
    this.element.classList.remove("updating");
    this.element.classList.toggle("failed", !!error);
    this.element.dataset.state = error ? "error" : "idle";
    this.badge.hidden = !error;
    this.badge.className = error ? "mask-badge error" : "mask-badge";
    if (error) this.badgeText.textContent = `⚠ ${error}`;
  }

  private fail(text: string): void {
    this.setStatus(text, "failed");
    this.clearBusy(text);
    this.host.sendTui({ mask_error: text });
  }

  private async preview(): Promise<void> {
    const state = this.state;
    if (!state) return;
    this.wantNext = false;
    this.previewedKey = state.key;
    if (state.error) return this.fail(`the TUI's settings make no configuration: ${state.error}`);
    if (!state.bids_dir) return this.showNoData();
    this.host.sendTui({ viewer: { busy: true } });
    this.setBusy(this.busyText(state));
    let result: Preview;
    try {
      const server = await this.serverFor(state.bids_dir, state.include, state.exclude);
      this.setStatus(this.last ? "Updating the mask…" : "Reading the run's echoes and building the mask (the first preview takes longest)…", "busy");
      result = await server.preview({
        run: this.run, settings: state.config, upto: "recipe",
        mask: this.maskPath, image: this.imageShown ? undefined : this.imagePath,
      });
    } catch (error) {
      // A newer change replaced this one: still updating, for that one.
      if (error instanceof Superseded) return;
      return this.fail(errorText(error));
    }
    if (this.state?.bids_dir !== state.bids_dir) return;
    for (const s of state.mask ?? []) {
      const op = s.split(",")[1]?.split(":")[0] ?? "";
      if (SLOW[op]) this.computed.add(op);
    }
    this.last = result;
    const vfs = this.host.vfs;
    // Natively the files come from the server: here once its change notice has (a moment).
    const there = async (path: string) => {
      for (let i = 0; i < 40 && !vfs.exists(path); i++) await new Promise((r) => setTimeout(r, 50));
      return vfs.exists(path);
    };
    // (With qsmxt web, straight from the server: just written, they may not be here yet.)
    const read = async (path: string) => (this.host.readFresh ? this.host.readFresh(path) : (await there(path), (await vfs.load(path)).slice()));
    const mask = await read(this.maskPath);
    if (result.image_changed && (this.host.readFresh || await there(this.imagePath))) {
      await this.viewer.setImage(await read(this.imagePath), mask);
      this.imageShown = true;
    } else this.viewer.setMask(mask);
    // The mask edited by hand replaces the recipe's in the run when the TUI says to use it.
    const tool = state.config?.masking?.custom_mask_tool;
    const edited = !!tool && (tool === "*" || tool === result.custom_mask_tool) && vfs.exists(result.custom_mask);
    if (edited) this.viewer.setMask((await vfs.load(result.custom_mask)).slice());
    this.useRecipe.hidden = !tool;
    const voxels = edited ? (this.viewer.currentMask?.data.reduce((n, v) => n + (v ? 1 : 0), 0) ?? 0) : result.stats.voxels;
    const volume = edited ? voxels * result.voxel_size_mm.reduce((a, b) => a * b, 1) / 1000 : result.stats.volume_ml;
    this.shownVoxels = voxels;
    this.shownEdited = edited;
    if (result.histogram) this.lastHistogram = result.histogram;
    const inputLabel = this.ready?.schema.inputs.find((i) => i.value === result.input)?.label ?? result.input;
    this.histogram.set(result.histogram ?? undefined, result.threshold, inputLabel);
    this.coverage.set(result.stats.slices, result.stats.slice_voxels);
    this.setStatus(`${result.run} · ${inputLabel} · ${edited ? "the mask edited by hand" : "the TUI's recipe"} · ${result.seconds.toFixed(2)} s`, "");
    this.showStats(volume);
    this.placeholder.hidden = this.imageShown;
    // A newer change waiting (or debouncing) keeps the panel updating, without a flash between.
    if (!this.timerPending && !this.server?.hasWaiting) this.clearBusy();
    this.host.sendTui({
      mask_stats: {
        run: result.run,
        voxels, volume_ml: volume, key: state.key ?? "", edited, threshold: edited ? null : result.threshold,
        ...(edited ? {} : { pieces: result.stats.islands, holes: result.stats.holes }),
      },
    });
  }

  private showStats(volume?: number): void {
    const p = this.last;
    if (!p) return;
    const s = p.stats;
    const ml = volume ?? (this.shownEdited ? this.shownVoxels * p.voxel_size_mm.reduce((a, b) => a * b, 1) / 1000 : s.volume_ml);
    const items: [string, string, string][] = [
      ["Volume", `${ml.toFixed(1)} mL`, `${this.shownVoxels.toLocaleString()} voxels at ${p.voxel_size_mm.map((v) => +v.toFixed(2)).join(" × ")} mm`],
    ];
    if (!this.shownEdited) {
      items.push(
        ["Pieces", String(s.islands), s.islands > 1 ? `The largest holds ${(100 * s.largest_island / Math.max(1, s.voxels)).toFixed(1)} % of the mask: add Largest component to keep only it` : "One connected piece"],
        ["Holes", String(s.holes), s.holes ? `${s.hole_voxels.toLocaleString()} voxels enclosed by the mask: Fill holes closes them` : "No enclosed holes"],
      );
      if (p.threshold !== null) items.push(["Threshold", short(p.threshold), "The threshold the first section's method used"]);
    }
    if (p.scanner_masked_removed) items.push(["No phase", p.scanner_masked_removed.toLocaleString(), "Voxels left out where the scanner wrote no phase"]);
    const pinned = this.pinnedStats;
    const current = this.viewer.currentMask?.data;
    if (pinned && current) {
      const b = this.viewer.pinnedMask;
      let both = 0;
      if (b) for (let i = 0; i < current.length; i++) if (current[i] && b[i]) both++;
      const dice = (2 * both) / Math.max(1, this.shownVoxels + pinned.voxels);
      items.push(["vs pinned", `Dice ${dice.toFixed(3)}`,
        `Only in this mask: ${(this.shownVoxels - both).toLocaleString()} voxels; only in the pinned one: ${(pinned.voxels - both).toLocaleString()}. Pinned: ${this.pinnedLabel}`]);
      this.coverage.set(s.slices, s.slice_voxels, pinned.slices);
    }
    this.stats.replaceChildren(...items.map(([label, value, help]) => {
      const item = el("span", "mask-stat");
      item.title = help;
      item.append(el("span", "muted", label), el("strong", "", value));
      return item;
    }));
  }

  /** The threshold line dragged on the histogram: the first section's threshold, set in the TUI. */
  private dragThreshold(value: number, done: boolean): void {
    const sections = this.state?.mask;
    if (!sections?.length) return;
    const parts = sections[0].split(",");
    const generator = parts[1] ?? "";
    let next: string;
    const percentiles = this.lastHistogram?.percentiles;
    if (generator.startsWith("threshold:percentile") && percentiles) {
      let i = percentiles.findIndex((v) => v >= value);
      if (i < 0) i = percentiles.length - 1;
      next = `threshold:percentile:${(i / 10).toFixed(1)}`;
    } else if (generator.startsWith("threshold:fixed") || generator === "threshold" || generator.startsWith("threshold:otsu")) {
      next = `threshold:fixed:${Number(value.toPrecision(4))}`;
      if (done && !generator.startsWith("threshold:fixed")) toast("The first section now uses a fixed threshold (the value dragged) in place of Otsu's.", "info");
    } else {
      if (done) toast("The first section's method is not a threshold: choose a threshold in the TUI to set it here.", "info");
      return;
    }
    // While dragging, at most a few changes a second; the last one always goes.
    const now = performance.now();
    if (!done && now - this.dragSent < 150) return;
    this.dragSent = now;
    parts[1] = next;
    this.wantNext = true;
    this.tell({ set_mask: { sections: [parts.join(","), ...sections.slice(1)] } });
  }

  private async saveEdits(): Promise<void> {
    const drawn = await this.viewer.finishEditing();
    const current = this.viewer.currentMask;
    if (!drawn || !current || !this.last) return toast("Paint or erase first, then save.", "info");
    const path = this.last.custom_mask;
    this.host.vfs.mkdirp(path.split("/").slice(0, -1).join("/"));
    const file = withVoxels(current.file, drawn);
    this.host.vfs.writeFile(path, file);
    this.viewer.setMask(file);
    this.wantNext = true;
    if (this.tell({ flags: ["--use-custom-masks", this.last.custom_mask_tool] })) {
      const others = (this.ready?.runs.length ?? 1) > 1 ? "; the other runs use the recipe" : "";
      toast(`Saved the edited mask for ${this.last.run} only${others}. The TUI now uses it (--use-custom-masks ${this.last.custom_mask_tool}).`, "info");
      this.maskList?.render();
    }
  }
}
