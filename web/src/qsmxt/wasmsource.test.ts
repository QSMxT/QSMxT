// npm --prefix web test
import { test } from "node:test";
import assert from "node:assert/strict";
import { gzipSync } from "node:zlib";
import { wasmBytes, wasmUrl } from "./wasmsource.ts";

const MODULE = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 7, 8, 9]);

/** A body delivered in chunks of `size` bytes, as a host may chunk it. */
function body(bytes: Uint8Array, size: number): ReadableStream<Uint8Array> {
  let at = 0;
  return new ReadableStream({
    pull(controller) {
      if (at >= bytes.length) return controller.close();
      controller.enqueue(bytes.slice(at, at + size));
      at += size;
    },
  });
}

async function read(stream: ReadableStream<Uint8Array>): Promise<Uint8Array> {
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

test("a gzipped qsmxt.wasm is inflated, however it is chunked", async () => {
  const gz = new Uint8Array(gzipSync(MODULE));
  for (const size of [1, 2, 5, gz.length]) assert.deepEqual(await read(wasmBytes(body(gz, size))), MODULE);
});

test("a plain qsmxt.wasm, or one the host already inflated, is passed on as it is", async () => {
  for (const size of [1, 3, MODULE.length]) assert.deepEqual(await read(wasmBytes(body(MODULE, size))), MODULE);
});

test("the module's URL: ?wasm= first, then the host's meta, then qsmxt/qsmxt.wasm", () => {
  const base = "https://example.org/qsmbly/";
  assert.equal(wasmUrl(new URLSearchParams("wasm=https://x.org/q.wasm"), "qsmxt/qsmxt.wasm.gz", base), "https://x.org/q.wasm");
  assert.equal(wasmUrl(new URLSearchParams(""), "qsmxt/qsmxt.wasm.gz", base), "https://example.org/qsmbly/qsmxt/qsmxt.wasm.gz");
  assert.equal(wasmUrl(new URLSearchParams(""), undefined, base), "https://example.org/qsmbly/qsmxt/qsmxt.wasm");
});
