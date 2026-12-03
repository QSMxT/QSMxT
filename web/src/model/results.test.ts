import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { datasetState, folderState } from "./results.ts";
import { runStatus } from "./types.ts";
import type { ResultsDetail, ResultsList } from "../protocol/index.ts";

/** A recorded `results.list` and one folder's `results.get` (qsmxt web, the `multi` test data). */
const { list, detail } = JSON.parse(readFileSync(resolve("src/model/fixtures/results-multi.json"), "utf8")) as { list: ResultsList; detail: ResultsDetail };

test("a folder's runs from results.get: QSMxT's status, steps and outputs, page paths", () => {
  const s = folderState(detail, "/data/multi")!;
  assert.ok(s);
  assert.equal(s.runs.length, detail.runs.length);
  for (const r of detail.runs) assert.equal(runStatus({ ...s, saved: true }, r.key), r.state === "done" ? "done" : r.state === "failed" || r.state === "interrupted" ? "failed" : "running");
  assert.ok(s.outputs.length > 0 && s.outputs.every((o) => o.path.startsWith("/data/multi/")));
  assert.ok(s.steps.every((x) => x.short && x.label));
  assert.ok(s.steps.filter((x) => x.cached).every((x) => x.seconds === 0));
});

test("a dataset from results.list: a section per folder, the inputs' runs kept", () => {
  const i = list.reconstructions.findIndex((r) => r.folder === detail.reconstruction.folder);
  const details = list.reconstructions.map((_, j) => (j === i ? detail : undefined));
  const s = datasetState(list, details, "/data/multi", ["a-run-with-no-results"]);
  assert.equal(s.sources?.length, 1);
  assert.ok(s.runs.includes("a-run-with-no-results"));
  assert.equal(s.saved, true);
  // The plain folder is QSMxT's defaults' section; a variant's is its name.
  assert.equal(s.sources![0].name, detail.reconstruction.slug ? detail.reconstruction.name : "QSMxT defaults");
});
