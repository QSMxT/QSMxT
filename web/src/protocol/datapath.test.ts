// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { fromServedPage } from "./datapath.ts";

test("the page's /tmp is the data path qsmxt web keeps it at; other paths as fromPage", () => {
  assert.equal(fromServedPage("/tmp/qsmxt-plan-1.jsonl"), ".qsmxt/tmp/qsmxt-plan-1.jsonl");
  assert.equal(fromServedPage("/tmp/qsmxt-settings"), ".qsmxt/tmp/qsmxt-settings");
  assert.equal(fromServedPage("/tmp"), ".qsmxt/tmp");
  assert.equal(fromServedPage("/data/sub-1/anat"), "sub-1/anat");
  assert.equal(fromServedPage("/tmpx/a"), "tmpx/a");
});
