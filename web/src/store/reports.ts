/**
 * Each dataset's last check (its `qsmxt validate` report) this page knew, kept across reloads
 * (localStorage) so the dataset view has its runs straight after a reload, while QSMxT checks the
 * dataset again (during a run, say). A fresh report always wins: this is only read when there is
 * none. Keyed by the server's root and the dataset's page path; the last few datasets are kept.
 */
import { realRootOf } from "../app/paths.ts";
import type { ValidateReport } from "../qsmxt/recognise.ts";

const KEY = "qsmxt-last-reports";
const KEEP = 20;

/** By `root|bids`, the most recently seen last. */
let cache: Map<string, ValidateReport> | undefined;

function keyOf(bids: string): string {
  return `${realRootOf() ?? "browser"}|${bids}`;
}

function load(): Map<string, ValidateReport> {
  if (cache) return cache;
  cache = new Map();
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "[]") as [string, ValidateReport][];
    if (Array.isArray(saved)) for (const [k, r] of saved) if (typeof k === "string" && r && Array.isArray(r.runs)) cache.set(k, r);
  } catch { /* none kept */ }
  return cache;
}

/** Notes `report` as `bids`'s latest (stored only when it changed). */
export function rememberReport(bids: string, report: ValidateReport): void {
  const all = load();
  const key = keyOf(bids);
  const before = all.get(key);
  if (before === report) return;
  // The same report again (QSMxT checked it again): nothing to store.
  if (before !== undefined && JSON.stringify(before) === JSON.stringify(report)) {
    all.set(key, report);
    return;
  }
  all.delete(key);
  all.set(key, report);
  while (all.size > KEEP) all.delete(all.keys().next().value as string);
  try {
    localStorage.setItem(KEY, JSON.stringify([...all]));
  } catch { /* storage full or blocked: kept in memory only */ }
}

/** The last report known for `bids` (this page's, or one before a reload). */
export function lastReport(bids: string): ValidateReport | undefined {
  return load().get(keyOf(bids));
}
