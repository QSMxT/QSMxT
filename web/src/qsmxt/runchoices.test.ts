// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { blockChoices, DEFAULTS_KEY, included, nextChoice, pipelineArgs, pipelineChoices, startChoice, toolboxOf } from "./runchoices.ts";
import type { Offer } from "../protocol/index.ts";

const same = (names: string[]) => new Map(names.map((n) => [n, n]));
const offer = (pipeline: string, available: boolean, reason: string | null = null): Offer =>
  ({ pipeline, label: pipeline, available, reason, needs: [], method_flag: null, methods: [], suggested_name: pipeline });

test("--include patterns: run keys and a subject's runs", () => {
  assert.ok(included("sub-1_run-1", []));
  assert.ok(included("sub-1_run-1", ["sub-1_*"]));
  assert.ok(!included("sub-2_run-1", ["sub-1_*", "sub-3_run-1"]));
  assert.ok(included("sub-3_run-1", ["sub-1_*", "sub-3_run-1"]));
});

test("toolbox pipelines of the runs targeted: available when one of them can run it", () => {
  const runs = [
    { key: "sub-1_run-1", pipelines: [{ id: "medi", name: "MEDI toolbox", ok: false, reason: "needs magnitude" }, { id: "qsmxt", name: "QSMxT defaults", ok: true }] },
    { key: "sub-2_run-1", pipelines: [{ id: "medi", name: "MEDI toolbox", ok: true }] },
  ];
  assert.deepEqual([...toolboxOf(runs, ["sub-1_run-1"])], [["medi", { name: "MEDI toolbox", ok: false, reason: "needs magnitude" }]]);
  assert.equal(toolboxOf(runs, []).get("medi")?.ok, true);
  // No run matches (a stale pattern): every run counts.
  assert.equal(toolboxOf(runs, ["sub-9_*"]).get("medi")?.ok, true);
});

test("the list: QSMxT defaults first, saved, the dataset's own, toolbox, then the building blocks", () => {
  const toolbox = new Map([["medi", { name: "MEDI toolbox", ok: false, reason: "needs magnitude" }]]);
  const pipes = pipelineChoices([{ slug: "mine", name: "Mine", description: "" }], [{ slug: "ds", name: "Site", description: "" }], toolbox, same);
  const all = [...pipes, ...blockChoices([offer("segmentation", true), offer("swi", false, "SWI needs magnitude")])];
  assert.deepEqual(all.map((c) => c.key), [DEFAULTS_KEY, "qsm:mine", "qsm:dataset:ds", "qsm:medi", "block:segmentation", "block:swi"]);
  assert.deepEqual(all.map((c) => c.available), [true, true, true, false, true, false]);
  assert.equal(all[5].reason, "SWI needs magnitude");
  // The one asked for; on results sets, the first building block that can run; else the first that can.
  assert.equal(startChoice(all, "qsm:mine")?.key, "qsm:mine");
  assert.equal(startChoice(all, undefined, "Building blocks")?.key, "block:segmentation");
  assert.equal(startChoice(all)?.key, DEFAULTS_KEY);
  // The arrow keys go through every entry (an unavailable one shows why), wrapping.
  assert.equal(nextChoice(all, 2, 1), 3);
  assert.equal(nextChoice(all, 5, 1), 0);
  assert.equal(nextChoice(all, 0, -1), 5);
});

test("a pipeline's run: the plain results, or a variant under its own or a new name, on the runs", () => {
  const [defaults, mine] = pipelineChoices([{ slug: "mine", name: "Mine", description: "" }], [], new Map(), same);
  assert.deepEqual(pipelineArgs("/data/ds", defaults, "", []), ["run", "/data/ds"]);
  assert.deepEqual(pipelineArgs("/data/ds", defaults, "Try 2", ["sub-1_run-1"]), ["run", "/data/ds", "--variant", "Try 2", "--include", "sub-1_run-1"]);
  assert.deepEqual(pipelineArgs("/data/ds", mine, "Mine", []), ["run", "/data/ds", "--pipeline", "mine", "--variant"]);
  assert.deepEqual(pipelineArgs("/data/ds", mine, "Mine again", ["sub-1_*"]), ["run", "/data/ds", "--pipeline", "mine", "--variant", "Mine again", "--include", "sub-1_*"]);
});
