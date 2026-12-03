/**
 * Which output the Data tab shows, as pure functions of the state (tested): a step's main image,
 * a run's steps in order, the output furthest along a run's pipeline, and what a Processing pill's
 * click shows (always of the reconstruction shown, never another one's).
 */
import type { Output, PlannedStep, RunState } from "./types.ts";

/**
 * A run's steps in order: its plan's (every step it will take), with any step it took that the
 * plan did not list after the planned one before it; without a plan, the steps taken.
 */
export function runSteps(state: RunState, run: string): PlannedStep[] {
  const out: PlannedStep[] = (state.plans?.[run] ?? []).map((p) => ({ ...p }));
  let at = -1;
  for (const s of state.steps.filter((x) => x.run === run)) {
    const i = out.findIndex((x) => x.step === s.step);
    if (i >= 0) at = i;
    else out.splice(++at, 0, { step: s.step, label: s.label });
  }
  return out;
}

const STEP_KIND: Record<string, string> = { mask: "mask", bgremove: "field", unwrap: "field", invert: "chi", reference: "chi", magnitude: "magnitude", scale_phase: "phase" };

/** Of a step's outputs (its images), its main or final one: the published, else by the step's kind, else its last image. */
export function mainOutput(outs: Output[], step: string): Output | undefined {
  return outs.find((o) => o.published && o.kind === "chi") ?? outs.find((o) => o.kind === STEP_KIND[step]) ?? outs.filter((o) => o.published).pop() ?? outs[outs.length - 1];
}

export const NII = /\.nii(\.gz)?$/i;

/** Of a step's outputs, its main or final one: the published, else by the step's kind, else its last image. */
export function stepOutput(state: RunState, run: string, step: string): Output | undefined {
  return mainOutput(state.outputs.filter((o) => o.run === run && o.step === step && NII.test(o.path)), step);
}

/** The kinds of image on the way to χ. */
const ALONG = new Set(["chi", "field", "mask", "magnitude", "phase"]);

/**
 * Run `run`'s image furthest along its pipeline in `part` (one reconstruction's state): χ when it
 * has been computed, else the local field, the total field, the brain mask… in its plan's order
 * (the steps as they ran, for results read back without a plan). Undefined: none yet.
 */
export function furthestOutput(part: RunState, run: string): Output | undefined {
  const steps = runSteps(part, run);
  for (let i = steps.length - 1; i >= 0; i--) {
    const o = stepOutput(part, run, steps[i].step);
    // Along the QSM pipeline only: a segmentation, SWI or relaxometry map beside it is not χ's way.
    if (o && ALONG.has(o.kind)) return o;
  }
  return undefined;
}

/**
 * What a Processing pill's click shows: run `run`'s output of `step` in the reconstruction shown
 * (`source`, its folder), or, the step not done yet there, that it is awaited (shown when it is).
 * The reconstruction stays the one shown: another one's output of the step never stands in.
 */
export function pillPick(state: RunState, source: string, run: string, step: string): { source: string; output?: Output } {
  const part = state.sources?.find((x) => x.deriv === source)?.state ?? (state.outputDir === source ? state : undefined);
  const output = part && stepOutput(part, run, step);
  return { source, ...(output ? { output: { ...output, source } } : {}) };
}
