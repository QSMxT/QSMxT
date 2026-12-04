/**
 * The page's guidance: badges on what the explorer recognised, context menus whose actions run
 * real `qsmxt` commands in the terminal (so they can be seen and copied), and the Welcome and
 * Datasets cards' status and actions. Every decision about the data is QSMxT's (see recognise.ts);
 * the page only offers its commands.
 */
import { datasetOf } from "./datamodel.ts";
import type { Badge, MenuItem } from "../app/explorer.ts";
import type { Entry } from "../app/files.ts";
import { bidsSummary, dicomSummary, looseNifti, niftiCounts, niftiOf, niftiTarget, subjectFolders, type Found, type Recogniser } from "./recognise.ts";
import { niftiRole } from "./outputs.ts";
import type { RunState } from "../model/types.ts";
import type { TuiState } from "./tuilink.ts";
import type { DirNode, Vfs } from "./vfs.ts";


export interface GuideHost {
  vfs: Vfs;
  recogniser: Recogniser;
  /** Runs `line` in a job tab of its own (jobs.ts); its exit code, or undefined when it did not run. */
  command(line: string): Promise<number | undefined>;
  /** Chooses settings for `dir` in the TUI: the running one, or a new `qsmxt tui <dir>`. */
  tui(dir: string): void;
  /** Opens a file: text in the editor, or (`"view"`) rendered. */
  openFile(path: string, mode?: boolean | "edit" | "view"): void;
  overlay(path: string): void;
  metadata(path: string): void;
  download(dir: string): void;
  showRun(): void;
  /** Opens the results view of a derivatives folder (`…/derivatives/qsmxt`). */
  viewResults(deriv: string): void;
  /** Opens the BIDS builder on these NIfTI images, to write the dataset at `target`. */
  buildBids(files: string[], target: string): void;
  /**
   * Creates a BIDS dataset in the TUI: its NIfTI or DICOM mode with these inputs (images or
   * folders) and `target` as the output, scanned and ready to check and convert.
   */
  createBids(from: "nifti" | "dicom", inputs: string[], target: string): void;
  /** The one-step DICOM conversion (`line`), with the dicompare report offered first. */
  convertDicom?(dicomDir: string, target: string, line: string): void;
  /** Run pipeline…: the pipelines menu for `bids`, at `anchor` (pipelines.ts). */
  runPipeline?(bids: string, anchor?: HTMLElement): void;
  /** A dataset's problems: the Dataset view, its table on the runs with problems. */
  viewProblems?(bids: string): void;
  /** View dataset: its runs' inputs (datasetview.ts), or one run's. */
  viewDataset?(bids: string, run?: string): void;
  /** Runs `runs` of a run again, with the same settings (main.ts). */
  rerun?(state: RunState, runs: string[]): void;
  /** Deletes a recognised dataset or results folder, asking first (main.ts). */
  deleteData?(path: string): void;
}

/** A word that the line shell reads back as itself. */
export function quote(word: string): string {
  return /^[\w./@=+:,-]+$/.test(word) ? word : `'${word.replace(/'/g, "'\\''")}'`;
}

/** QSM presets: a name, and the explicit flags they stand for. */
export const PRESETS: [string, string[]][] = [
  ["fast · RTS", ["--qsm-algorithm", "rts"]],
  ["QSMxT defaults", []],
  ["with R2* and SWI", ["--do-r2starmap", "--do-swi"]],
];

export function runQsm(dir: string, flags: string[]): string {
  return ["qsmxt", "run", quote(dir), ...flags].join(" ");
}


function bidsTarget(vfs: Vfs, dicomDir: string): string {
  let target = `${dicomDir}-bids`;
  for (let i = 2; vfs.exists(target) && !vfs.exists(`${target}/dataset_description.json`); i++) target = `${dicomDir}-bids-${i}`;
  return target;
}

function convert(dicomDir: string, target: string): string {
  return ["qsmxt", "dicom-convert", quote(dicomDir), quote(target)].join(" ");
}


export interface CardAction {
  label: string;
  /** `anchor`: the button or menu item it was chosen from (a menu opens there). */
  run: (anchor?: HTMLElement) => void;
  primary?: boolean;
  /** Only in the card's ⋯ menu, not as a button. */
  menuOnly?: boolean;
  /** Removes something (red, last, after a separator; the card's trash icon). */
  danger?: boolean;
}

/** A recognised item as the Welcome tab shows it. */
export interface DataCard {
  path: string;
  kind: string;
  detail: string;
  tone: "ok" | "warn" | "busy" | "info";
  actions: CardAction[];
  /** The status line, clickable (problems: the full report). */
  details?: () => void;
}

