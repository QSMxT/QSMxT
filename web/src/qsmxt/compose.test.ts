// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { composeArgs } from "./composeargs.ts";
import type { Offer } from "../protocol/index.ts";

const need = (n: string, required: boolean, many = false) => ({ need: n, label: n, required, many, candidates: [], chosen: [] });

test("an offer's run: its pipeline, variant, method and a --from per chosen need", () => {
  const offer: Offer = {
    pipeline: "analysis", label: "Analysis", available: true, reason: null, method_flag: null, methods: [], suggested_name: "Analysis on MEDI",
    needs: [need("chi", true, true), need("segmentation", true), need("mask", false)],
  };
  const chosen = new Map([["chi", ["medi-toolbox", "rts"]], ["segmentation", ["seg"]], ["mask", []]]);
  assert.deepEqual(composeArgs("/data/ds", offer, "Analysis on MEDI", undefined, chosen, []),
    ["run", "/data/ds", "--pipeline", "analysis", "--variant", "Analysis on MEDI", "--from", "chi=medi-toolbox,rts", "--from", "segmentation=seg"]);
});

test("χ-separation's method flag, and a tile's run", () => {
  const offer: Offer = {
    pipeline: "chi-separation", label: "χ-separation", available: true, reason: null, method_flag: "--chisep", methods: [], suggested_name: "x",
    needs: [need("chi", true)],
  };
  assert.deepEqual(composeArgs("/data/ds", offer, "x", "r2star-qsm", new Map([["chi", ["rts"]]]), ["sub-1_run-1"]),
    ["run", "/data/ds", "--pipeline", "chi-separation", "--variant", "x", "--chisep", "r2star-qsm", "--from", "chi=rts", "--include", "sub-1_run-1"]);
});
