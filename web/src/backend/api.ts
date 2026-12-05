/**
 * The page protocol v1's requests (crates/qsmxt-protocol/PROTOCOL.md §3): one typed call, its
 * reply's result or a failure carrying QSMxT's error (the page branches on its `code` only).
 */
import type { ApiError, Method, ParamsOf, ResultOf } from "../protocol/index.ts";

export class ApiFailure extends Error {
  constructor(readonly error: ApiError) {
    super(error.message);
  }

  get code(): ApiError["code"] {
    return this.error.code;
  }
}

/** A v1 request: its result, or an `ApiFailure`. */
export type Call = <M extends Method>(method: M, ...params: ParamsOf<M> extends undefined ? [] : [ParamsOf<M>]) => Promise<ResultOf<M>>;

/** The text of a request line. */
export function requestText(id: number, method: string, params: unknown): string {
  return JSON.stringify(params === undefined ? { id, method } : { id, method, params });
}

/** A reply's outcome (`{id, ok, result}` / `{id, ok: false, error}`). */
export function settle(reply: { ok?: boolean; result?: unknown; error?: unknown }, resolve: (v: unknown) => void, reject: (e: Error) => void): void {
  if (reply.ok) resolve(reply.result);
  else {
    const error = (reply.error && typeof reply.error === "object" ? reply.error : { code: "internal", message: String(reply.error ?? "failed") }) as ApiError;
    reject(new ApiFailure(error));
  }
}
