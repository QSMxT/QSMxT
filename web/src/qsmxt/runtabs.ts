/**
 * The run view's Pipeline and Methods tabs: the selected run's steps with their times, the
 * warnings, and the pipeline QSMxT drew (the SVG it writes beside its Mermaid graph: the run's
 * own, else the dataset's), in the page's colours; and the methods text, rendered, with Copy.
 */
import DOMPurify from "dompurify";
import { marked } from "marked";
import type { RunState } from "../model/types.ts";
import type { Vfs } from "./vfs.ts";
import { resourceChart } from "./resources.ts";
import { el } from "../app/dom.ts";


export function seconds(s: number): string {
  return s < 60 ? `${s.toFixed(1)} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}

/** The graph's colours in the page's (its own stylesheet is for a white page). */
const GRAPH_THEME = `
:host { display: block; }
svg { max-width: 100%; height: auto; font-family: var(--font-ui, system-ui), sans-serif; }
.bg { fill: transparent; }
.g-group rect { fill: rgb(var(--brand-rgb) / 0.06); stroke: #2c313b; }
.g-group text { fill: #8a92a0; }
.g-edge path { stroke: #6b7385; }
#g-arrow path { fill: #6b7385; }
.g-label rect { fill: #111318; opacity: 0.9; }
.g-label text, .g-key text, .g-node text, .g-node text.note { fill: #b7bdc8; }
.g-node rect.box { fill: #1a1d24; stroke: #4a5160; }
.g-node text.title, .g-node text.algorithm { fill: #e6e8ec; }
.g-node text.when { fill: #8a92a0; }
.g-node text.run { fill: var(--brand-light); }
.g-node .model rect { fill: rgb(var(--brand-rgb) / 0.12); stroke: var(--brand); }
.g-node .model text { fill: var(--brand-pale); }
.g-node.missing rect.box { fill: rgb(239 68 68 / 0.10); stroke: #ef4444; }
.g-node text.missing, .g-label.missing text { fill: #f87171; }
.g-edge.missing path { stroke: #ef4444; }
#g-arrow-missing path { fill: #ef4444; }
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

/** The Pipeline tab for one run: its graph, its step bars, warnings and memory over time. */
export function pipelinePanel(vfs: Vfs, state: RunState, run: string | undefined): HTMLElement {
  const panel = el("div", "run-pipeline");
  const side = stepsSide(state, run);
  const graph = graphBox(vfs, state, run);
  panel.append(...(graph ? [graph] : []), side);
  return panel;
}

/** One run's (or every run's) step times, warnings and memory over time. */
export function stepsSide(state: RunState, run: string | undefined): HTMLElement {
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
  const resources = which ? state.resources?.[which] : undefined;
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
  body.innerHTML = DOMPurify.sanitize(marked.parse(text, { async: false, breaks: false }));
  panel.append(bar, body);
}
