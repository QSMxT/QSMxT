/**
 * QSMxT's page protocol (crates/qsmxt-protocol/PROTOCOL.md): the generated types, plus the few
 * helpers TypeScript needs to use them. Written by hand; `generated/` is not.
 */
import type { Reply, Request } from "./generated/index.ts";

export type * from "./generated/index.ts";
export * from "./datapath.ts";

/** A method's name. */
export type Method = Request["method"];

/** The params a method takes. */
export type ParamsOf<M extends Method> = Extract<Request, { method: M }> extends { params: infer P } ? P : undefined;

/** What a method answers. */
export type ResultOf<M extends Method> = Extract<Reply, { method: M }> extends { result: infer R } ? R : undefined;

/** The protocol this page speaks (crates/qsmxt-protocol: `PROTOCOL`). */
export const PROTOCOL = 1;
