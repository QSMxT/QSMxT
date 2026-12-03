/**
 * The run view's Pipeline and Methods tabs: the selected run's steps with their times, the
 * warnings, and the pipeline QSMxT drew (the SVG it writes beside its Mermaid graph: the run's
 * own, else the dataset's), in the page's colours; and the methods text, rendered, with Copy.
 */
import DOMPurify from "dompurify";
import { marked } from "marked";
import type { RunState } from "./runview.ts";
import type { Vfs } from "./vfs.ts";
import { peakBytes, readResources, resourceChart } from "./resources.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export function seconds(s: number): string {
  return s < 60 ? `${s.toFixed(1)} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}

/** The graph's colours in the page's (its own stylesheet is for a white page). */
const GRAPH_THEME = `
:host { display: block; }
svg { max-width: 100%; height: auto; font-family: system-ui, sans-serif; }
.bg { fill: transparent; }
.g-group rect { fill: rgb(157 107 255 / 0.06); stroke: #2c313b; }
.g-group text { fill: #8a92a0; }
.g-edge path { stroke: #6b7385; }
#g-arrow path { fill: #6b7385; }
.g-label rect { fill: #111318; opacity: 0.9; }
.g-label text, .g-key text, .g-node text, .g-node text.note { fill: #b7bdc8; }
.g-node rect.box { fill: #1a1d24; stroke: #4a5160; }
.g-node text.title, .g-node text.algorithm { fill: #e6e8ec; }
.g-node text.when { fill: #8a92a0; }
.g-node text.run { fill: #b79cff; }
.g-node .model rect { fill: rgb(157 107 255 / 0.12); stroke: #9d6bff; }
.g-node .model text { fill: #cdb4ff; }
`;

/** The pipeline graph QSMxT wrote for `run` (its own, as it ran), else the dataset's. */
export function graphOf(vfs: Vfs, state: RunState, run: string | undefined): string | undefined {
  const all: string[] = [];
  try {
    for (const [path] of vfs.walk(state.outputDir)) if (path.endsWith("_pipeline.svg") || path.endsWith("/pipeline.svg")) all.push(path);
  } catch {}
  const tokens = (run ?? "").split("_").filter((t) => t.includes("-"));
  const own = run ? all.filter((p) => {
    const name = p.split("/").pop()!;
    return tokens.length > 0 && tokens.every((t) => name.includes(t)) || p.includes(`/${run}/`);
  }) : [];
  return own.find((p) => p.includes("desc-ran")) ?? own[0] ?? all.find((p) => p.endsWith(`${state.outputDir}/pipeline.svg`)) ?? all[0];
}

/** The pipeline graph QSMxT drew, in the page's colours (shadow DOM keeps its sheet to itself). */
export function graphBox(vfs: Vfs, state: RunState, run: string | undefined): HTMLElement | undefined {
  const live = !state.finished && !state.saved;
  const graph = graphOf(vfs, state, run);
  if (!graph && !live) return undefined;
  const box = el("div", "run-pipeline-graph");
  box.append(el("h3", "", graph?.includes("desc-ran") ? "Pipeline, as it ran" : live ? "Pipeline, as planned" : "Pipeline"));
  if (!graph) {
    // A run going: QSMxT draws it as it writes the run's outputs.
    box.append(el("p", "muted", "The graph appears when the run starts writing outputs."));
    return box;
  }
  const host = el("div", "run-graph");
  const root = host.attachShadow({ mode: "open" });
  // Read from where it is kept (with qsmxt web, the server: it may not be here yet).
  void vfs.load(graph).then((bytes) => fillGraph(root, new TextDecoder().decode(bytes)),
    () => root.append(live ? "The graph appears when the run starts writing outputs." : "The pipeline graph could not be read."));
  if (live) box.append(el("p", "muted run-graph-note", "Updates as runs finish."));
  box.append(host);
  return box;
}

/** QSMxT's pipeline graph (SVG text) in `root`, in the page's colours. */
function fillGraph(root: ShadowRoot, svg: string): void {
  const style = document.createElement("style");
  style.textContent = GRAPH_THEME;
  const body = document.createElement("div");
  body.innerHTML = DOMPurify.sanitize(svg, { USE_PROFILES: { svg: true, svgFilters: true }, ADD_TAGS: ["style"] });
  root.append(body, style);
}

/** A pipeline graph (SVG text) as an element, in the page's colours (the Pipeline details tab). */
export function graphElement(svg: string): HTMLElement {
  const host = el("div", "run-graph");
  fillGraph(host.attachShadow({ mode: "open" }), svg);
  return host;
}

/** A methods text (Markdown) rendered, with Copy; `where` says where it is from. */
export function methodsElement(text: string, where: string, note: (text: string) => void): HTMLElement {
  const panel = el("div", "run-methods-tab");
  fillMethods(panel, text, false, note, where);
  return panel;
}

const label = (run: string) => run.replace(/_/g, " · ");

/** The steps each run computed, with their times (in order). */
function stepTimes(state: RunState, run: string): { label: string; seconds: number }[] {
  return state.steps.filter((x) => x.run === run && !x.cached && x.seconds !== undefined && !x.failed).map((x) => ({ label: x.label, seconds: x.seconds! }));
}

/**
 * The Pipeline tab over every run: each step's time across the runs (its range, median and each
 * run as a dot), each run's total, the slowest, and each run's peak memory; then the runs, each
 * opening its own detail (`openRun`).
 */
export function pipelineOverview(vfs: Vfs, state: RunState, openRun: (run: string) => void): HTMLElement {
  const panel = el("div", "run-pipeline");
  const stats = el("div", "run-pipeline-stats");
  const runs = state.runs;
  const times = new Map(runs.map((r) => [r, stepTimes(state, r)]));
  const labels: string[] = [];
  for (const r of runs) for (const t of times.get(r)!) if (!labels.includes(t.label)) labels.push(t.label);
  if (labels.length) {
    stats.append(el("h3", "", `Steps across ${runs.length} runs`));
    const max = Math.max(...[...times.values()].flat().map((t) => t.seconds), 1);
    const table = el("div", "step-strips");
    for (const l of labels) {
      const per = runs.map((r) => [r, times.get(r)!.find((t) => t.label === l)?.seconds] as const).filter(([, v]) => v !== undefined) as [string, number][];
      const values = per.map(([, v]) => v).sort((a, b) => a - b);
      const median = values[Math.floor(values.length / 2)];
      const row = el("div", "step-strip");
      row.append(el("span", "step-strip-label", l));
      const track = el("span", "step-strip-track");
      const range = el("span", "step-strip-range");
      range.style.left = `${(100 * values[0]) / max}%`;
      range.style.width = `${Math.max(0.5, (100 * (values[values.length - 1] - values[0])) / max)}%`;
      const mid = el("span", "step-strip-median");
      mid.style.left = `${(100 * median) / max}%`;
      track.append(range, mid);
      for (const [r, v] of per) {
        const dot = el("span", "step-strip-dot");
        dot.style.left = `${(100 * v) / max}%`;
        dot.title = `${label(r)}: ${seconds(v)}`;
        track.append(dot);
      }
      row.append(track, el("span", "step-strip-time", `${seconds(median)}${values.length > 1 ? ` (${seconds(values[0])}–${seconds(values[values.length - 1])})` : ""}`));
      table.append(row);
    }
    stats.append(table);
  } else {
    stats.append(el("p", "muted", state.finished ? "No step times recorded." : "Steps appear here as the runs go."));
  }
  // Each run: its total, its peak memory; the slowest first.
  const totals = runs.map((r) => [r, times.get(r)!.reduce((n, t) => n + t.seconds, 0)] as const).sort((a, b) => b[1] - a[1]);
  const longest = Math.max(...totals.map(([, t]) => t), 1);
  const list = el("div", "run-pipeline-runs");
  list.append(el("h3", "", "Runs, slowest first"));
  for (const [r, total] of totals) {
    const row = el("button", "run-pipeline-run");
    row.type = "button";
    row.title = `${label(r)}: its steps, warnings and memory over time`;
    const bar = el("span", "bar");
    bar.style.width = `${Math.max(1, (100 * total) / longest)}%`;
    const track = el("span", "run-pipeline-run-track");
    track.append(bar);
    const peak = state.peaks?.[r] ?? peakBytes(readResources(vfs, state.outputDir, r));
    row.append(el("span", "run-pipeline-run-name", label(r)), track, el("span", "run-pipeline-run-time", total ? seconds(total) : "–"),
      el("span", "run-pipeline-run-mem", peak ? `${(peak / 1e9).toFixed(1)} GB` : ""));
    row.addEventListener("click", () => openRun(r));
    list.append(row);
  }
  const right = el("div", "run-pipeline-side");
  right.append(stats, list);
  const graph = graphBox(vfs, state, undefined);
  panel.append(...(graph ? [graph] : []), right);
  return panel;
}

/** The Pipeline tab for one run: its graph, its step bars, warnings and memory over time. */
export function pipelinePanel(vfs: Vfs, state: RunState, run: string | undefined): HTMLElement {
  const panel = el("div", "run-pipeline");
  const side = stepsSide(vfs, state, run);
  const graph = graphBox(vfs, state, run);
  panel.append(...(graph ? [graph] : []), side);
  return panel;
}

/** One run's (or every run's) step times, warnings and memory over time. */
export function stepsSide(vfs: Vfs, state: RunState, run: string | undefined): HTMLElement {
  const side = el("div", "run-pipeline-side");
  const one = state.runs.length > 1 ? run : undefined;
  const ran = state.steps.filter((x) => !x.cached && x.seconds !== undefined && !x.failed && (!one || x.run === one));
  if (ran.length) {
    const total = ran.reduce((n, x) => n + x.seconds!, 0);
    const cached = state.steps.filter((x) => x.cached && (!one || x.run === one)).length;
    side.append(el("h3", "", `Steps${one ? ` · ${label(one)}` : ""} · ${seconds(total)}${cached ? ` · ${cached} cached` : ""}`));
    const table = el("table", "run-timings");
    const slowest = Math.max(...ran.map((x) => x.seconds!));
    for (const step of ran) {
      const row = table.insertRow();
      row.insertCell().textContent = step.label;
      const bar = row.insertCell();
      const fill = el("span", "bar");
      fill.style.width = `${Math.max(2, (100 * step.seconds!) / slowest)}%`;
      bar.append(fill);
      row.insertCell().textContent = seconds(step.seconds!);
    }
    side.append(table);
  } else {
    side.append(el("p", "muted", state.finished ? "No step times recorded." : "Steps appear here as the run goes."));
  }
  if (state.warnings.length) {
    side.append(el("h3", "", `Warnings · ${state.warnings.length}`));
    const list = el("ul", "run-warning-list");
    list.append(...state.warnings.map((w) => el("li", "", w)));
    side.append(list);
  }
  side.append(el("h3", "", "Memory over time"));
  // One run's (the run shown, or the only one).
  const which = run ?? (state.runs.length === 1 ? state.runs[0] : undefined);
  const resources = which ? readResources(vfs, state.outputDir, which) : undefined;
  if (resources && (resources.samples.length || resources.steps.length)) side.append(resourceChart(resources));
  else side.append(el("p", "muted", "No resource data for this run."));
  return side;
}

/** The Methods tab's content: the methods text, rendered, with Copy. */
export function methodsPanel(vfs: Vfs, state: RunState, note: (text: string) => void): HTMLElement {
  const panel = el("div", "run-methods-tab");
  // While a run goes on: the methods text QSMxT writes from its plan, when it has one.
  const live = !state.finished && !state.saved;
  const draft = `${state.outputDir}/methods.md`;
  const path = state.finished?.methods ?? (vfs.exists(draft) ? draft : undefined);
  if (!path) {
    panel.append(el("p", "muted", state.finished ? "QSMxT wrote no methods text for these results." : "The methods text appears as the run goes."));
    return panel;
  }
  void vfs.load(path).then((bytes) => fillMethods(panel, new TextDecoder().decode(bytes), live, note),
    () => panel.append(el("p", "muted", live ? "The methods text appears as the run goes." : `${path} could not be read.`)));
  return panel;
}

/** The first line QSMxT writes on a methods text not final yet (`qsmxt_io::dataset::PROVISIONAL`). */
const PROVISIONAL = "<!-- qsmxt: provisional -->";

function fillMethods(panel: HTMLElement, raw: string, live: boolean, note: (text: string) => void, from = "Written by QSMxT to methods.md"): void {
  // Provisional (as planned, or from the runs finished so far): said so, the marker never shown.
  const provisional = raw.startsWith(PROVISIONAL);
  const text = provisional ? raw.slice(PROVISIONAL.length).replace(/^\r?\n/, "") : raw;
  live ||= provisional;
  const bar = el("div", "run-methods-bar");
  const copy = el("button", "run-copy", "Copy");
  copy.type = "button";
  copy.title = "Copy the methods text (Markdown, with its references)";
  copy.addEventListener("click", () => void navigator.clipboard?.writeText(text).then(() => note("Methods text copied"), () => note("Could not copy")));
  const where = el("span", "muted", from);
  if (live) where.append(el("span", "run-methods-provisional", " · Updates as runs finish"));
  bar.append(where, copy);
  const body = el("div", "markdown run-methods");
  body.innerHTML = DOMPurify.sanitize(marked.parse(text, { async: false }));
  panel.append(bar, body);
}
