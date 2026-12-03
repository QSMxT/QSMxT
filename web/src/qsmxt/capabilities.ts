/**
 * What each run can make, from `qsmxt validate --json`'s capabilities: chips for the Dataset view's
 * "Can run" column, and a one-line summary of the dataset. QSMxT decides; the page only shows it.
 */
import type { ValidateReport } from "./recognise.ts";

type Run = ValidateReport["runs"][number];

/** One thing a run can or cannot make: its short name, and how or why not. */
export interface Ability {
  label: string;
  ok: boolean;
  /** What the chip's hover says. */
  note: string;
}

/** The χ-separation flavours, shown as one chip (on when any can run). */
const CHISEP: [string, string][] = [["chisep_r2star_qsm", "from R2* and QSM"], ["chisep_decompose", "DECOMPOSE (QSM alone)"], ["chisep_r2prime", "from R2′ (MESE/R2)"]];

const SINGLE: [string, string][] = [["qsm", "QSM"], ["r2star", "R2*"], ["r2_mese", "R2 (MESE)"], ["swi", "SWI"], ["segmentation", "Segmentation"]];

/** A run's abilities, in a fixed order (only those validate reports). */
export function abilities(run: Run): Ability[] {
  const caps = run.capabilities ?? {};
  const out: Ability[] = [];
  for (const [key, label] of SINGLE) {
    const c = caps[key];
    if (!c) continue;
    out.push({ label, ok: c.ok, note: c.ok ? `${label}: yes${c.how ? ` (${c.how})` : ""}` : `${label}: ${c.reason ?? "not possible for this run"}` });
  }
  const seps = CHISEP.map(([key, what]) => [what, caps[key]] as const).filter(([, c]) => !!c);
  if (seps.length) {
    const ok = seps.some(([, c]) => c!.ok);
    out.push({ label: "χ-sep", ok, note: seps.map(([what, c]) => `χ-separation ${what}: ${c!.ok ? "yes" : c!.reason ?? "no"}`).join("\n") });
  }
  return out;
}

/** The chips as text (for the column's filter and search): the abilities a run has. */
export function abilitiesText(run: Run): string {
  return abilities(run).filter((a) => a.ok).map((a) => a.label).join(" ");
}

/** The dataset in one line: "4 runs · QSM ✓ · R2* ✓ · χ-sep —" (✓ every run, n/N some, — none). */
export function capabilitySummary(report: ValidateReport): string {
  const n = report.runs.length;
  const parts = [`${n} run${n === 1 ? "" : "s"}`];
  const counts = new Map<string, number>();
  for (const run of report.runs) for (const a of abilities(run)) counts.set(a.label, (counts.get(a.label) ?? 0) + (a.ok ? 1 : 0));
  for (const [label, k] of counts) parts.push(`${label} ${k === n ? "✓" : k === 0 ? "—" : `${k}/${n}`}`);
  return parts.join(" · ");
}

/** The problems of one run (validate's per-run list, else the dataset's lines naming it). */
export function runProblems(report: ValidateReport, run: Run): string[] {
  if (run.problems) return run.problems;
  return report.problems.filter((p) => p.startsWith(`${run.key}:`) || p.includes(run.key));
}

/** The dataset's problems that are no run's (shown above the table). */
export function datasetProblems(report: ValidateReport): string[] {
  return report.problems.filter((p) => !report.runs.some((r) => p.startsWith(`${r.key}:`) || p.includes(r.key)));
}