/** How many subject subfolders a loose-NIfTI folder has (0: its images are its own). */
/** The folder that holds every path (a path itself when there is one). */
function commonParent(paths: string[]): string {
  const split = paths.map((p) => p.split("/"));
  const parts: string[] = [];
  for (let i = 0; split.every((s) => i < s.length - 1 && s[i] === split[0][i]); i++) parts.push(split[0][i]);
  return paths.length === 1 ? paths[0] : parts.join("/") || "/data";
}

function subjectCount(vfs: Vfs, path: string): number {
  const dir = vfs.lookup(path);
  if (dir?.kind !== "dir" || !subjectFolders(dir, path)) return 0;
  return [...dir.children.values()].filter((n) => n.kind === "dir").length;
}

function name(path: string): string {
  return path.replace(/^\/data\/?/, "") || "/data";
}

export class Guide {
  /** What the running TUI has chosen (tuilink.ts); undefined when no TUI runs. */
  private tuiState: TuiState | undefined;

  constructor(private readonly host: GuideHost) {}

  private abs(entry: Entry): string {
    return `/data/${entry.path}`;
  }

  badge(entry: Entry): Badge | undefined {
    const abs = this.abs(entry);
    if (!entry.dir) {
      if (!/\.nii(\.gz)?$/i.test(entry.name)) return undefined;
      const role = niftiRole(this.host.vfs, abs);
      return role ? { text: role, tone: "info", title: `Looks like a ${role} image (from its name and sidecar)` } : undefined;
    }
    const found = this.host.recogniser.found.get(abs);
    // A folder being downloaded or uploaded, from its first moment.
    const writing = this.host.recogniser.pendingAt(abs);
    if (writing) return { text: this.host.recogniser.busyWord, tone: "busy", title: writing.label };
    if (!found) return undefined;
    if (found.kind !== "results" && found.status === "arriving") {
      return { text: this.host.recogniser.busyWord, tone: "busy", title: "Files are still being written here: QSMxT looks at them once they settle" };
    }
    if (found.kind === "nifti") {
      if (found.status === "checking") return { text: "NIfTI · looking…", tone: "busy", title: "QSMxT is looking at the images" };
      if (found.status === "failed") return undefined;
      const c = niftiCounts(found.report);
      return { text: `Loose NIfTI · ${c.text}?`, tone: "info", title: `Not a BIDS dataset. qsmxt nifti-convert --dry-run guesses ${c.text}; right-click → Create BIDS dataset…` };
    }
    if (found.kind === "results") return { text: "QSMxT results", tone: "ok", title: "Written by qsmxt run" };
    if (found.status === "checking") return { text: found.kind === "bids" ? "BIDS · checking…" : "DICOM · reading…", tone: "busy", title: "QSMxT is looking at it" };
    if (found.kind === "bids") {
      if (found.status === "failed") return { text: `BIDS · ⚠ ${found.error ?? "not usable"}`, tone: "warn", title: found.report?.problems.join("\n") ?? found.error };
      const r = found.report!;
      return {
        text: `BIDS · ${r.subjects.length} subject${r.subjects.length === 1 ? "" : "s"} · QSM-ready ✓`, tone: "ok",
        title: [`qsmxt validate: ${bidsSummary(r)}`, ...r.runs.map((x) => `${x.key}: ${x.echoes} echoes, TE ${x.echo_times_s.map((t) => +(t * 1000).toFixed(2)).join("/")} ms, ${x.field_strength_t} T${x.magnitude ? "" : ", no magnitude"}`), ...r.problems.map((p) => `⚠ ${p}`)].join("\n"),
      };
    }
    if (found.status === "failed") return { text: `DICOM · ⚠ ${found.error ?? "unreadable"}`, tone: "warn" };
    const r = found.report!;
    return {
      text: `DICOM · ${dicomSummary(r)}`, tone: "ok",
      title: [`qsmxt dicom-convert --dry-run: ${r.series.length} series`, ...r.series.map((s) => `${s.description} [${s.type}] ${s.echoes} echo(es) → ${s.bids_name ?? ""}`), ...r.warnings.map((w) => `⚠ ${w}`)].join("\n"),
    };
  }

