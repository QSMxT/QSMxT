/**
 * A saved dicompare report drawn in the Overview with the page's own styles (the printable HTML
 * stays for a tab of its own): per checked acquisition, a collapsible section with its checks,
 * issues (failed checks) first, marked with a quiet amber dot rather than red, each with what
 * the schema expects and what the DICOMs have; then the acquisitions that were not checked.
 */
import { el } from "../../app/dom.ts";
import type { CheckResult } from "./engine.ts";
import { status, type SavedReport } from "./report.ts";

type Status = ReturnType<typeof status>;

const ORDER: Record<Status, number> = { fail: 0, warning: 1, other: 2, pass: 3 };
const MARK: Record<Status, string> = { fail: "●", warning: "●", other: "○", pass: "✓" };
const WORD: Record<Status, string> = { fail: "Issue", warning: "Warning", other: "Not decided", pass: "Passed" };

/** Splits `s` at commas outside brackets and quotes. */
function splitTop(s: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let quote = "";
  let start = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s[i]!;
    if (quote) {
      if (c === quote && s[i - 1] !== "\\") quote = "";
    } else if (c === "'" || c === '"') quote = c;
    else if ("([{".includes(c)) depth++;
    else if (")]}".includes(c)) depth--;
    else if (c === "," && depth === 0) {
      out.push(s.slice(start, i).trim());
      start = i + 1;
    }
  }
  const last = s.slice(start).trim();
  if (last) out.push(last);
  return out;
}

