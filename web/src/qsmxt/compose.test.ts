// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { alsoComputes, composeArgs } from "./composeargs.ts";
import type { Offer } from "../protocol/index.ts";

const need = (n: string, required: boolean, many = false, computable = !required) => ({ need: n, label: n, required, computable, many, candidates: [], chosen: [], computes: computable ? `${n} computed` : null });

test("an offer's run: its pipeline, variant and every need's choice, sets or compute", () => {
  const offer: Offer = {
    pipeline: "analysis", label: "Analysis", available: true, reason: null, method_flag: null, methods: [], suggested_name: "Analysis on MEDI",
    needs: [need("chi", true, true), need("segmentation", false), need("mask", false)],
  };
  const chosen = new Map([["chi", ["medi-toolbox", "rts"]], ["segmentation", ["seg"]], ["mask", ["compute"]]]);
  assert.deepEqual(composeArgs("/data/ds", offer, "Analysis on MEDI", undefined, chosen, []),
    ["run", "/data/ds", "--pipeline", "analysis", "--variant", "Analysis on MEDI", "--from", "chi=medi-toolbox,rts", "--from", "segmentation=seg", "--from", "mask=compute"]);
});

test("χ-separation's method flag, and a tile's run", () => {
  const offer: Offer = {
    pipeline: "chi-separation", label: "χ-separation", available: true, reason: null, method_flag: "--chisep", methods: [], suggested_name: "x",
    needs: [need("chi", true), need("r2prime", false)],
  };
  assert.deepEqual(composeArgs("/data/ds", offer, "x", "r2star-qsm", new Map([["chi", ["rts"]], ["r2prime", ["compute"]]]), ["sub-1_run-1"]),
    ["run", "/data/ds", "--pipeline", "chi-separation", "--variant", "x", "--chisep", "r2star-qsm", "--from", "chi=rts", "--from", "r2prime=compute", "--include", "sub-1_run-1"]);
});

test("χ-separation's method brings its own needs: R2*-QSM reads R2*, iLSQR reads R2′", () => {
  const offer: Offer = {
    pipeline: "chi-separation", label: "χ-separation", available: true, reason: null, method_flag: "--chisep", suggested_name: "x",
    needs: [need("chi", true)],
    methods: [
      { id: "r2star-qsm", label: "R2*-QSM", available: true, reason: null, needs: [need("chi", true), need("r2star", false)] },
      { id: "ilsqr", label: "iLSQR", available: true, reason: null, needs: [need("chi", true), need("r2prime", false)] },
    ],
  };
  const chosen = new Map([["chi", ["rts"]], ["r2star", ["compute"]], ["r2prime", ["compute"]]]);
  assert.deepEqual(composeArgs("/data/ds", offer, "x", "ilsqr", chosen, []).slice(-4), ["--from", "chi=rts", "--from", "r2prime=compute"]);
  assert.deepEqual(composeArgs("/data/ds", offer, "x", "r2star-qsm", chosen, []).slice(-4), ["--from", "chi=rts", "--from", "r2star=compute"]);
});

test("a run on inputs alone says what it also computes, as the choices stand", () => {
  const needs = [need("chi", false), need("segmentation", false)];
  assert.equal(alsoComputes(needs, new Map([["chi", ["compute"]], ["segmentation", ["compute"]]])), "Also computes chi computed and segmentation computed.");
  assert.equal(alsoComputes(needs, new Map([["chi", ["rts"]], ["segmentation", ["compute"]]])), "Also computes segmentation computed.");
  assert.equal(alsoComputes(needs, new Map([["chi", ["rts"]], ["segmentation", ["seg"]]])), "");
});
