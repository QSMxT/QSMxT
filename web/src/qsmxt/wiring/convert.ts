/**
 * What QSMxT says of folders the page shows (PROTOCOL.md §3): a dataset's report
 * (`dataset.inspect`), a conversion's plan (`convert.plan`), and the mapping saved for a NIfTI
 * conversion (`convert.save_mapping`, written by QSMxT with its own paths). Paths come back as the
 * page's (`/data/…`).
 */
import type { Call } from "../../backend/api.ts";
import { fromPage, toPage } from "../../protocol/index.ts";
import type { DicomReport, NiftiReport, ValidateReport } from "../recognise.ts";

const page = (p: string) => (p && !p.startsWith("/") ? toPage(p) : p);

export interface Conversions {
  inspect(dataset: string): Promise<ValidateReport>;
  nifti(inputs: string[], target: string, mapping?: NiftiMapping): Promise<NiftiReport>;
  dicom(input: string, target: string): Promise<DicomReport>;
  /** Saves a NIfTI mapping beside its dataset (`<target>.mapping.json`): its path. */
  saveMapping(target: string, mapping: NiftiMapping): Promise<string>;
}

/** A NIfTI mapping as the page edits it (page paths). */
export interface NiftiMapping {
  field_strength_t: number | null;
  b0_dir: number[] | null;
  files: ({ path: string } & Record<string, unknown>)[];
}

/** The mapping with its paths as data paths. */
const wire = (m: NiftiMapping) => ({ ...m, files: m.files.map((f) => ({ ...f, path: fromPage(f.path) })) });

export function conversions(call: Call): Conversions {
  return {
    async inspect(dataset) {
      const r = await call("dataset.inspect", { dataset: fromPage(dataset) }) as unknown as ValidateReport;
      return { ...r, bids_dir: page(r.bids_dir), runs: r.runs.map((x) => ({ ...x, images: x.images && { phase: x.images.phase.map(page), magnitude: x.images.magnitude.map(page), coils: x.images.coils?.map((c) => ({ ...c, phase: c.phase.map(page), magnitude: c.magnitude.map(page) })) } })) };
    },
    async nifti(inputs, target, mapping) {
      const r = (await call("convert.plan", { from: "nifti", inputs: inputs.map(fromPage), target: fromPage(target), mapping: mapping ? wire(mapping) : null })).plan as unknown as NiftiReport;
      return { ...r, bids_dir: page(r.bids_dir), files: r.files.map((f) => ({ ...f, path: page(f.path), target: f.target && page(f.target), sidecar: f.sidecar && page(f.sidecar) })) };
    },
    async dicom(input, target) {
      return (await call("convert.plan", { from: "dicom", inputs: [fromPage(input)], target: fromPage(target), mapping: null })).plan as unknown as DicomReport;
    },
    async saveMapping(target, mapping) {
      return toPage((await call("convert.save_mapping", { target: fromPage(target), mapping: wire(mapping) })).path);
    },
  };
}
