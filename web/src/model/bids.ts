/**
 * BIDS names as the page reads them: a run key's entities, a file's echo, the folder a run's
 * images are in. One place (they were parsed four ways). Pure.
 */
import type { Output } from "./types.ts";

/** A run key's parts: `sub-3_ses-1_acq-x_MEGRE` → subject 3, session 1, the rest. */
export function keyParts(key: string): { subject: string; session?: string; rest: string } {
  const parts = key.split("_");
  const subject = parts.find((p) => p.startsWith("sub-"))?.slice(4) ?? key;
  const session = parts.find((p) => p.startsWith("ses-"))?.slice(4);
  const rest = parts.filter((p) => !p.startsWith("sub-") && !p.startsWith("ses-")).join(" · ") || "run";
  return { subject, session, rest };
}

/** The `sub-…` entity of a run key, if it has one. */
export function subjectOf(key: string): string | undefined {
  return key.split("_").find((t) => t.startsWith("sub-"));
}

/** The folder run `key`'s images are in: `<bids>/sub-X[/ses-Y]/anat`. */
export function runFolder(bids: string, key: string): string {
  const p = keyParts(key);
  return `${bids}/sub-${p.subject}${p.session ? `/ses-${p.session}` : ""}/anat`;
}

/** The echo a file is of (`_echo-3_`), if any (its name alone). */
export function echoOf(path: string): number | undefined {
  const m = path.slice(path.lastIndexOf("/") + 1).match(/_echo-(\d+)(?=[_.])/);
  return m ? Number(m[1]) : undefined;
}

/**
 * Of one output's files (one per echo, or one), the one of echo `echo`; a run with fewer echoes:
 * its nearest (past its last: its last).
 */
export function nearestEcho(files: Output[], echo: number | undefined): Output | undefined {
  const echoed = files.filter((o) => echoOf(o.path) !== undefined).sort((a, b) => echoOf(a.path)! - echoOf(b.path)!);
  if (!echoed.length) return files[0];
  const want = echo ?? 1;
  return echoed.reduce((best, o) => (Math.abs(echoOf(o.path)! - want) < Math.abs(echoOf(best.path)! - want) ? o : best));
}
