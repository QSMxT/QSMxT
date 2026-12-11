// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { autoScrollStep, clampRect, combine, meets, rectOf } from "./marquee.ts";

test("the box is drawn only inside the area it started in", () => {
  const area = { left: 0, top: 40, right: 800, bottom: 400 };
  // Dragged from a tile down past the runs panel: cut at the area's bottom edge.
  const box = rectOf({ x: 100, y: 120 }, { x: 300, y: 900 });
  assert.deepEqual(clampRect(box, area), { left: 100, top: 120, right: 300, bottom: 400 });
  // Dragged up over a sticky header: kept below it.
  assert.deepEqual(clampRect(rectOf({ x: 50, y: 200 }, { x: 10, y: 0 }), area), { left: 10, top: 40, right: 50, bottom: 200 });
  // Wholly outside: nothing drawn.
  const gone = clampRect({ left: 900, top: 500, right: 950, bottom: 600 }, area);
  assert.equal(gone.right - gone.left, 0);
  assert.equal(gone.bottom - gone.top, 0);
});

test("a table row is touched by its height alone, a tile by both", () => {
  const box = { left: 900, top: 10, right: 950, bottom: 30 };
  const row = { left: 0, top: 20, right: 600, bottom: 40 };
  assert.equal(meets(row, box, true), true);
  assert.equal(meets(row, box), false);
  assert.equal(meets({ left: 0, top: 50, right: 600, bottom: 70 }, box, true), false);
});

test("plain drag selects the box, Shift adds to the selection, Ctrl toggles", () => {
  assert.deepEqual(combine(["a", "b"], ["c"], "only"), ["c"]);
  assert.deepEqual(combine(["a", "b"], ["b", "c"], "add"), ["a", "b", "c"]);
  assert.deepEqual(combine(["a", "b"], ["b", "c"], "toggle"), ["a", "c"]);
  // Shrinking the box takes back what it let go of (the selection from before the drag stays).
  assert.deepEqual(combine(["a"], [], "add"), ["a"]);
});

test("the area scrolls when the pointer goes past its edge, faster further out", () => {
  assert.equal(autoScrollStep(200, 0, 400), 0);
  assert.ok(autoScrollStep(420, 0, 400) > 0);
  assert.ok(autoScrollStep(-5, 0, 400) < 0);
  assert.ok(autoScrollStep(600, 0, 400) > autoScrollStep(410, 0, 400));
  assert.ok(autoScrollStep(5000, 0, 400) <= 28);
});
