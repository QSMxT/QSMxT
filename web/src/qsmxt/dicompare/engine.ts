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

/** The embed's controller, as far as the page uses it. */
interface Controller {
  dicomFiles: { name: string; data: ArrayBuffer }[];
  acquisitions: Acquisition[] | null;
  complianceResults: Compliance[] | null;
  initializationPromise: Promise<{ pyodide?: string; dicompare?: string }> | null;
  retainDicomFiles(files: File[]): Promise<void>;
  ensureInitialized(onProgress?: (p: Progress) => void): Promise<void>;
  runValidation(onProgress?: (p: Progress) => void): Promise<{ acquisitions: Acquisition[]; complianceResults: Compliance[]; schema: Schema }>;
  _sendRequest(request: { type: string; payload?: unknown }, onProgress?: (p: Progress) => void): Promise<unknown>;
  _loadSchema(): Promise<string>;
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
 * analysed into acquisitions, and the acquisitions `check` keeps validated. One check at a time.
 */
export async function runCheck(files: { name: string; bytes: Uint8Array }[], keep: (acquisitions: Acquisition[]) => Acquisition[], onProgress: (p: Progress) => void): Promise<CheckOutput> {
  const previous = queue;
  let release = () => {};
  queue = new Promise<void>((r) => (release = r));
  await previous;
  try {
    const { controller } = await loadEmbed();
    await controller.ensureInitialized((p) => onProgress({ percentage: Math.round(p.percentage * 0.3), currentOperation: p.currentOperation }));
    const versions = (await controller.initializationPromise) ?? {};
    if (typeof controller._sendRequest !== "function" || typeof controller._loadSchema !== "function") return await publicCheck(controller, files, keep, onProgress, versions);
    onProgress({ percentage: 30, currentOperation: `Reading ${files.length} DICOM headers…` });
    const analysed = await controller._sendRequest({
      type: "analyzeFiles",
      payload: { fileNames: files.map((f) => f.name), fileContents: files.map((f) => f.bytes.slice().buffer) },
    }, (p) => onProgress({ percentage: 30 + Math.round((p.percentage || 0) * 0.4), currentOperation: p.currentOperation || "Reading DICOM headers…" })) as { acquisitions?: unknown } | Acquisition[];
    const all = listOf(analysed);
    const checked = keep(all);
    const schemaContent = await controller._loadSchema();
    const schema = JSON.parse(schemaContent) as Schema;
    const complianceResults: Compliance[] = [];
    for (const [i, acq] of checked.entries()) {
      const name = acq.protocolName || `Acquisition ${i + 1}`;
      onProgress({ percentage: 70 + Math.round(((i + 1) / Math.max(1, checked.length)) * 30), currentOperation: `Checking ${name}…` });
      try {
        const results = await controller._sendRequest({ type: "validateAcquisition", payload: { acquisition: acq, schemaContent, acquisitionIndex: 0 } });
        complianceResults.push({ acquisitionName: name, results: Array.isArray(results) ? results as CheckResult[] : [] });
      } catch (error) {
        complianceResults.push({ acquisitionName: name, results: [], error: error instanceof Error ? error.message : String(error) });
      }
    }
    return { acquisitions: all, complianceResults, schema, versions: { dicompare: versions.dicompare, python: versions.pyodide } };
  } finally {
    release();
  }
}

let queue: Promise<void> = Promise.resolve();

/**
 * The controller's public flow (every acquisition validated), its results then narrowed to the
 * acquisitions `keep` keeps: for an embed whose internals have changed (the page uses them to
 * validate only those).
 */
async function publicCheck(controller: Controller, files: { name: string; bytes: Uint8Array }[], keep: (acquisitions: Acquisition[]) => Acquisition[], onProgress: (p: Progress) => void, versions: { pyodide?: string; dicompare?: string }): Promise<CheckOutput> {
  await controller.retainDicomFiles(files.map((f) => Object.assign(new File([f.bytes.slice()], f.name.split("/").pop() ?? f.name), { _webkitRelativePath: f.name })));
  const r = await controller.runValidation(onProgress);
  const kept = new Set(keep(r.acquisitions));
  const complianceResults = r.complianceResults.filter((_, i) => kept.has(r.acquisitions[i]));
  return { acquisitions: r.acquisitions, complianceResults, schema: r.schema, versions: { dicompare: versions.dicompare, python: versions.pyodide } };
}

/** The analysis's acquisitions as a list (the controller's own normalisation). */
function listOf(result: { acquisitions?: unknown } | Acquisition[]): Acquisition[] {
  const acquisitions = Array.isArray(result) ? result : (result.acquisitions ?? result);
  if (Array.isArray(acquisitions)) return acquisitions as Acquisition[];
  if (acquisitions && typeof acquisitions === "object") return Object.entries(acquisitions).map(([name, data]) => ({ ...(data as object), protocolName: name }));
  return [];
}

/** dicompare-web's printable report for these results (self-contained HTML). */
export async function reportHtml(data: { acquisitions: Acquisition[]; complianceResults: Compliance[]; schema: Schema }): Promise<string> {
  return (await loadEmbed()).renderer.generatePrintHtml(data);
}
