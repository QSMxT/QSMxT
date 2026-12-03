// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { Selection, viewMode } from "./selection.ts";

test("click, Ctrl-click, All runs, Clear", () => {
  const s = new Selection();
  s.setShown(["a", "b", "c", "d"]);
  s.choose("b");
  assert.deepEqual(s.list, ["b"]);
  s.choose("d", "toggle");
  assert.deepEqual(s.list, ["b", "d"]);
  s.clear(); // ← All runs
  assert.deepEqual(s.list, []);
  s.clear(); // Clear, with nothing chosen
  assert.deepEqual(s.list, []);
  s.choose("a");
  assert.deepEqual(s.list, ["a"]);
});

test("Shift-click takes a range; clicking the one chosen again chooses none", () => {
  const s = new Selection();
  s.setShown(["a", "b", "c", "d"]);
  s.choose("b");
  s.choose("d", "range");
  assert.deepEqual(s.list, ["b", "c", "d"]);
  s.choose("c");
  s.choose("c");
  assert.deepEqual(s.list, []);
});

test("runs filtered out are no longer chosen", () => {
  const s = new Selection();
  s.setShown(["a", "b", "c"]);
  s.choose("a");
  s.choose("c", "toggle");
  s.setShown(["b", "c"]);
  assert.deepEqual(s.list, ["c"]);
});

test("grid → multi → single → grid: one view mode at a time", () => {
  const s = new Selection();
  s.setShown(["a", "b", "c"]);
  assert.equal(viewMode(s.list), "grid");
  s.choose("a");
  s.choose("b", "toggle");
  assert.equal(viewMode(s.list), "multi");
  s.choose("c");
  assert.equal(viewMode(s.list), "single");
  s.clear();
  assert.equal(viewMode(s.list), "grid");
});
