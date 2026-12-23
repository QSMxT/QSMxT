// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { planOf } from "./split.ts";
import type { ApiError } from "../protocol/index.ts";

const bytes = (lines: object[]) => new TextEncoder().encode(lines.map((l) => JSON.stringify(l)).join("\n"));

// Natively the events file is on the server, not in the page's files: it is read back.
test("a refused dry run's error code is read back from its events file", async () => {
  const removed: string[] = [];
  let events = "";
  const quiet = async (args: string[]) => {
    events = args[args.length - 1];
    return { code: 1, stderr: "refused" };
  };
  const read = async (path: string) => (path === events
    ? bytes([{ event: "run_finished", error: "The variant holds results made with other settings", error_code: { code: "variant_settings_differ" } }])
    : undefined);
  let got: ApiError | undefined;
  const plan = await planOf(["run", "/data/bids"], quiet, { remove: (p) => void removed.push(p) }, read, (_e, code) => { got = code; });
  assert.equal(plan, undefined);
  assert.equal(got?.code, "variant_settings_differ");
  assert.deepEqual(removed, [events], "the events file is removed");
});

test("a dry run's plan is read back from its events file", async () => {
  let events = "";
  const quiet = async (args: string[]) => { events = args[args.length - 1]; return { code: 0 }; };
  const plan = { event: "run_plan", bids_dir: "/data/bids", output_dir: null, derivatives_dir: "/data/bids/derivatives", runs: [{ key: "sub-1", memory_bytes: 1 }] };
  const read = async (path: string) => (path === events ? bytes([{ event: "run_started" }, plan]) : undefined);
  assert.deepEqual((await planOf(["run", "/data/bids"], quiet, { remove: () => {} }, read))?.runs, plan.runs);
});
