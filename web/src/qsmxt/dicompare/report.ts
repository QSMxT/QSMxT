/**
 * A dataset's dicompare report: where it is kept (`derivatives/dicompare/`, a BIDS derivative of its
 * own), what the saved JSON holds, which acquisitions are checked (those QSMxT uses for QSM), and
 * a summary for the Overview.
 */
import type { DicomReport } from "../recognise.ts";
import type { Vfs } from "../vfs.ts";
import { DICOMPARE_BASE, SCHEMA_FILE, SCHEMA_URL, type Acquisition, type CheckOutput, type Compliance } from "./engine.ts";

/** The report's folder in a dataset. */
export function reportDir(bids: string): string {
  return `${bids}/derivatives/dicompare`;
}

const STEM = SCHEMA_FILE.replace(/\.json$/, "");
export const jsonPath = (bids: string) => `${reportDir(bids)}/${STEM}_report.json`;
export const htmlPath = (bids: string) => `${reportDir(bids)}/${STEM}_report.html`;

export interface Counts {
  pass: number;
  fail: number;
  warning: number;
}

/** The saved report (`…_report.json`). */
export interface SavedReport {
  report: "dicompare compliance report";
  schema: { name?: string; version?: string; file: string; url: string };
  made: string;
  made_by: { dicompare?: string; python?: string; dicompare_web: string; qsmxt?: string };
  /** The DICOM folders checked (paths under the page's root, as /data/…), and how many files. */
  source: { dicom: string[]; files: number };
  /** Per checked acquisition, and in all. */
  summary: Counts & { acquisitions: (Counts & { name: string; failed: string[]; warnings: string[]; error?: string })[] };
  /** Acquisitions in the DICOMs that were not checked, and why. */
  not_checked: { name: string; reason: string }[];
  /** How the checked acquisitions were chosen. */
  selection: string;
  acquisitions: Acquisition[];
  compliance: Compliance[];
}

export function status(s: string): "pass" | "fail" | "warning" | "other" {
  const v = s.toLowerCase();
  return v === "pass" || v === "ok" ? "pass" : v === "fail" || v === "error" ? "fail" : v === "warning" ? "warning" : "other";
}

function count(results: { status: string }[]): Counts {
  const c = { pass: 0, fail: 0, warning: 0 };
  for (const r of results) {
    const s = status(r.status);
    if (s !== "other") c[s]++;
  }
  return c;
}

const norm = (s: string | undefined) => (s ?? "").toLowerCase().replace(/^acq-/, "").replace(/[^a-z0-9]/g, "");

/**
 * The acquisitions to check: those QSMxT uses for QSM (matched by acquisition name or series
 * description to a series `dicom-convert --dry-run` marks as used for QSM, or, from a version that
 * does not mark them, calls Phase, Real or Imaginary, or a magnitude of the same acquisition). Every acquisition when QSMxT's classification is not known or matches
 * none.
 */
export function qsmAcquisitions(reports: (DicomReport | undefined)[]): { keep: (all: Acquisition[]) => Acquisition[]; how: () => string; skipped: (all: Acquisition[]) => { name: string; reason: string }[] } {
  const series = reports.flatMap((r) => r?.series ?? []);
  // QSMxT marks the series it reconstructs QSM from; an older version's classification does not.
  const used = (s: DicomReport["series"][number], parts: RegExp) => s.qsm ?? parts.test(s.type);
  const qsm = new Set(series.filter((s) => used(s, /^(phase|real|imaginary)$/i)).map((s) => norm(s.acquisition)));
  const descriptions = new Set(series.filter((s) => qsm.has(norm(s.acquisition)) && used(s, /^(magnitude|phase|real|imaginary)$/i)).map((s) => norm(s.description)));
  const typeOf = new Map(series.map((s) => [norm(s.description), s.type]));
  const isQsm = (a: Acquisition) => qsm.has(norm(a.protocolName)) || descriptions.has(norm(a.seriesDescription));
  let all = false;
  return {
    keep(acquisitions) {
      const kept = acquisitions.filter(isQsm);
      all = !kept.length;
      return all ? acquisitions : kept;
    },
    how: () => all
      ? (series.length ? "No acquisition matched a series QSMxT uses for QSM, so every acquisition was checked." : "QSMxT's classification of the series was not available, so every acquisition was checked.")
      : "Only the acquisitions QSMxT uses for QSM (its phase, real or imaginary series and their magnitudes) were checked.",
    skipped: (acquisitions) => all ? [] : acquisitions.filter((a) => !isQsm(a)).map((a) => ({
      name: a.protocolName ?? a.seriesDescription ?? "acquisition",
      reason: `Not used for QSM (QSMxT: ${typeOf.get(norm(a.seriesDescription)) ?? "other"})`,
    })),
  };
}

