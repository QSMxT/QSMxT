/**
 * What the page knows about a dataset's runs beyond the recogniser's reports, read from /data:
 * which runs have QSMxT results (done or failed, from each run's `.pipeline_state.json`), and
 * which have a mask edited by hand (`derivatives/qsmxt-mask`, what `--use-custom-masks qsmxt-mask`
 * reads). Shared by the Datasets sidebar, the Welcome cards, the run view and the QC grid.
 *
 * Results are keyed by dataset, variant and run, so a sweep's variants (each a derivatives folder
 * of its own) can sit beside the plain results without another model.
 */
import type { Vfs } from "./vfs.ts";

export type RunResult = "done" | "failed";

/** Where QSMxT's results for a dataset are: the plain run's folder, or a variant's. */
export interface ResultsSource {
  dataset: string;
  /** Undefined for the plain results (`derivatives/qsmxt`). */
  variant?: string;
  deriv: string;
}

/** A results folder: the plain one (`derivatives/qsmxt`) or a named variant's. */
export const RESULTS_DIR = /\/derivatives\/(qsmxt|qsmxt-variants\/[^/]+)$/;

/** The dataset a results folder belongs to. */
export function datasetOf(deriv: string): string {
  return deriv.replace(RESULTS_DIR, "");
}

/** A results folder's variant (its slug), undefined for the plain results. */
export function variantOf(deriv: string): string | undefined {
  return deriv.match(/\/derivatives\/qsmxt-variants\/([^/]+)$/)?.[1];
}

/** The built-in pipelines' names, by id (QSM.rs's reference pipelines). */
const PIPELINE_NAMES: Record<string, string> = {
  "qsmxt-defaults": "QSMxT defaults", "medi-toolbox": "MEDI toolbox", "sti-suite-ilsqr": "STI Suite · iLSQR",
  "sti-suite-star": "STI Suite · STAR-QSM", qsmart: "QSMART", heidi: "HEIDI package",
  "chi-sep-ilsqr": "χ-separation toolbox · iLSQR", "chi-sep-medi": "χ-separation toolbox · MEDI",
  "chi-sepnet": "χ-separation toolbox · χ-sepnet", decompose: "DECOMPOSE", "uk-biobank": "UK Biobank",
};

/**
 * A variant's name, from its `variant.json`: its pipeline's display name when it is named after
 * one (`--pipeline sti-suite-star`), else the name it was given (else its slug).
 */
export function variantName(vfs: Vfs, deriv: string): string | undefined {
  const slug = variantOf(deriv);
  if (!slug) return undefined;
  try {
    const v = JSON.parse(new TextDecoder().decode(vfs.readFile(`${deriv}/variant.json`))) as { name?: string; base_pipeline?: string };
    const name = v.name || slug;
    return PIPELINE_NAMES[name] ?? (v.base_pipeline && name === slug && name === v.base_pipeline ? PIPELINE_NAMES[v.base_pipeline] : undefined) ?? name;
  } catch {
    return PIPELINE_NAMES[slug] ?? slug;
  }
}

/** The results folders of `bids`: the plain one, then each named variant's (`qsmxt run --variant`). */
export function resultsSources(vfs: Vfs, bids: string): ResultsSource[] {
  const out: ResultsSource[] = [];
  const plain = `${bids}/derivatives/qsmxt`;
  if (vfs.exists(plain)) out.push({ dataset: bids, deriv: plain });
  try {
    for (const [name, node] of vfs.list(`${bids}/derivatives/qsmxt-variants`)) {
      if (node.kind !== "dir" || ["steps", "sweeps", "compare"].includes(name)) continue;
      const deriv = `${bids}/derivatives/qsmxt-variants/${name}`;
      // A folder left empty (a variant renamed or removed, its folder's entry not gone yet): none.
      if (node.children.size === 0) continue;
      out.push({ dataset: bids, variant: variantName(vfs, deriv), deriv });
    }
  } catch {}
  return out;
}