  menu(entry: Entry): MenuItem[] {
    const abs = this.abs(entry);
    const h = this.host;
    if (!entry.dir) {
      if (!/\.nii(\.gz)?$/i.test(entry.name)) return [];
      const items: MenuItem[] = [
        ["View", "", () => h.openFile(abs)],
        ["Overlay on…", "", () => h.overlay(abs)],
        ["Show metadata", "", () => h.metadata(abs)],
      ];
      return items;
    }
    const found = h.recogniser.found.get(abs);
    const images = h.vfs.lookup(abs)?.kind === "dir" ? looseNifti(h.vfs.lookup(abs) as DirNode, abs) : [];
    const inDataset = [...h.recogniser.found.values()].some((f) => f.kind !== "nifti" && abs.startsWith(`${f.path}/`));
    if (found?.kind === "nifti" || (!found && images.length && !inDataset)) return [["Create BIDS dataset…", "", () => h.createBids("nifti", [abs], niftiTarget(h.vfs, abs))]];
    if (!found) return [];
    if (found.kind === "results") {
      return [["View results", "", () => h.viewResults(abs)], ["Download results (zip)", "", () => h.download(abs)]];
    }
    if (found.kind === "dicom") {
      const target = bidsTarget(h.vfs, abs);
      return [
        ["Create BIDS dataset…", "", () => h.createBids("dicom", [abs], target)],
        ["Convert to BIDS (as QSMxT classifies it)", "", () => h.convertDicom ? h.convertDicom(abs, target, convert(abs, target)) : void h.command(convert(abs, target))],
      ];
    }
    return [
      ["Open in TUI", "", () => h.tui(abs)],
      ...(h.runPipeline ? [["Run pipeline…", "", () => h.runPipeline?.(abs, document.querySelector<HTMLElement>(`#tree [data-path="${CSS.escape(entry.path)}"]`) ?? undefined)] as MenuItem] : []),
      ...(found.report?.runs.length && h.viewDataset ? [["Open dataset", "", () => h.viewDataset?.(abs)] as MenuItem] : []),
      ...(found.report?.problems.length && h.viewProblems ? [[`Problems (${found.report.problems.length})`, "", () => h.viewProblems?.(abs)] as MenuItem] : []),
    ];
  }

  /**
   * The context menu of several entries: NIfTI images and folders of them, or recognised DICOM
   * folders, to create a BIDS dataset from in the TUI.
   */
  menuMany(entries: Entry[]): MenuItem[] {
    const h = this.host;
    const paths = entries.map((e) => this.abs(e));
    const dicom = paths.filter((p) => h.recogniser.found.get(p)?.kind === "dicom");
    if (dicom.length === paths.length) {
      return [[`Create BIDS dataset from these ${dicom.length} DICOM folders…`, "", () => h.createBids("dicom", dicom, dicom.length === 1 ? bidsTarget(h.vfs, dicom[0]) : niftiTarget(h.vfs, commonParent(dicom)))]];
    }
    const inputs = entries.filter((e) => (e.dir && niftiOf(h.vfs, this.abs(e)).length) || (!e.dir && /\.nii(\.gz)?$/i.test(e.name))).map((e) => this.abs(e));
    if (!inputs.length) return [];
    const images = entries.filter((e) => !e.dir).length;
    const what = images === inputs.length ? `${images} images` : `${inputs.length} items`;
    return [[`Create BIDS dataset from these ${what}…`, "", () => h.createBids("nifti", inputs, niftiTarget(h.vfs, commonParent(inputs)))]];
  }

  /** The BIDS dataset QSMxT recognised that holds the file at `path`. */
  bidsOf(path: string): string | undefined {
    return [...this.host.recogniser.found.values()]
      .filter((f) => f.kind === "bids" && f.status === "done" && path.startsWith(`${f.path}/`))
      .sort((a, b) => b.path.length - a.path.length)[0]?.path;
  }

