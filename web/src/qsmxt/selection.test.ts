// node --test --experimental-strip-types web/src/qsmxt/selection.test.ts
import { test } from "node:test";
import assert from "node:assert/strict";
import { Selection } from "./selection.ts";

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