/**
 * Whether results in `deriv` are being written now (a run going): any of its workflow files
 * changed in the last two minutes. Its unfinished runs are then running, not failed.
 */
export function writingNow(vfs: Vfs, deriv: string): boolean {
  if (runningProbe(deriv)) return true;
  try {
    for (const [, node] of vfs.walk(`${deriv}/workflow`)) if (Date.now() - node.mtime < 120_000) return true;
  } catch {}
  return false;
}

/** The page's own knowledge of runs going (main.ts: the runs it follows), by results folder. */
let runningProbe: (deriv: string) => boolean = () => false;
export function setRunningProbe(probe: (deriv: string) => boolean): void {
  runningProbe = probe;
}

/**
 * Whether a results folder's unfinished runs are running now (else they failed or were stopped):
 * a run the page follows writes there, or (a variant recorded as running, or the plain folder,
 * which records nothing) its files changed in the last two minutes. One rule for every list.
 */
export function folderRunning(vfs: Vfs, deriv: string): boolean {
  if (runningProbe(deriv)) return true;
  let status: string | undefined;
  try {
    status = (JSON.parse(new TextDecoder().decode(vfs.readFile(`${deriv}/variant.json`))) as { status?: string }).status;
  } catch {}
  const plain = !variantOf(deriv);
  return (plain || status === "running") && writingNow(vfs, deriv);
}

/** A reconstruction's runs in a few words: "4/4 ✓", "2/4 · running", "0/4 · 2 ✗". */
export function reconProgress(vfs: Vfs, deriv: string, total: number): { text: string; ok: number; failed: number; running: boolean } {
  const res = runResults(vfs, deriv);
  const ok = [...res.values()].filter((x) => x === "done").length;
  const pending = [...res.values()].filter((x) => x === "failed").length;
  const running = pending > 0 && folderRunning(vfs, deriv);
  const failed = running ? 0 : pending;
  const n = total || res.size;
  const text = `${ok}/${n}${running ? " · running" : failed ? ` · ${failed} ✗` : ok === n && n ? " ✓" : ""}`;
  return { text, ok, failed, running };
}

/** Each run's result in `deriv`, by run key. */
export function runResults(vfs: Vfs, deriv: string): Map<string, RunResult> {
  const out = new Map<string, RunResult>();
  let paths: string[] = [];
  try {
    paths = [...vfs.walk(`${deriv}/workflow`)].map(([p]) => p).filter((p) => p.endsWith("/.pipeline_state.json"));
  } catch {
    return out;
  }
  for (const path of paths) {
    try {
      const state = JSON.parse(new TextDecoder().decode(vfs.readFile(path))) as { run_key?: string; status?: string; completed_steps?: object };
      if (!state.run_key) continue;
      // `complete` once every step ran; a run that stopped (failed, or was stopped) stays `pending`.
      out.set(state.run_key, state.status === "complete" ? "done" : "failed");
    } catch {}
  }
  return out;
}

/** The masks edited by hand for `bids`'s runs, by run key. */
export function customMasks(vfs: Vfs, bids: string): Map<string, string> {
  const out = new Map<string, string>();
  try {
    for (const [path] of vfs.walk(`${bids}/derivatives/qsmxt-mask`)) {
      const m = path.match(/\/([^/]+)_mask\.nii(\.gz)?$/);
      if (m) out.set(m[1], path);
    }
  } catch {}
  return out;
}

/** A run key's parts: `sub-3_ses-1_acq-x_MEGRE` → subject 3, session 1, the rest. */
export function keyParts(key: string): { subject: string; session?: string; rest: string } {
  const parts = key.split("_");
  const subject = parts.find((p) => p.startsWith("sub-"))?.slice(4) ?? key;
  const session = parts.find((p) => p.startsWith("ses-"))?.slice(4);
  const rest = parts.filter((p) => !p.startsWith("sub-") && !p.startsWith("ses-")).join(" · ") || "run";
  return { subject, session, rest };
}
