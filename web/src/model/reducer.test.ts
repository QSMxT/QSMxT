import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { isTuiEvent, parseEvent, type RunEvent, type RunStarted } from "./events.ts";
import { endRun, liveState, recordPeak, reduceRun, startRun, type LiveRun, type ReduceCtx } from "./reducer.ts";
import { datasetState, type DatasetModel } from "./dataset.ts";
import { indexSteps, runStatus, statusText, type RunState } from "./types.ts";

/** A recorded `.events` file (jobs.rs), its paths under /data. */
function events(name: string): RunEvent[] {
  const text = readFileSync(resolve("src/model/fixtures", `${name}.events`), "utf8");
  return text.split("\n").filter(Boolean).map((l) => parseEvent(l)).filter((e): e is RunEvent => !!e);
}

/** Folds a whole log: its run_started first, then everything else. */
function follow(name: string, id = "r1", ctx: ReduceCtx = {}): LiveRun {
  const list = events(name);
  const start = list.find((e) => e.event === "run_started") as RunStarted;
  const run = startRun(id, start, ctx);
  for (const e of list) if (e !== start) reduceRun(run, e, ctx);
  return run;
}

test("parseEvent: typed fields, TUI events and junk refused", () => {
  assert.equal(parseEvent('{"event":"tui_state","x":1}'), undefined);
  assert.equal(parseEvent("not json"), undefined);
  assert.equal(isTuiEvent({ event: "tui_mask" }), true);
  // A run event whose text mentions "tui_ is still a run event (decided by its tag).
  const w = parseEvent('{"event":"warning","message":"variant \\"tui_x\\" exists","time":1}');
  assert.equal(w?.event, "warning");
  const o = parseEvent({ event: "output", run: "r", step: "invert", path: "a/b.nii.gz", kind: "chi", label: "χ", units: "ppm", published: true, output_dir: "a", run_id: "j1", time: 2 }, (p) => `/data/${p}`);
  assert.equal(o?.event, "output");
  if (o?.event === "output") {
    assert.equal(o.output.path, "/data/a/b.nii.gz");
    assert.equal(o.output_dir, "/data/a");
    assert.equal(o.run_id, "j1");
  }
});

test("a plain run of three: every run done, its steps timed, its outputs kept", () => {
  const run = follow("plain-3runs");
  const s = liveState(run);
  assert.equal(s.runs.length, 3);
  assert.ok(s.finished?.ok);
  for (const r of s.runs) assert.equal(runStatus(s, r), "done");
  assert.ok(s.steps.length >= 27);
  assert.ok(s.steps.every((x) => x.seconds !== undefined && !x.failed));
  assert.ok(s.outputs.length > 0 && s.outputs.every((o) => !o.path.endsWith("/key.json")));
  // Events without output_dir (an older QSMxT) go to the run's one folder.
  assert.ok(s.warnings.length === 1);
});

test("a run stopped part-way (no run_finished): running until its process ends, then stopped", () => {
  const run = follow("stopped");
  let s = liveState(run);
  assert.equal(s.finished, undefined);
  assert.ok(s.runs.some((r) => runStatus(s, r) === "running"));
  endRun(run, true);
  s = liveState(run);
  assert.equal(s.finished?.stopped, true);
  assert.equal(s.finished?.error, "Stopped by you");
  assert.ok(s.steps.filter((x) => x.stopped).length > 0);
  for (const r of s.runs) assert.notEqual(runStatus(s, r), "running");
  // Ending twice changes nothing.
  assert.equal(endRun(run, false), false);
});

test("cached steps: their outputs from the ctx (until events list them), and their earlier time", () => {
  const asked: string[] = [];
  const ctx: ReduceCtx = { cached: (deriv, r, step) => (asked.push(`${deriv}|${step}`), { outputs: [{ run: r, step, path: `${deriv}/${r}_${step}.nii.gz`, kind: "mask", label: step, units: null, published: false }], seconds: 4 }) };
  const run = follow("cached", "r1", ctx);
  const s = liveState(run);
  const cached = s.steps.filter((x) => x.cached);
  assert.ok(cached.length > 0);
  assert.ok(cached.every((x) => x.seconds === 0 && x.was === 4));
  assert.equal(asked.length, cached.length);
  // v1's step_cached lists its outputs: the ctx is not asked.
  const r2 = startRun("r2", { event: "run_started", time: 0, bids_dir: "/data/d", output_dir: "/data/d/derivatives/qsmxt", runs: ["a"] });
  reduceRun(r2, parseEvent({ event: "step_cached", run: "a", step: "mask", label: "Mask", outputs: [{ path: "/data/d/m.nii.gz", step: "mask", kind: "mask", label: "Mask", published: false }], seconds_when_computed: 7, time: 1 })!, { cached: () => { throw new Error("asked"); } });
  assert.equal(liveState(r2).outputs[0].path, "/data/d/m.nii.gz");
  assert.equal(liveState(r2).steps[0].was, 7);
});

test("a sweep: one section per variant, its events told apart by output_dir", () => {
  const run = follow("sweep-stopped");
  assert.equal(run.parts.length, 2);
  const s = liveState(run);
  assert.equal(s.sources?.length, 2);
  for (const p of run.parts) assert.ok(p.steps.length > 0, p.outputDir);
  assert.ok(s.steps.every((x) => x.source && run.parts.some((p) => p.outputDir === x.source)));
  // Shared steps show under the first variant that computes them; the others as cached.
  assert.ok(run.parts.some((p) => p.steps.some((x) => x.cached)));
  endRun(run, false);
  assert.equal(liveState(run).finished?.error, "QSMxT stopped before the run finished");
  assert.ok(run.parts.every((p) => p.finished?.stopped));
});

