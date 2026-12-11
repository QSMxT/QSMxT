// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { clampWidth, MIN_WIDTH, parseWidths } from "./colwidths.ts";

test("a column is never narrower than the minimum, and widths are whole pixels", () => {
  assert.equal(clampWidth(3), MIN_WIDTH);
  assert.equal(clampWidth(120.6), 121);
  assert.equal(clampWidth(1e6), 1200);
});

test("stored widths are read back, anything else dropped", () => {
  assert.deepEqual(parseWidths('{"Subject": 80, "Scanner": 240.4}'), { Subject: 80, Scanner: 240 });
  assert.deepEqual(parseWidths('{"Subject": "wide", "Run": -4, "Acq": 10}'), { Acq: MIN_WIDTH });
  assert.deepEqual(parseWidths("not json"), {});
  assert.deepEqual(parseWidths("[1, 2]"), {});
  assert.deepEqual(parseWidths(null), {});
});
