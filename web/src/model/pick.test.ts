import { test } from "node:test";
import assert from "node:assert/strict";
import { furthestOutput, pillPick } from "./pick.ts";
import type { Output, RunState, Step } from "./types.ts";

const RUN = "sub-01_run-1";
const out = (dir: string, step: string, kind: string, label: string, published = true): Output => ({ run: RUN, step, path: `${dir}/${step}/${RUN}_${kind}.nii`, kind, label, units: null, published });
const step = (name: string, seconds?: number): Step => ({ run: RUN, step: name, label: name, started: 0, ...(seconds === undefined ? {} : { seconds }) });
const part = (dir: string, steps: Step[], outputs: Output[], saved: boolean): RunState => ({
  bidsDir: "/data/multi", outputDir: dir, runs: [RUN], steps, outputs, warnings: [], saved,
  plans: { [RUN]: ["mask", "unwrap", "bgremove", "invert", "reference"].map((s) => ({ step: s, label: s })) },
});

const OLD = "/data/multi/derivatives/qsmxt-variants/medi-toolbox";
const LIVE = "/data/multi/derivatives/qsmxt-variants/medi-with-segmentation";
const old = part(OLD, ["mask", "unwrap", "bgremove", "invert", "reference"].map((s) => step(s, 1)),
  [out(OLD, "mask", "mask", "Brain mask"), out(OLD, "unwrap", "field", "Total field"), out(OLD, "bgremove", "field", "Local field"), out(OLD, "reference", "chi", "Susceptibility")], true);
// The live run: the mask and the field done, background-field removal under way.
const live = part(LIVE, [step("mask", 1), step("unwrap", 1), step("bgremove")], [out(LIVE, "mask", "mask", "Brain mask"), out(LIVE, "unwrap", "field", "Total field")], false);
const dataset: RunState = { ...old, outputDir: OLD, sources: [{ deriv: OLD, name: "MEDI toolbox", state: old }, { deriv: LIVE, name: "MEDI with segmentation", state: live }] };

test("pill click during a live run keeps the live reconstruction", () => {
  // BFR, still running in the live reconstruction: awaited there, never the older one's output.
  const pick = pillPick(dataset, LIVE, RUN, "bgremove");
  assert.equal(pick.source, LIVE);
  assert.equal(pick.output, undefined);
  // A step it has done: its own output, tagged with its folder.
  const done = pillPick(dataset, LIVE, RUN, "unwrap");
  assert.equal(done.output?.path, `${LIVE}/unwrap/${RUN}_field.nii`);
  assert.equal(done.output?.source, LIVE);
});

test("furthest output along the pipeline", () => {
  assert.equal(furthestOutput(old, RUN)?.kind, "chi");
  assert.equal(furthestOutput(live, RUN)?.label, "Total field");
  assert.equal(furthestOutput(part(LIVE, [], [], false), RUN), undefined);
});
