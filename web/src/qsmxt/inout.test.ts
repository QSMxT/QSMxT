// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { defaultInOut, inOutChoices } from "./inout.ts";
import { paneColumns, paneWindow } from "./panewindow.ts";
import type { Output } from "../model/types.ts";

const out = (path: string, kind: string, label: string, step: string | null, extra: Partial<Output> = {}): Output =>
  ({ run: "r", step, path, kind, label, units: null, published: false, ...extra });
const inputs = [1, 2, 3].flatMap((e) => [
  out(`in/r_echo-${e}_part-mag_MEGRE.nii`, "magnitude", "Magnitude (input)", "load", { input: true }),
  out(`in/r_echo-${e}_part-phase_MEGRE.nii`, "phase", "Phase (input)", "load", { input: true }),
]);
const outputs = [
  out("d/r_mask.nii", "mask", "Mask", "mask"),
  out("d/r_fieldmap.nii", "field", "Total field", "unwrap"),
  out("d/r_localfield.nii", "field", "Local field", "bgremove"),
  out("d/r_chi_raw.nii", "chi", "χ (unreferenced)", "invert"),
  out("d/r_Chimap.nii", "chi", "χ", "reference", { published: true }),
  out("d/other_Chimap.nii", "chi", "χ", "reference", { run: "other", published: true }),
  out("d/r_log.txt", "log", "Log", "reference"),
];

test("inputs and outputs start as magnitude, phase, local field and the published χ", () => {
  const choices = inOutChoices(inputs, outputs, "r", 1);
  const shown = defaultInOut(choices).map((k) => choices.find((c) => c.key === k)!.output.path);
  assert.deepEqual(shown, ["in/r_echo-1_part-mag_MEGRE.nii", "in/r_echo-1_part-phase_MEGRE.nii", "d/r_localfield.nii", "d/r_Chimap.nii"]);
});

test("the echo picked chooses the inputs' files; other runs and non-images are left out", () => {
  const choices = inOutChoices(inputs, outputs, "r", 2);
  assert.equal(choices.find((c) => c.key === "in:Phase (input)")!.output.path, "in/r_echo-2_part-phase_MEGRE.nii");
  assert.ok(choices.find((c) => c.key === "in:Phase (input)")!.perEcho);
  assert.ok(!choices.some((c) => c.output.run !== "r" || c.output.path.endsWith(".txt")));
  assert.equal(choices.length, 7);
});

test("a run with inputs only starts on its magnitude and phase", () => {
  const choices = inOutChoices(inputs, [], "r", 1);
  assert.deepEqual(defaultInOut(choices), ["in:Magnitude (input)", "in:Phase (input)"]);
});

test("each kind of pane has its own starting window", () => {
  const phase = Float64Array.from([-3.1, 0, 1, 3.1]);
  assert.deepEqual(paneWindow("phase", phase), [-3.1, 3.1]);
  assert.deepEqual(paneWindow("chi", phase), [-0.1, 0.1]);
  const [lo, hi] = paneWindow("field", Float32Array.from([-2, -1, 1, 4]))!;
  assert.equal(lo, -hi);
  assert.equal(paneWindow("magnitude", Float32Array.from([5, 10, 20]))![0], 0);
  assert.equal(paneWindow("mask", phase), undefined);
  // Scaled as stored (scl_slope, scl_inter).
  assert.deepEqual(paneWindow("phase", Int16Array.from([-100, 100]), 0.01), [-1, 1]);
});

test("two to six panes fit one or two rows", () => {
  assert.deepEqual([2, 3, 4, 5, 6].map(paneColumns), [2, 3, 2, 3, 3]);
});
