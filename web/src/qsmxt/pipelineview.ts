/**
 * The "Pipeline · <name>" tab (from the Pipelines sidebar): what a pipeline is, from
 * `qsmxt pipelines show <name> --json`: its name, kind and description, its actions, the graph it
 * plans (on a typical scan, or a dataset's run), the methods text it would write (with Copy), and
 * the settings it changes from QSMxT's defaults (a reconstruction's: from the pipeline it was run with).
 */
import { graphElement, methodsElement } from "./runtabs.ts";
import { fromPage, type PipelineDetail, type PipelineRef, type SettingDiff } from "../protocol/index.ts";

/** A pipeline as `pipelines show` took it: a configuration file (a page path), else a name. */
export function pipelineRef(arg: string): PipelineRef {
  return /\.toml$/.test(arg) ? { by: "file", path: fromPage(arg) } : { by: "name", name: arg };
}
import type { MenuEntry } from "./runhead.ts";
import { el } from "../app/dom.ts";


/** `qsmxt pipelines show --json`. */
/** `pipelines.show`'s answer (PROTOCOL.md §7). */
export type PipelineDetails = PipelineDetail;

const KIND: Record<PipelineDetails["kind"], string> = { built_in: "Built in", toolbox: "Toolbox", saved: "Saved" };

export interface PipelineViewHost {
  /** `pipelines.show`: a pipeline (by name, or its file), planned on a dataset's run. */
  show(pipeline: PipelineRef, dataset: string | undefined, run: string | undefined): Promise<PipelineDetail>;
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
  /**
   * A reconstruction's settings against the pipeline it was run with, in place of the pipeline's
   * against QSMxT's defaults (undefined: QSMxT does not say which pipeline; no table then).
   */
  settings?: Promise<{ against: { name: string }; differs: SettingDiff[] } | undefined>;
}

export class PipelineView {
  readonly element = el("div", "pipeline-view");

  /** `arg`: what `qsmxt pipelines show` takes; `bids` (`run`): the dataset (and run) it is planned on. */
  constructor(private readonly host: PipelineViewHost, private readonly arg: string, private readonly bids?: string, private readonly unavailable?: string, private readonly options: PipelineViewOptions = {}) {
    this.element.append(el("p", "muted", "Reading the pipeline…"));
    void this.load();
  }

  private async load(): Promise<void> {
    let d: PipelineDetails;
    try {
      d = await this.host.show(pipelineRef(this.arg), this.bids, this.bids ? this.options.run : undefined);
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
    // A reconstruction's settings against its pipeline, read before drawing (no table jumping in).
    this.render(d, this.options.settings ? await this.options.settings.catch(() => undefined) : undefined);
  }

  private render(d: PipelineDetails, mine: { against: { name: string }; differs: SettingDiff[] } | undefined): void {
    const head = el("div", "pipeline-view-head");
    const title = el("div", "pipeline-view-title");
    const o = this.options;
    title.append(el("h2", "", o.title ?? d.name), el("span", "run-badge", o.kind ?? KIND[d.kind] ?? d.kind));
    const actions = el("div", "pipeline-view-actions");
    // A saved pipeline's (or a dataset's copy's) actions.
    const wanted = ["Open in TUI", "Run on…", "Duplicate…", "Export"];
    for (const [label, run, opts] of !o.title && d.kind === "saved" ? this.host.actions(actions) : []) {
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
    const on = d.planned_on.on === "typical_scan" ? "Planned on a typical scan" : `Planned on ${d.planned_on.run.replace(/_/g, " · ")}`;

    // A reconstruction's settings against the pipeline it was run with; a pipeline's against
    // QSMxT's defaults.
    const settings = el("section", "pipeline-view-settings");
    const list = mine ? mine.differs : d.settings_differing_from_defaults;
    const base = mine ? mine.against.name : "QSMxT defaults";
    settings.hidden = !!o.settings && !mine;
    settings.append(el("h3", "", mine ? `Settings (vs ${base}, the pipeline it was run with)` : "Settings that differ from QSMxT defaults"));
    if (!list.length) settings.append(el("p", "muted", mine ? `None: as ${base} has them.` : d.kind === "built_in" ? "None: QSMxT's defaults throughout." : "None."));
    else {
      const table = el("table", "pipeline-view-table");
      const hr = table.createTHead().insertRow();
      for (const c of ["Setting", mine ? base : "QSMxT default", mine ? "This reconstruction" : "This pipeline"]) hr.append(el("th", "", c));
      const body = table.createTBody();
      for (const s of list) {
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
