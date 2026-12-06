/**
 * dicompare in the browser: dicompare-web's embed (its controller, Pyodide worker and report
 * renderer), imported from where dicompare-web is deployed the first time a report is made, as
 * qsmbly does. Nothing is fetched before then; the Python packages and their versions are
 * dicompare-web's own (its worker pins Pyodide and dicompare).
 */

/** Where dicompare-web is deployed: its `embed/` modules and `schemas/`. */
export const DICOMPARE_BASE = "https://astewartau.github.io/dicompare-web";
/** The schema the page checks against (dicompare-web's library). */
export const SCHEMA_FILE = "QSM_Consensus_Guidelines_v1.0.json";
export const SCHEMA_URL = `${DICOMPARE_BASE}/schemas/${SCHEMA_FILE}`;

/** One check's result, as dicompare's `validate_acquisition_direct` gives it. */
export interface CheckResult {
  fieldPath?: string;
  fieldName?: string;
  status: string;
  message?: string;
  actualValue?: unknown;
  expectedValue?: unknown;
  validationType?: string;
  rule_name?: string;
}

/** dicompare's analysis of one acquisition (`analyze_dicom_files_for_ui`); only what the page reads is typed. */
export interface Acquisition {
  protocolName?: string;
  seriesDescription?: string;
  totalFiles?: number;
  [key: string]: unknown;
}

export interface Compliance {
  acquisitionName: string;
  results: CheckResult[];
  error?: string;
}

export interface Schema {
  name?: string;
  version?: string;
  description?: string;
  authors?: string[];
  [key: string]: unknown;
}

export interface CheckOutput {
  acquisitions: Acquisition[];
  complianceResults: Compliance[];
  schema: Schema;
  /** dicompare's and Python's versions, from the worker. */
  versions: { dicompare?: string; python?: string };
}

export interface Progress {
  percentage: number;
  currentOperation: string;
}

/** The embed's controller: its public API, as far as the page uses it. */
interface Controller {
  analyze(files?: File[], onProgress?: (p: Progress) => void): Promise<Acquisition[]>;
  validate(acquisitions: Acquisition[], options?: { schema?: Schema | string; schemaAcquisitionIndex?: number; onProgress?: (p: Progress) => void }): Promise<{ complianceResults: Compliance[]; schema: Schema }>;
  getVersions(onProgress?: (p: Progress) => void): Promise<{ python?: string | null; dicompare?: string | null }>;
}

interface Renderer {
  generatePrintHtml(data: { acquisitions: Acquisition[]; complianceResults: Compliance[]; schema: Schema }): string;
}

interface Embed {
  controller: Controller;
  renderer: Renderer;
}

let embed: Promise<Embed> | undefined;

/** dicompare-web's embed modules, imported once (the Python itself loads on the first check). */
export function loadEmbed(): Promise<Embed> {
  embed ??= Promise.all([
    import(/* @vite-ignore */ `${DICOMPARE_BASE}/embed/DicompareController.js`),
    import(/* @vite-ignore */ `${DICOMPARE_BASE}/embed/DicompareReportRenderer.js`),
  ]).then(([c, r]) => ({
    controller: new c.DicompareController({ schemaUrl: SCHEMA_URL, workerUrl: `${DICOMPARE_BASE}/embed/dicompare-worker.js`, updateOutput: () => {} }) as Controller,
    renderer: new r.DicompareReportRenderer() as Renderer,
  }), (error) => {
    embed = undefined;
    throw new Error(`dicompare could not be loaded from ${DICOMPARE_BASE} (${error instanceof Error ? error.message : String(error)}).`);
  });
  return embed;
}

/**
 * Checks DICOM files (their headers) against the schema: Python loaded (first time), the files
 * analysed into acquisitions, and the acquisitions `keep` keeps validated. One check at a time.
 */
export async function runCheck(files: { name: string; bytes: Uint8Array }[], keep: (acquisitions: Acquisition[]) => Acquisition[], onProgress: (p: Progress) => void): Promise<CheckOutput> {
  const previous = queue;
  let release = () => {};
  queue = new Promise<void>((r) => (release = r));
  await previous;
  try {
    const { controller } = await loadEmbed();
    // The controller reads each file's relative path (webkitRelativePath, or this stand-in).
    const dicoms = files.map((f) => Object.assign(new File([f.bytes.slice()], f.name.split("/").pop() ?? f.name), { _webkitRelativePath: f.name }));
    const all = await controller.analyze(dicoms, (p) => onProgress({ percentage: Math.round(p.percentage * 0.7), currentOperation: p.currentOperation || "Reading DICOM headers…" }));
    const versions = await controller.getVersions();
    const { complianceResults, schema } = await controller.validate(keep(all), {
      onProgress: (p) => onProgress({ percentage: 70 + Math.round(p.percentage * 0.3), currentOperation: p.currentOperation }),
    });
    return { acquisitions: all, complianceResults, schema, versions: { dicompare: versions.dicompare ?? undefined, python: versions.python ?? undefined } };
  } finally {
    release();
  }
}

let queue: Promise<void> = Promise.resolve();

/** dicompare-web's printable report for these results (self-contained HTML). */
export async function reportHtml(data: { acquisitions: Acquisition[]; complianceResults: Compliance[]; schema: Schema }): Promise<string> {
  return (await loadEmbed()).renderer.generatePrintHtml(data);
}
