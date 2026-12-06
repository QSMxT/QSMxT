/**
 * Why runs failed, in the Dataset tab's Data view: a one-line summary in the header ("1 run failed
 * at Brain mask · Show") and a pop-over with each error in full (its step, run, message, when),
 * opened from the summary, a failed step's pill in Processing, a failed step in the sidebar, or a
 * tile's ✗. Read from the run state: a run going's `run_done`, or, read back, QSMxT's status
 * (`results.get`: each run's error, the step it ended on and when), so it outlives a reload.
 */
import { dismissible, place, runLabel } from "../../runhead.ts";
import { el } from "../../../app/dom.ts";
import type { RunState } from "../../../model/types.ts";
import type { RunView } from "./view.ts";
import "./failures.css";

/** One failed run (or a run as a whole that failed before its runs did: `run` ""). */
export interface Failure {
  run: string;
  /** Its results folder. */
  source: string;
  /** Its step's id and name, where known. */
  step?: string;
  label?: string;
  message: string;
  /** When (Unix seconds), where known. */
  at?: number;
}

/** The state whose failures the Data view shows: the active reconstruction's (none on Inputs). */
function shownState(v: RunView): RunState {
  const s = v.state;
  return s.sources && s.saved ? v.activeState() : s;
}

/** The step a failed run stopped at: its end's, else its step that did not finish. */
function stepOf(st: RunState, run: string): { step?: string; label?: string } {
  const end = st.done?.[run];
  if (end?.step) return { step: end.step, label: end.label ?? end.step };
  const s = st.steps.filter((x) => x.run === run && (x.failed || x.stopped)).pop();
  return s ? { step: s.step, label: s.label } : {};
}

/** The failures the Data view shows now (its active reconstruction's), runs and groups. */
export function failures(v: RunView): Failure[] {
  const st = shownState(v);
  const keys = [...st.runs, ...Object.keys(st.groups ?? {})];
  const out: Failure[] = [];
  for (const run of keys) {
    const end = st.done?.[run];
    if (!end || end.ok || !end.error) continue;
    out.push({ run, source: st.outputDir, ...stepOf(st, run), message: end.error, at: end.at });
  }
  // A run that failed as a whole (refused, or ended before its runs said why).
  if (!out.length && st.finished && !st.finished.ok && st.finished.error && !st.finished.stopped) out.push({ run: "", source: st.outputDir, message: st.finished.error });
  return out;
}

/** The failures of `run` (at `step`, when given). */
export function failuresOf(v: RunView, run: string, step?: string): Failure[] {
  return failures(v).filter((f) => f.run === run && (!step || !f.step || f.step === step));
}

/** The failures at `step`, of the runs shown. */
export function failuresAt(v: RunView, step: string): Failure[] {
  return failures(v).filter((f) => f.step === step);
}

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** Where they failed, as a phrase: "at Brain mask", "2 at Brain mask, 1 at Inversion". */
function where(list: Failure[]): string {
  const by = new Map<string, number>();
  for (const f of list) by.set(f.label ?? "", (by.get(f.label ?? "") ?? 0) + 1);
  if (by.size === 1) {
    const [label] = by.keys();
    return label ? ` at ${label}` : "";
  }
  return `: ${[...by].map(([label, n]) => `${n} at ${label || "an unknown step"}`).join(", ")}`;
}

/** The header's summary ("1 run failed at Brain mask · Show"), or nothing without failures. */
export function summary(v: RunView): HTMLElement | undefined {
  // Not on the Overview (it lists every reconstruction's own state).
  if (v.tab === "overview") return undefined;
  const list = failures(v);
  if (!list.length) return undefined;
  const runs = list.filter((f) => f.run);
  const text = runs.length ? `${plural(runs.length, v.state.groups && runs.every((f) => v.isGroup(f.run)) ? "group" : "run")} failed${where(runs)}` : "The run failed";
  const b = el("button", "run-fail-summary");
  b.type = "button";
  b.append(el("span", "run-fail-mark", "✗"), el("span", "run-fail-text", text), el("span", "run-fail-show", "Show"));
  b.title = "Why: each error in full, with its log";
  b.setAttribute("aria-haspopup", "dialog");
  b.addEventListener("click", () => openFailures(v, b, list));
  return b;
}

/** `message` with its command-line flags as code. */
function messageOf(message: string): HTMLElement {
  const p = el("p", "fail-message");
  let at = 0;
  for (const m of message.matchAll(/--[A-Za-z][\w-]*/g)) {
    if (m.index! > at) p.append(message.slice(at, m.index));
    p.append(el("code", "", m[0]));
    at = m.index! + m[0].length;
  }
  if (at < message.length) p.append(message.slice(at));
  return p;
}

/** When, as people read it: today's as a time, else a date and time. */
function whenOf(at: number): string {
  const d = new Date(at * 1000);
  const today = new Date().toDateString() === d.toDateString();
  return today ? `today ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}` : d.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}

/** The folder's name as the view calls it. */
function sourceName(v: RunView, source: string): string | undefined {
  return v.state.sources?.find((x) => x.deriv === source)?.name ?? v.state.variant;
}