  /** What a recognised item is, and what can be done with it: the Welcome tab's "Your data" cards. */
  card(f: Found): DataCard {
    const h = this.host;
    const path = name(f.path);
    if (f.kind === "results") {
      const actions: CardAction[] = [
        { label: "View results", run: () => h.viewResults(f.path), primary: true },
        { label: "Download results", run: () => h.download(f.path) },
        ...(h.deleteData ? [{ label: "Delete…", run: () => h.deleteData?.(f.path), danger: true }] : []),
      ];
      // How many of the dataset's runs have finished results here (each leaves a pipeline state).
      // A run that stopped part-way leaves a state too, not "complete": it is not counted.
      const finished = [...h.vfs.walk(`${f.path}/workflow`)].filter(([p, node]) => {
        if (!p.endsWith("/.pipeline_state.json")) return false;
        try {
          return (JSON.parse(new TextDecoder().decode(node.data.subarray(0, node.size))) as { status?: string }).status === "complete";
        } catch {
          return false;
        }
      }).length;
      const dataset = h.recogniser.found.get(datasetOf(f.path));
      const total = dataset?.kind === "bids" ? dataset.report?.runs.length : undefined;
      const detail = finished ? `${total && total > 1 ? `${finished} of ${total} runs` : `${finished} run${finished === 1 ? "" : "s"}`} written by qsmxt run` : "Written by qsmxt run";
      return { path, kind: "QSMxT results", detail, tone: "ok", actions };
    }
    const kind = f.kind === "bids" ? "BIDS dataset" : f.kind === "dicom" ? "DICOM folder" : "Loose NIfTI";
    const remove: CardAction[] = h.deleteData ? [{ label: "Delete…", run: () => h.deleteData?.(f.path), danger: true }] : [];
    if (f.status === "arriving") return { path, kind, detail: h.recogniser.busyWord, tone: "busy", actions: [] };
    if (f.status === "checking") return { path, kind, detail: f.kind === "bids" ? "Checking with qsmxt validate…" : "QSMxT is looking at it…", tone: "busy", actions: [] };
    if (f.kind === "bids") {
      // Its problems in the Dataset view (the runs with problems; the dataset's own above them).
      const problems = f.report?.problems.length ?? 0;
      const details = h.viewProblems ? () => h.viewProblems?.(f.path) : undefined;
      // Open dataset first; the TUI beside it, quieter (the headline only when there is nothing to open).
      const open = !!(f.report?.runs.length && h.viewDataset);
      const actions: CardAction[] = [
        ...(open ? [{ label: "Open dataset", run: () => h.viewDataset?.(f.path), primary: true }] : []),
        { label: this.tuiState?.bids_dir === f.path ? "Back to the TUI" : "Open in TUI", run: () => h.tui(f.path), primary: !open },
        // In the Datasets tab's ⋯ menu; not on Welcome's cards for now.
        ...(f.status !== "failed" && h.runPipeline ? [{ label: "Run pipeline…", run: (anchor?: HTMLElement) => h.runPipeline?.(f.path, anchor), menuOnly: true }] : []),
        ...(problems && details ? [{ label: `Problems (${problems})`, run: details, menuOnly: true }] : []),
        ...remove,
      ];
      if (f.status === "failed") {
        return { path, kind, detail: `⚠ ${problems > 1 ? `${problems} problems` : f.error ?? "not ready for QSM"}${details ? " · Details" : ""}`, tone: "warn", actions, details };
      }
      const some = problems ? ` · ⚠ ${problems} problem${problems === 1 ? "" : "s"}${details ? " · Details" : ""}` : "";
      return { path, kind, detail: `${bidsSummary(f.report) ?? ""} · QSM-ready ✓${some}`, tone: "ok", actions, ...(problems && details ? { details } : {}) };
    }
    if (f.kind === "dicom") {
      if (f.status === "failed") return { path, kind, detail: `⚠ ${f.error ?? "no DICOM series QSMxT can use"}`, tone: "warn", actions: remove };
      const patients = Math.max(0, ...(f.report?.series.map((x) => x.subjects) ?? [0]));
      const series = f.report?.series.length ?? 0;
      const counts = `${patients > 1 ? ` · ${patients} patients` : ""}${series > 1 ? ` · ${series} series` : ""}`;
      return { path, kind, detail: `${f.files} files${counts} · ${dicomSummary(f.report) ?? "DICOM"}`, tone: "ok",
        actions: [{ label: "Create BIDS dataset…", run: () => h.createBids("dicom", [f.path], bidsTarget(h.vfs, f.path)), primary: true },
          ...remove] };
    }
    if (f.status === "failed") return { path, kind, detail: `⚠ ${f.error ?? "no phase images"}`, tone: "warn", actions: remove };
    return { path, kind, detail: niftiCounts(f.report).text, tone: "info",
      actions: [{ label: subjectCount(h.vfs, f.path) ? `Create BIDS dataset from all ${subjectCount(h.vfs, f.path)} subfolders…` : "Create BIDS dataset…", run: () => h.createBids("nifti", [f.path], niftiTarget(h.vfs, f.path)), primary: true },
        ...remove] };
  }

  /** The BIDS datasets ready for QSM. */
  readyDatasets(): string[] {
    return [...this.host.recogniser.found.values()].filter((f) => f.kind === "bids" && f.status === "done").map((f) => f.path);
  }

  /** From the TUI's `tui_state` events, and undefined when it stops. */
  tuiChanged(state: TuiState | undefined): void {
    const before = this.tuiState?.bids_dir;
    this.tuiState = state;
    if (state?.bids_dir !== before) for (const listener of this.tuiListeners) listener();
  }

  private tuiListeners: (() => void)[] = [];

  /** Calls `listener` when the TUI's dataset changes (the Welcome cards' "Back to the TUI"). */
  onTuiChange(listener: () => void): void {
    this.tuiListeners.push(listener);
  }
}
