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

export { keyParts } from "../model/bids.ts";
