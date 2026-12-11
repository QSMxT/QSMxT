/** What the Dataset tab's parts share: which outputs show, how they group, and what they are. */
import { type Output } from "../../../model/types.ts";
import { coilOf, echoOf, nearestEcho } from "../../../model/bids.ts";

/** Outputs a viewer shows as the run goes. */
export const SHOWN = new Set(["magnitude", "mask", "field", "chi", "phase", "relaxometry", "swi"]);

/**
 * What an output is, for the details strip under the timeline while it is selected: a sentence,
 * and the TUI section whose settings shape it. Masks a later step makes from the brain mask say
 * so; the brain mask itself is the Masking step's, which its Tune button edits.
 */
export function explain(o: Output): [string, string | undefined] | undefined {
  const combined = (x: Output) => x.label.startsWith("Coil-combined") && x.published;
  const by: Record<string, Record<string, [string, string | undefined]>> = {
    mask: {
      mask: ["The brain mask, made by the Masking settings (Tune edits them, with a live preview).", "Masking"],
      unwrap: ["The brain mask, less the voxels whose phase could not be fitted reliably.", "Field map"],
      bgremove: ["The brain mask, eroded by background-field removal.", "Background"],
      invert: ["Where χ is computed: background-field removal's mask.", "Background"],
      reference: ["Where χ is computed: background-field removal's mask.", "Background"],
    },
    phase: {
      scale_phase: [o.label === "Coil phase" ? "Each receive coil's phase per echo, scaled to radians for the coil combination." : "Each echo's phase, scaled to radians.", undefined],
      combine_coils: [combined(o) ? "Each echo's phase, the receive coils combined by MCPC-3D-S (published)." : "Each echo's coil-combined phase, as the later steps read it.", undefined],
    },
    magnitude: {
      scale_phase: ["Each echo's magnitude, as acquired.", undefined],
      combine_coils: [combined(o) ? "Each echo's magnitude, the receive coils combined (published)." : "Each echo's coil-combined magnitude, as the later steps read it.", undefined],
      inhomog: ["Each echo's magnitude, corrected for receive-coil inhomogeneity (used for masking).", "Masking"],
      magnitude: ["The echoes' magnitudes combined (root sum of squares).", "Magnitude"],
      unwrap: ["The magnitude the field map was fitted with.", "Field map"],
    },
    field: {
      unwrap: [o.units === "Hz" ? "The total field (Hz): every echo's phase combined, unwrapped." : "The total field in ppm of the main field.", "Field map"],
      bgremove: ["The local field: the total field less the background field from outside the brain mask.", "Background"],
    },
    chi: {
      invert: ["Susceptibility from dipole inversion, before referencing.", "Inversion"],
      reference: ["The susceptibility (χ) map, referenced: QSMxT's main result.", "Reference"],
    },
  };
  return by[o.kind]?.[o.step ?? ""];
}

export const NIFTI = /\.nii(\.gz)?$/i;

/** The inputs' default image: the magnitude's first echo, else the phase's, else the first image. */
export function defaultInput(inputs: Output[]): Output | undefined {
  const images = inputs.filter((o) => NIFTI.test(o.path) && o.kind !== "mask");
  const of = (label: string) => nearestEcho(images.filter((o) => o.label === label), 1);
  return of("Magnitude (input)") ?? of("Phase (input)") ?? images[0];
}


/** How many images a per-echo row has: "6 echoes", or for uncombined coils "6 echoes × 2 coils". */
export function groupCount(echoes: number, coils: number): string {
  const e = `${echoes} echo${echoes === 1 ? "" : "es"}`;
  return coils > 1 ? `${e} × ${coils} coils` : e;
}

/** Outputs shown as one row: one file, or one per echo (and per coil, for uncombined coils). */
export interface OutputGroup {
  key: string;
  label: string;
  outputs: Output[];
}

/**
 * A step's outputs as rows: the files of one label that differ only by echo (and coil) become one row; other
 * files sharing a label are told apart (by units, then by the file's `desc-`), so no label shows
 * twice.
 */
export function groupOutputs(outputs: Output[]): OutputGroup[] {
  const byLabel = new Map<string, Output[]>();
  for (const o of outputs) byLabel.set(o.label, [...(byLabel.get(o.label) ?? []), o]);
  const groups: OutputGroup[] = [];
  for (const [label, list] of byLabel) {
    const echoes = list.map((o) => echoOf(o.path));
    if (list.length === 1 || echoes.every((e) => e !== undefined)) {
      list.sort((a, b) => (echoOf(a.path) ?? 0) - (echoOf(b.path) ?? 0) || (coilOf(a.path) ?? 0) - (coilOf(b.path) ?? 0));
      groups.push({ key: `${list[0].step}:${label}`, label, outputs: list });
      continue;
    }
    const units = new Set(list.map((o) => o.units ?? ""));
    for (const o of list) {
      const desc = o.path.split("/").pop()!.match(/_desc-([A-Za-z0-9]+)/)?.[1];
      const tell = units.size === list.length && o.units ? o.units : desc ?? o.path.split("/").pop()!.replace(/\.nii(\.gz)?$/, "");
      groups.push({ key: `${o.step}:${o.path}`, label: `${label} (${tell})`, outputs: [o] });
    }
  }
  return groups;
}

/** The colours of the masks drawn over an image, in the order they are turned on. */
export const MASK_COLOURS = ["red", "green", "blue", "violet", "warm"];