const unquote = (s: string) => s.replace(/^(['"])(.*)\1$/s, "$2");

/** One value of dicompare's (Python) summary: tuples as DICOM's multi-values (A\B), quotes dropped. */
function one(v: string): string {
  const t = /^\((.*)\)$/s.exec(v.trim());
  return t ? splitTop(t[1]!).map(unquote).join("\\") : unquote(v.trim());
}

/**
 * What the DICOMs have, readable: dicompare reports a rule's values as a Python dict
 * (`{'EchoTime': [6.0, 13.5], 'Count': [8, 8]}`); that becomes a line per field with its distinct
 * values (the counts left out). Anything else is shown as it is.
 */
export function foundLines(value: unknown): string[] {
  if (value === null || value === undefined || value === "") return ["—"];
  if (Array.isArray(value)) return [value.map(String).join(", ")];
  if (typeof value === "object") return [JSON.stringify(value)];
  const s = String(value).trim();
  const dict = /^\{(.*)\}$/s.exec(s);
  if (!dict) return [s];
  const lines: string[] = [];
  for (const pair of splitTop(dict[1]!)) {
    const colon = /^(['"][^'"]*['"]|\w+)\s*:\s*(.*)$/s.exec(pair);
    if (!colon) return [s];
    const key = unquote(colon[1]!);
    if (key === "Count") continue;
    const raw = colon[2]!.trim();
    const list = /^\[(.*)\]$/s.exec(raw);
    const values = list ? [...new Set(splitTop(list[1]!).map(one))] : [one(raw)];
    lines.push(`${key}: ${values.join(", ")}`);
  }
  return lines.length ? lines : [s];
}

function expected(value: unknown): string {
  if (value === null || value === undefined || value === "") return "—";
  if (Array.isArray(value)) return value.map(String).join(", ");
  if (typeof value === "object") return JSON.stringify(value);
  return String(value);
}

/** A check's row: its status, name and message, what is expected, what was found. */
function row(r: CheckResult & Record<string, unknown>): HTMLElement {
  const s = status(r.status);
  const tr = el("tr", `dicompare-check ${s}`);
  const mark = el("td", "dicompare-mark", MARK[s]);
  mark.title = WORD[s];
  const what = el("td", "dicompare-what");
  const rule = typeof r.rule_name === "string" && r.rule_name;
  what.append(el("div", "dicompare-name", rule || r.fieldName || "Check"));
  if (rule && r.fieldName) what.append(el("div", "dicompare-fields", r.fieldName));
  const message = r.message?.trim();
  if (message && !/^(ok|passed\.?)$/i.test(message)) what.append(el("div", "dicompare-message", message));
  const want = el("td", "dicompare-expected");
  want.dataset.label = "Expected";
  want.append(el("span", "", expected(r.expectedValue)));
  const found = el("td", "dicompare-found");
  found.dataset.label = "Found";
  const lines = foundLines(r.actualValue);
  for (const line of lines) found.append(el("div", "", line));
  if (typeof r.actualValue === "string" && lines.join("") !== r.actualValue) found.title = r.actualValue;
  tr.append(mark, what, want, found);
  return tr;
}

/** "8 passed · 2 issues · 1 warning": quiet counts, a small amber dot beside issues and warnings. */
function tally(counts: Record<Status, number>): HTMLElement {
  const box = el("span", "dicompare-tally");
  const parts: [Status, string][] = [["pass", `${counts.pass} passed`], ["fail", `${counts.fail} issue${counts.fail === 1 ? "" : "s"}`], ["warning", `${counts.warning} warning${counts.warning === 1 ? "" : "s"}`]];
  for (const [s, text] of parts) {
    if (!counts[s] && s !== "pass") continue;
    box.append(el("span", `dicompare-tally-part ${s}`, text));
  }
  return box;
}

function countOf(results: { status: string }[]): Record<Status, number> {
  const c: Record<Status, number> = { fail: 0, warning: 0, other: 0, pass: 0 };
  for (const r of results) c[status(r.status)]++;
  return c;
}

/** The report's acquisitions, a collapsible section each (open when something failed or warned), failures first. */
export function inlineReport(report: SavedReport): HTMLElement {
  const box = el("div", "dicompare-report");
  const compliance = [...(report.compliance ?? [])];
  const counts = new Map(compliance.map((c) => [c, countOf(c.results ?? [])] as const));
  compliance.sort((a, b) => (counts.get(b)!.fail - counts.get(a)!.fail) || (counts.get(b)!.warning - counts.get(a)!.warning));
  for (const c of compliance) {
    const n = counts.get(c)!;
    const section = el("details", "dicompare-acq");
    section.open = !!(c.error || n.fail || n.warning) || compliance.length === 1;
    const summary = el("summary", "dicompare-acq-head");
    const acq = report.acquisitions?.find((a) => a.protocolName === c.acquisitionName);
    const title = el("span", "dicompare-acq-name", c.acquisitionName || "Acquisition");
    summary.append(title);
    if (acq?.seriesDescription && acq.seriesDescription !== c.acquisitionName) summary.append(el("span", "dicompare-acq-series", acq.seriesDescription));
    if (typeof acq?.totalFiles === "number") summary.append(el("span", "dicompare-acq-series", `${acq.totalFiles} files`));
    summary.append(c.error ? el("span", "dicompare-tally-part error", "could not be checked") : tally(n));
    section.append(summary);
    if (c.error) section.append(el("p", "dicompare-error", c.error));
    const results = [...(c.results ?? [])].sort((a, b) => ORDER[status(a.status)] - ORDER[status(b.status)]) as (CheckResult & Record<string, unknown>)[];
    if (results.length) {
      const table = el("table", "dicompare-checks");
      const head = table.createTHead().insertRow();
      for (const h of ["", "Check", "Expected", "Found"]) head.append(el("th", "", h));
      const body = table.createTBody();
      for (const r of results) body.append(row(r));
      section.append(table);
    } else if (!c.error) section.append(el("p", "muted", "No checks for this acquisition."));
    box.append(section);
  }
  if (report.not_checked.length) {
    const rest = el("div", "dicompare-unchecked");
    rest.append(el("div", "dicompare-unchecked-head", `Not checked (${report.not_checked.length})`));
    const list = el("ul", "");
    for (const n of report.not_checked) {
      const li = el("li", "");
      li.append(el("span", "dicompare-acq-name", n.name), el("span", "muted", n.reason));
      list.append(li);
    }
    rest.append(list);
    box.append(rest);
  }
  if (report.selection) box.append(el("p", "dicompare-note", report.selection));
  return box;
}

export { tally as dicompareTally, countOf };
