/**
 * Inputs & outputs: what a run's comparison of its inputs and outputs can show, and what it shows
 * to start with (pure: tested in inout.test.ts). The panes themselves are a CompareView
 * (compare.ts), laid out by views/dataset/stage.ts.
 */
import type { Output } from "../model/types.ts";
import { coilsOf, echoOf, nearestEcho } from "../model/bids.ts";

const NIFTI = /\.nii(\.gz)?$/i;

/** At most this many panes at once. */
export const MAX_PANES = 6;

/** One image to offer: its key (stable across echoes and coils), its name, and the file at the echo (and coil) chosen. */
export interface InOutChoice {
  key: string;
  name: string;
  output: Output;
  /** One file per echo (the echo picker changes it). */
  perEcho: boolean;
  /** The receive coils it has a file for (uncombined coils' images; the coil picker changes it), else empty. */
  coils: number[];
}

/**
 * Run `run`'s images to compare, in pipeline order: its inputs (magnitude, phase: at `echo`, and
 * at coil `coil` for uncombined coils), then each output (an output per echo at `echo`). Masks are
 * offered too.
 */
export function inOutChoices(inputs: Output[], outputs: Output[], run: string, echo: number, coil?: number): InOutChoice[] {
  const choices: InOutChoice[] = [];
  const add = (files: Output[], key: string, name: string) => {
    const perEcho = files.some((o) => echoOf(o.path) !== undefined);
    const output = perEcho ? nearestEcho(files, echo, coil) : files[files.length - 1];
    if (output) choices.push({ key, name, output, perEcho, coils: coilsOf(files) });
  };
  const images = (list: Output[]) => list.filter((o) => o.run === run && NIFTI.test(o.path));
  const ins = images(inputs);
  for (const label of ["Magnitude (input)", "Phase (input)"]) {
    const files = ins.filter((o) => o.label === label);
    if (files.length) add(files, `in:${label}`, label);
  }
  for (const o of ins) if (o.label !== "Magnitude (input)" && o.label !== "Phase (input)") add([o], `in:${o.path}`, o.label);
  // Outputs by step and label (one choice per label, its echoes together).
  const byKey = new Map<string, Output[]>();
  for (const o of images(outputs).filter((x) => !x.input)) {
    const key = `${o.source ?? ""}|${o.step ?? ""}:${o.label}`;
    byKey.set(key, [...(byKey.get(key) ?? []), o]);
  }
  const labels = new Map<string, number>();
  for (const files of byKey.values()) labels.set(files[0].label, (labels.get(files[0].label) ?? 0) + 1);
  for (const [key, files] of byKey) {
    const o = files[0];
    // A label two steps share ("Mask"): told apart by the step.
    const name = (labels.get(o.label) ?? 0) > 1 && o.step ? `${o.label} (${o.step})` : o.label;
    add(files, key, name);
  }
  return choices;
}

/**
 * The panes to start with: the magnitude, the phase, the local field (else the total field), and χ
 * (the published map, else the last); whichever the run has.
 */
export function defaultInOut(choices: InOutChoice[]): string[] {
  const keys: string[] = [];
  const take = (c: InOutChoice | undefined) => {
    if (c && !keys.includes(c.key)) keys.push(c.key);
  };
  take(choices.find((c) => c.key === "in:Magnitude (input)"));
  take(choices.find((c) => c.key === "in:Phase (input)"));
  const fields = choices.filter((c) => c.output.kind === "field");
  take(fields.filter((c) => c.output.step === "bgremove").pop() ?? fields.pop());
  const chis = choices.filter((c) => c.output.kind === "chi");
  take(chis.filter((c) => c.output.published).pop() ?? chis.pop());
  return keys.slice(0, MAX_PANES);
}
