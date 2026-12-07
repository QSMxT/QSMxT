// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { neurodeskHosted } from "./neurodesk.ts";

const html = (attributes: string[]) => ({ hasAttribute: (name: string) => attributes.includes(name) });

test("the page is Neurodesk-hosted only when the catalogue's build marked it", () => {
  assert.equal(neurodeskHosted(html(["data-neurodesk-app", "data-neurodesk-shell"])), true);
  assert.equal(neurodeskHosted(html(["lang"])), false);
});
