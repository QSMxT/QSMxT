/**
 * Where qsmxt.wasm comes from, and its bytes as the compiler takes them. A host may serve it
 * gzipped (QSMxT releases attach `qsmxt-<tag>-wasm32-wasip1-threads.wasm.gz`, a quarter of the
 * size, under the 25 MiB per-file limit some static hosts have): such a body is inflated here.
 * Whether it is gzip is read from its first bytes, not its name, so a host that already
 * decoded it (Content-Encoding: gzip) is handled too.
 */

const GZIP_MAGIC = [0x1f, 0x8b];

/** The module's URL: `?wasm=URL`, else the host's `<meta name="qsmxt-wasm">`, else qsmxt/qsmxt.wasm. */
export function wasmUrl(params: URLSearchParams, meta: string | undefined, base: string): string {
  return new URL(params.get("wasm") ?? meta ?? "qsmxt/qsmxt.wasm", base).href;
}

/** The body as wasm bytes: inflated when it starts as gzip, otherwise as it is. */
export function wasmBytes(body: ReadableStream<Uint8Array>): ReadableStream<Uint8Array> {
  const reader = body.getReader();
  let first: Uint8Array | undefined = new Uint8Array(0);
  // Enough of the start to tell gzip (two bytes), however the host chunks it.
  const head = async (): Promise<Uint8Array> => {
    while (first && first.length < GZIP_MAGIC.length) {
      const { done, value } = await reader.read();
      if (done) break;
      const joined = new Uint8Array(first.length + value.length);
      joined.set(first);
      joined.set(value, first.length);
      first = joined;
    }
    return first ?? new Uint8Array(0);
  };
  const raw = new ReadableStream<Uint8Array>({
    async pull(controller) {
      if (first) {
        const start = first;
        first = undefined;
        if (start.length) controller.enqueue(start);
        return;
      }
      const { done, value } = await reader.read();
      if (done) controller.close();
      else controller.enqueue(value);
    },
    cancel(reason) { return reader.cancel(reason); },
  }, { highWaterMark: 0 }); // pulled only once the start has been read
  let out: ReadableStreamDefaultReader<Uint8Array> | undefined;
  return new ReadableStream<Uint8Array>({
    async pull(controller) {
      if (!out) {
        const start = await head();
        const gzipped = GZIP_MAGIC.every((byte, i) => start[i] === byte);
        const inflate = new DecompressionStream("gzip") as unknown as TransformStream<Uint8Array, Uint8Array>;
        out = (gzipped ? raw.pipeThrough(inflate) : raw).getReader();
      }
      const { done, value } = await out.read();
      if (done) controller.close();
      else controller.enqueue(value);
    },
    cancel(reason) { return out ? out.cancel(reason) : reader.cancel(reason); },
  });
}