/** The log of a failure: the newest of this dataset's logs that says it, at the error; else the folder's `qsmxt.log`. */
function showLog(v: RunView, f: Failure): void {
  const needle = f.message.slice(0, 80);
  const logs = v.host.logs?.of(v.state.bidsDir) ?? [];
  for (const log of [...logs].reverse()) {
    const row = log.find?.(needle);
    if (row === undefined) continue;
    v.showLog(log.id);
    requestAnimationFrame(() => requestAnimationFrame(() => log.scrollTo?.(row)));
    return;
  }
  if (f.source) v.host.openFile(`${f.source}/qsmxt.log`);
}

/** The obvious next step after a failure at its step, if there is one. */
function nextAction(v: RunView, f: Failure, runs: string[], close: () => void): HTMLButtonElement | undefined {
  const st = shownState(v);
  const button = (label: string, title: string, run: () => void) => {
    const b = el("button", "fail-action primary", label);
    b.type = "button";
    b.title = title;
    b.addEventListener("click", () => {
      close();
      run();
    });
    return b;
  };
  const one = runs.find((r) => !v.isGroup(r));
  // The brain mask: Tune mask (the TUI's Masking section with a live preview of this run).
  if (one && v.host.tuneMask && (/^mask/.test(f.step ?? "") || /brain mask/i.test(f.message))) {
    return button("Tune mask…", "Load this reconstruction's settings into the TUI's Masking section and preview this run's mask beside it", () => v.host.tuneMask?.({ ...st, outputDir: f.source }, one));
  }
  // Stopped part-way: run it again, as it was.
  if (/^interrupted|^Stopped|stopped before/i.test(f.message) && v.host.rerun && !v.state.sources && runs.length) {
    return button("Re-run", "Run it again, with the same settings", () => v.host.rerun?.({ ...st, outputDir: f.source }, runs));
  }
  // A setting refused: the TUI on these runs, to change it.
  if (/configuration|setting|--[a-z]/i.test(f.message) && v.host.tuiOn && runs.length && !runs.some((r) => v.isGroup(r))) {
    return button("Open in TUI…", "Change the settings in the TUI, on these runs", () => v.host.tuiOn?.(v.state.bidsDir, runs));
  }
  return undefined;
}

/**
 * The pop-over: each distinct error (identical messages together) with its step, runs, when,
 * the message in full, Show log, Copy, and the next step where there is an obvious one. Esc, a
 * click outside or ✕ closes it.
 */
export function openFailures(v: RunView, anchor: HTMLElement, list: Failure[]): void {
  document.querySelector(".fail-pop")?.remove();
  if (!list.length) return;
  const pop = el("div", "fail-pop");
  pop.role = "dialog";
  pop.setAttribute("aria-label", "Why it failed");
  let close = () => {};
  const head = el("div", "fail-head");
  const runs = list.filter((f) => f.run).length;
  head.append(el("strong", "", runs > 1 ? `${runs} failed` : list[0].label ? `${list[0].label} failed` : "Failed"));
  const x = el("button", "fail-close", "✕");
  x.type = "button";
  x.title = "Close (Esc)";
  x.setAttribute("aria-label", "Close");
  x.addEventListener("click", () => {
    close();
    anchor.focus();
  });
  head.append(x);
  pop.append(head);
  // Identical messages together.
  const groups = new Map<string, Failure[]>();
  for (const f of list) groups.set(`${f.step ?? ""}\u0000${f.message}`, [...(groups.get(`${f.step ?? ""}\u0000${f.message}`) ?? []), f]);
  const body = el("div", "fail-body");
  for (const same of groups.values()) {
    const f = same[0];
    const keys = same.map((x) => x.run).filter(Boolean);
    const box = el("section", "fail-item");
    const meta = el("dl", "fail-meta");
    const row = (k: string, value: string | HTMLElement) => {
      const dd = el("dd");
      dd.append(value);
      meta.append(el("dt", "", k), dd);
    };
    if (f.label) row("Step", f.label);
    if (keys.length) {
      const names = keys.map((k) => v.keyLabel(k) || runLabel(k));
      row(keys.length > 1 ? `Runs (${keys.length})` : v.isGroup(keys[0]) ? "Group" : "Run", names.length > 6 ? `${names.slice(0, 5).join(", ")} and ${names.length - 5} more` : names.join(", "));
    }
    const name = sourceName(v, f.source);
    if (name) row("Pipeline", name);
    const ats = same.map((x) => x.at).filter((t): t is number => t !== undefined);
    if (ats.length) row("When", whenOf(Math.max(...ats)));
    box.append(meta, messageOf(f.message));
    const actions = el("div", "fail-actions");
    const next = nextAction(v, f, keys, () => close());
    if (next) actions.append(next);
    const log = el("button", "fail-action", "Show log");
    log.type = "button";
    log.title = "This run's log, at the error (the Log tab, else the pipeline's qsmxt.log)";
    log.addEventListener("click", () => {
      close();
      showLog(v, f);
    });
    const copy = el("button", "fail-action", "Copy");
    copy.type = "button";
    copy.title = "Copy the error";
    copy.addEventListener("click", () => {
      const text = `${keys.length ? `${keys.map(runLabel).join(", ")}: ` : ""}${f.label ? `${f.label} failed\n` : ""}${f.message}`;
      void navigator.clipboard?.writeText(text).then(() => v.host.note?.("Error copied"), () => v.host.note?.("Could not copy"));
    });
    actions.append(log, copy);
    box.append(actions);
    body.append(box);
  }
  pop.append(body);
  place(pop, anchor);
  close = dismissible(pop, anchor, () => {});
  pop.querySelector<HTMLButtonElement>(".fail-action")?.focus();
}