test("liveState is cached by version and follows changes", () => {
  const run = follow("variant-two-runs");
  const a = liveState(run);
  assert.equal(liveState(run), a);
  recordPeak(run, 5e9);
  const b = liveState(run);
  assert.notEqual(b, a);
  for (const r of run.runs) assert.equal(b.peaks?.[r], 5e9);
});

function savedDataset(): DatasetModel {
  const deriv = "/data/multi/derivatives/qsmxt";
  const part: RunState = {
    bidsDir: "/data/multi", outputDir: deriv, runs: ["a", "b"], saved: true, warnings: [], variant: "QSMxT defaults",
    steps: [{ run: "a", step: "load", label: "Load", started: 0, seconds: 1 }, { run: "b", step: "load", label: "Load", started: 0, seconds: 1 }],
    outputs: [{ run: "a", step: "invert", path: `${deriv}/a_chi.nii.gz`, kind: "chi", label: "χ", units: "ppm", published: true }, { run: "b", step: "invert", path: `${deriv}/b_chi.nii.gz`, kind: "chi", label: "χ", units: "ppm", published: true }],
  };
  return {
    bids: "/data/multi", live: [], version: 0,
    saved: { bidsDir: "/data/multi", outputDir: deriv, runs: ["a", "b", "c"], steps: [], outputs: [], warnings: [], saved: true, sources: [{ deriv, name: "QSMxT defaults", state: part }] },
  };
}

test("a dataset with a run going over it: the run's folder, its runs replaced, the others kept", () => {
  const model = savedDataset();
  const runs = new Map<string, LiveRun>();
  const deriv = "/data/multi/derivatives/qsmxt";
  const live = startRun("j1", { event: "run_started", time: 0, bids_dir: "/data/multi", output_dir: deriv, runs: ["b"], plans: { b: [{ step: "load", label: "Load" }, { step: "invert", label: "Inversion" }] } });
  runs.set("j1", live);
  model.live.push("j1");
  let s = datasetState(model, (id) => runs.get(id));
  // b's earlier results make way; a's stay.
  assert.deepEqual(s.steps.map((x) => x.run), ["a"]);
  assert.equal(s.sources![0].state!.plans?.b.length, 2);
  reduceRun(live, { event: "step_started", time: 1, run: "b", step: "load", label: "Load", output_dir: deriv });
  s = datasetState(model, (id) => runs.get(id));
  const part = s.sources![0].state!;
  assert.equal(runStatus(part, "b"), "running");
  assert.equal(runStatus(part, "a"), "done");
  assert.equal(statusText(runStatus(part, "b"), indexSteps(part).going("b")?.label), "running · Load");
  // A new folder (a variant) is a new section.
  const v = startRun("j2", { event: "run_started", time: 0, bids_dir: "/data/multi", output_dir: "/data/multi/derivatives/qsmxt-variants/x", runs: ["c"], variant: { slug: "x", name: "X" } });
  runs.set("j2", v);
  model.live.push("j2");
  s = datasetState(model, (id) => runs.get(id));
  assert.equal(s.sources!.length, 2);
  assert.equal(s.sources![1].name, "X");
});

test("two runs on one dataset: the first's end does not end the second (audit B1)", () => {
  const model = savedDataset();
  const runs = new Map<string, LiveRun>();
  const d1 = "/data/multi/derivatives/qsmxt-variants/one";
  const d2 = "/data/multi/derivatives/qsmxt-variants/two";
  for (const [id, d] of [["j1", d1], ["j2", d2]] as const) {
    const r = startRun(id, { event: "run_started", time: 0, bids_dir: "/data/multi", output_dir: d, runs: ["a"] });
    runs.set(id, r);
    model.live.push(id);
    reduceRun(r, { event: "step_started", time: 1, run: "a", step: "load", output_dir: d });
  }
  reduceRun(runs.get("j1")!, { event: "run_finished", time: 2, ok: true });
  const s = datasetState(model, (id) => runs.get(id));
  const two = s.sources!.find((x) => x.deriv === d2)!.state!;
  assert.equal(two.finished, undefined);
  assert.equal(runStatus(two, "a"), "running");
  assert.ok(two.steps.every((x) => !x.failed));
  const one = s.sources!.find((x) => x.deriv === d1)!.state!;
  assert.ok(one.finished?.ok);
  // Events after a run's end are not its (its process is gone).
  assert.equal(reduceRun(runs.get("j1")!, { event: "step_started", time: 3, run: "a", step: "x", output_dir: d1 }), false);
});

test("indexSteps: the last record of each step and the step under way", () => {
  const run = follow("stopped");
  const s = liveState(run);
  const ix = indexSteps(s);
  for (const r of s.runs) {
    const going = ix.going(r);
    const want = [...s.steps].reverse().find((x) => x.run === r && x.seconds === undefined && !x.failed);
    assert.equal(going, want);
    for (const st of ix.steps(r)) assert.equal(ix.last(r, st.step), [...s.steps].reverse().find((x) => x.run === r && x.step === st.step));
  }
});