/** The document saved as JSON. */
export function savedReport(out: CheckOutput, sources: string[], files: number, selection: string, notChecked: SavedReport["not_checked"], qsmxt?: string): SavedReport {
  const per = out.complianceResults.map((c) => ({
    name: c.acquisitionName,
    ...count(c.results),
    failed: c.results.filter((r) => status(r.status) === "fail").map((r) => r.message ?? r.rule_name ?? r.fieldName ?? "failed"),
    warnings: c.results.filter((r) => status(r.status) === "warning").map((r) => r.message ?? r.rule_name ?? r.fieldName ?? "warning"),
    ...(c.error ? { error: c.error } : {}),
  }));
  const total = count(out.complianceResults.flatMap((c) => c.results));
  return {
    report: "dicompare compliance report",
    schema: { name: out.schema.name, version: out.schema.version, file: SCHEMA_FILE, url: SCHEMA_URL },
    made: new Date().toISOString(),
    made_by: { dicompare: out.versions.dicompare, python: out.versions.python, dicompare_web: DICOMPARE_BASE, ...(qsmxt ? { qsmxt } : {}) },
    source: { dicom: sources, files },
    summary: { ...total, acquisitions: per },
    not_checked: notChecked,
    selection,
    acquisitions: out.acquisitions,
    compliance: out.complianceResults,
  };
}

function escape(s: string): string {
  return s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

/** dicompare-web's printable report, with where it came from added. */
export function savedHtml(html: string, report: SavedReport): string {
  const footer = `<div class="print-date" style="margin-top:8px">${[
    `DICOM: ${report.source.dicom.map(escape).join(", ")} (${report.source.files} files, headers only)`,
    `dicompare ${escape(report.made_by.dicompare ?? "")} · ${escape(report.made)}`,
    escape(report.selection),
    ...report.not_checked.map((n) => `Not checked: ${escape(n.name)} (${escape(n.reason)})`),
  ].join("<br>")}</div>`;
  return html.replace(/<\/body>/i, `${footer}\n</body>`);
}

/** `derivatives/dicompare/dataset_description.json` (BIDS: a derivative dataset of its own). */
export function description(report: SavedReport): string {
  return JSON.stringify({
    Name: "dicompare compliance reports",
    BIDSVersion: "1.10.0",
    DatasetType: "derivative",
    GeneratedBy: [
      { Name: "dicompare", Version: report.made_by.dicompare ?? "", CodeURL: "https://github.com/astewartau/dicompare" },
      { Name: "QSMxT web page", ...(report.made_by.qsmxt ? { Version: report.made_by.qsmxt } : {}), CodeURL: "https://github.com/QSMxT/QSMxT" },
    ],
  }, null, 2);
}

/** Writes the report into the dataset (through the Vfs: natively it goes to the server). */
export function writeReport(vfs: Vfs, bids: string, report: SavedReport, html: string): void {
  vfs.mkdirp(reportDir(bids));
  const enc = new TextEncoder();
  const desc = `${reportDir(bids)}/dataset_description.json`;
  if (!vfs.exists(desc)) vfs.writeFile(desc, enc.encode(description(report)));
  vfs.writeFile(jsonPath(bids), enc.encode(JSON.stringify(report, null, 2)));
  vfs.writeFile(htmlPath(bids), enc.encode(savedHtml(html, report)));
}

/** A dataset's saved report, or undefined when it has none (or it cannot be read). */
export async function readReport(vfs: Vfs, bids: string): Promise<SavedReport | undefined> {
  try {
    if (!vfs.exists(jsonPath(bids))) return undefined;
    const r = JSON.parse(new TextDecoder().decode(await vfs.load(jsonPath(bids)))) as SavedReport;
    return r.report === "dicompare compliance report" ? r : undefined;
  } catch {
    return undefined;
  }
}

export async function readHtml(vfs: Vfs, bids: string): Promise<string | undefined> {
  try {
    return new TextDecoder().decode(await vfs.load(htmlPath(bids)));
  } catch {
    return undefined;
  }
}
