/**
 * `DataPath` (PROTOCOL.md §5): a path inside the served root, relative, `/`-separated, with no
 * `.`/`..`/empty segment. The page shows it as `/data/<path>`. QSMxT checks every one it is
 * given; these helpers only convert.
 */
import type { DataPath } from "./generated/DataPath.ts";

/** `/data/<path>` (the root: `/data`). */
export function toPage(path: DataPath): string {
  return path ? `/data/${path}` : "/data";
}

/** From the page's `/data/…` (or a data path already). */
export function fromPage(text: string): DataPath {
  if (text === "/data" || text === "/data/") return "";
  return text.startsWith("/data/") ? text.slice(6).replace(/\/+$/, "") : text.replace(/^\/+/, "").replace(/\/+$/, "");
}

export function join(base: DataPath, rest: string): DataPath {
  const r = rest.replace(/^\/+/, "").replace(/\/+$/, "");
  return !base ? r : !r ? base : `${base}/${r}`;
}

export function parent(path: DataPath): DataPath {
  const i = path.lastIndexOf("/");
  return i < 0 ? "" : path.slice(0, i);
}

export function name(path: DataPath): string {
  return path.slice(path.lastIndexOf("/") + 1);
}
