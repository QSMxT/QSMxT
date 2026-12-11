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
 * The receive coil a file is of, if any: an uncombined input's `_coil-2_`, or a per-coil
 * intermediate's `_desc-coil2_` (its name alone).
 */
export function coilOf(path: string): number | undefined {
  const name = path.slice(path.lastIndexOf("/") + 1);
  const m = name.match(/_coil-(\d+)(?=[_.])/) ?? name.match(/_desc-coil(\d+)(?=[_.])/);
  return m ? Number(m[1]) : undefined;
}

/** The coils of `files` (the receive coils they are of), in order; empty when none is a coil's. */
export function coilsOf(files: Output[]): number[] {
  return [...new Set(files.map((o) => coilOf(o.path)).filter((c): c is number => c !== undefined))].sort((a, b) => a - b);
}

/** The echoes of `files`, in order, each once (a per-coil output has each echo once per coil). */
export function echoesOf(files: Output[]): number[] {
  return [...new Set(files.map((o) => echoOf(o.path)).filter((e): e is number => e !== undefined))].sort((a, b) => a - b);
}

/**
 * Of one output's files (one per echo, or one; per coil too for an uncombined coils' output), the
 * one of echo `echo` (and coil `coil`, else the first coil); a run with fewer echoes: its nearest
 * (past its last: its last).
 */
export function nearestEcho(files: Output[], echo: number | undefined, coil?: number): Output | undefined {
  const coils = coilsOf(files);
  const ofCoil = coils.length ? files.filter((o) => coilOf(o.path) === (coil !== undefined && coils.includes(coil) ? coil : coils[0])) : files;
  const echoed = ofCoil.filter((o) => echoOf(o.path) !== undefined).sort((a, b) => echoOf(a.path)! - echoOf(b.path)!);
  if (!echoed.length) return ofCoil[0] ?? files[0];
  const want = echo ?? 1;
  return echoed.reduce((best, o) => (Math.abs(echoOf(o.path)! - want) < Math.abs(echoOf(best.path)! - want) ? o : best));
}
