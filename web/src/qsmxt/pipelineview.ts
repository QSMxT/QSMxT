/**
 * The "Pipeline · <name>" tab (from the Pipelines sidebar): what a pipeline is, from
 * `qsmxt pipelines show <name> --json`: its name, kind and description, its actions, the graph it
 * plans (on a typical scan, or a dataset's run), the methods text it would write (with Copy), and
 * the settings it changes from QSMxT's defaults.
 */
import { graphElement, methodsElement } from "./runtabs.ts";
import type { MenuEntry } from "./runhead.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

/** `qsmxt pipelines show --json`. */
export interface PipelineDetails {
  name: string;
  id: string;
  kind: "builtin" | "toolbox" | "saved" | "dataset";
  description: string;
  toolbox: string | null;
  source: string | null;
  note: string | null;
  path: string | null;
  settings_differing_from_defaults: { path: string; label: string; from: string; to: string }[];
  planned_on: "typical scan" | { run: string };
  methods: string;
  graph_svg: string;
}

const KIND: Record<PipelineDetails["kind"], string> = { builtin: "Built in", toolbox: "Toolbox", saved: "Saved", dataset: "Dataset copy" };

export interface PipelineViewHost {
  /** `qsmxt <args>`, quietly. */
  quiet(args: string[]): Promise<{ code: number; stdout: string; stderr?: string }>;
  note(text: string): void;
  /** The pipeline's actions (Open in TUI, Run on…, Duplicate, Export…), their menu at `anchor`. */
  actions(anchor: HTMLElement): MenuEntry[];
}

/** What a reconstruction's Pipeline tab puts in place of, or beside, what `pipelines show` says. */
export interface PipelineViewOptions {
  /** The run it is planned on (`--run`, with `bids`). */
  run?: string;
  /** In place of the pipeline's own name and kind (a reconstruction's). */
  title?: string;
  kind?: string;
  /** Lines under the header ("ran 18:04 · 3 min · QSMxT 9.1 · planned on …"). */
  facts?: string[];
  /** A note above everything (Inputs: QSMxT defaults' plan). */
  note?: string;
  /** The graph as the run drew it, in place of the planned one. */
  graph?: HTMLElement;
  /** The methods text as written, in place of the planned one. */
  methods?: HTMLElement;
  /** More, under the settings (the steps' times and memory). */
  extra?: HTMLElement;
}

export class PipelineView {
  readonly element = el("div", "pipeline-view");

  /** `arg`: what `qsmxt pipelines show` takes; `bids` (`run`): the dataset (and run) it is planned on. */
  constructor(private readonly host: PipelineViewHost, private readonly arg: string, private readonly bids?: string, private readonly unavailable?: string, private readonly options: PipelineViewOptions = {}) {
    this.element.append(el("p", "muted", "Reading the pipeline…"));
    void this.load();
  }

  private async load(): Promise<void> {
    const r = await this.host.quiet(["pipelines", "show", this.arg, "--json", ...(this.bids ? ["--bids", this.bids] : []), ...(this.bids && this.options.run ? ["--run", this.options.run] : [])]);
    let d: PipelineDetails;
    try {
      if (r.code !== 0) throw new Error((r.stderr || r.stdout).trim().split("\n").pop() || "qsmxt pipelines show failed");
      d = JSON.parse(r.stdout) as PipelineDetails;
    } catch (error) {
      const retry = el("button", "run-head-button", "Retry");
      retry.type = "button";
      retry.addEventListener("click", () => {
        this.element.replaceChildren(el("p", "muted", "Reading the pipeline…"));
        void this.load();
      });
      this.element.replaceChildren(el("p", "run-error", error instanceof Error ? error.message : String(error)), retry);
      return;
    }
    this.render(d);
  }

  private render(d: PipelineDetails): void {
    const head = el("div", "pipeline-view-head");
    const title = el("div", "pipeline-view-title");
    const o = this.options;
    title.append(el("h2", "", o.title ?? d.name), el("span", "run-badge", o.kind ?? KIND[d.kind] ?? d.kind));
    const actions = el("div", "pipeline-view-actions");
    // A saved pipeline's (or a dataset's copy's) actions.
    const wanted = ["Open in TUI", "Run on…", "Duplicate…", "Export"];
    for (const [label, run, opts] of !o.title && (d.kind === "saved" || d.kind === "dataset") ? this.host.actions(actions) : []) {
      if (!run || !wanted.includes(label)) continue;
      const b = el("button", "run-head-button", label);
      b.type = "button";
      b.disabled = !!(opts as { disabled?: boolean } | undefined)?.disabled;
      // A submenu (Run on…, Copy to dataset…) opens at its button.
      b.addEventListener("click", () => {
        const again = this.host.actions(b).find(([l]) => l === label);
        again?.[1]?.();
      });
      actions.append(b);
    }
    title.append(el("span", "run-head-gap"), actions);
    if (o.note) head.append(el("p", "pipeline-view-note", o.note));
    head.append(title);
    for (const f of o.facts ?? []) head.append(el("p", "muted pipeline-view-fact", f));
    if (d.description) head.append(el("p", "", d.description));
    const facts = [d.toolbox && `Reproduces ${d.toolbox}`, d.source && `Source: ${d.source}`, d.note, d.path && `File: ${d.path}`].filter((x): x is string => !!x);
    for (const f of facts) head.append(el("p", "muted pipeline-view-fact", f));
    if (this.unavailable) head.append(el("p", "pipelines-unavailable", this.unavailable));
    const on = typeof d.planned_on === "string" ? `Planned on a ${d.planned_on}` : `Planned on ${d.planned_on.run.replace(/_/g, " · ")}`;

    // Settings that differ from QSMxT's defaults.
    const settings = el("section", "pipeline-view-settings");
    settings.append(el("h3", "", o.title ? "Settings (vs QSMxT defaults)" : "Settings that differ from QSMxT defaults"));
    if (!d.settings_differing_from_defaults.length) settings.append(el("p", "muted", d.kind === "builtin" || o.title ? "None: QSMxT's defaults throughout." : "None."));
    else {
      const table = el("table", "pipeline-view-table");
      const hr = table.createTHead().insertRow();
      for (const c of ["Setting", "QSMxT default", o.title ? "This reconstruction" : "This pipeline"]) hr.append(el("th", "", c));
      const body = table.createTBody();
      for (const s of d.settings_differing_from_defaults) {
        const row = body.insertRow();
        const name = row.insertCell();
        name.textContent = s.label;
        name.title = s.path;
        row.insertCell().textContent = s.from;
        const to = row.insertCell();
        to.textContent = s.to;
        to.className = "pipeline-view-changed";
      }
      settings.append(table);
    }

    const graph = el("section", "pipeline-view-graph run-pipeline-graph");
    if (o.graph) graph.append(o.graph);
    else graph.append(el("h3", "", "Pipeline"), el("p", "muted run-graph-note", on), graphElement(d.graph_svg));
    const methods = el("section", "pipeline-view-methods");
    methods.append(el("h3", "", "Methods"), o.methods ?? methodsElement(d.methods, `The methods text QSMxT would write · ${on.toLowerCase()}`, (t) => this.host.note(t)));

    const body = el("div", "pipeline-view-body");
    const side = el("div", "pipeline-view-side");
    side.append(settings, methods, ...(o.extra ? [o.extra] : []));
    body.append(graph, side);
    this.element.replaceChildren(head, body);
  }
}
