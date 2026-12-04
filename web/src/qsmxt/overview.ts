/**
 * The Dataset view's Overview tab: the inputs (subjects, sessions, runs, what was acquired, what
 * the runs can make, their problems), when each reconstruction ran, the reconstructions as a
 * table (each: its pipeline, its runs, when and how long, what it changes from the pipeline it was run with,
 * and its actions), and the dataset's README.
 */
import { capabilitySummary } from "./capabilities.ts";
import { ReadmePanel } from "./readme.ts";
import { clock, groupsNote, whenRan, type Against, type Recon } from "./recon.ts";
import type { ValidateReport } from "./recognise.ts";
import type { SettingDiff } from "../protocol/index.ts";
import { popupMenu, type MenuEntry } from "./runhead.ts";
import { seconds } from "./runtabs.ts";
import type { Vfs } from "./vfs.ts";
import { el } from "../app/dom.ts";


function button(label: string, title: string, run: (b: HTMLButtonElement) => void, className = "run-head-button"): HTMLButtonElement {
  const b = el("button", className, label);
  b.type = "button";
  b.title = title;
  b.addEventListener("click", () => run(b));
  return b;
}

export interface OverviewHost {
  vfs: Vfs;
  /** The settings a reconstruction changes from the pipeline it was run with (undefined: QSMxT does not say which). */
  settings(r: Recon): Promise<{ against: Against; differs: SettingDiff[] } | undefined>;
  note(text: string): void;
  canWrite: boolean;
  /** The Data tab on the inputs, or on a reconstruction. */
  view(deriv: string): void;
  /** The Pipeline tab on a reconstruction. */
  details(deriv: string): void;
  /** Whether a reconstruction is in the comparison, and putting it in or out. */
  compared(deriv: string): boolean;
  toggleCompare(deriv: string): void;
  /** The runs with problems in the Data tab's table. */
  showProblems(): void;
  /** Run pipeline… (the sectioned menu) at `anchor`. */
  runPipeline?(anchor: HTMLElement): void;
  /** A reconstruction's ⋯ menu (Re-run, Re-run failed, Download, Rename, Delete; Name this…). */
  menu(recon: Recon, anchor: HTMLElement): MenuEntry[];
  /** The dataset's dicompare report card (dicompare/), shown after the inputs. */
  dicompare?(bids: string): HTMLElement;
}

export class OverviewPanel {
  readonly element = el("div", "overview");
  private readme: ReadmePanel | undefined;

  constructor(private readonly host: OverviewHost, private readonly bids: string, private readonly report: ValidateReport | undefined, private readonly recons: Recon[]) {
    this.render();
  }

  dispose(): void {
    this.readme?.dispose();
  }

  private render(): void {
    const readmeBox = el("section", "overview-readme");
    const parts: HTMLElement[] = [this.inputs(readmeBox)];
    const dicompare = this.host.dicompare?.(this.bids);
    if (dicompare) parts.push(dicompare);
    if (this.recons.length) parts.push(this.timeline());
    parts.push(this.table());
    this.readme = new ReadmePanel({ vfs: this.host.vfs, canWrite: this.host.canWrite, report: undefined, note: (t) => this.host.note(t) }, this.bids);
    readmeBox.append(el("h3", "overview-h", "README"), this.readme.element);
    parts.push(readmeBox);
    this.element.replaceChildren(...parts);
  }

  /** The inputs: how many, what was acquired, what they can make, their problems. */
  private inputs(readme: HTMLElement): HTMLElement {
    const card = el("section", "overview-card");
    card.append(el("h3", "overview-h", "Inputs"));
    const r = this.report;
    if (!r) {
      card.append(el("p", "muted", "Not checked yet (qsmxt validate)."));
      return card;
    }
    const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
    card.append(el("p", "overview-big", [plural(r.subjects.length, "subject"), r.sessions.length ? plural(r.sessions.length, "session") : "", plural(r.runs.length, "run")].filter(Boolean).join(" · ")));
    const echoes = r.runs.map((x) => x.echoes);
    const fields = [...new Set(r.runs.map((x) => x.field_strength_t.toFixed(1)))];
    const lo = Math.min(...echoes);
    const hi = Math.max(...echoes);
    if (r.runs.length) card.append(el("p", "", `GRE, ${lo === hi ? lo : `${lo}–${hi}`} echoes at ${fields.join(", ")} T${r.runs.some((x) => !x.magnitude) ? " · some runs without magnitude" : ""}`));
    if (r.runs.length) card.append(el("p", "muted", `Can run: ${capabilitySummary(r).split(" · ").slice(1).join(" · ")}`));
    if (r.problems.length) {
      const p = el("p", "overview-problems", `⚠ ${plural(r.problems.length, "problem")}: ${r.problems[0]}${r.problems.length > 1 ? " …" : ""} `);
      p.title = r.problems.join("\n");
      p.append(button("Show the runs", "The runs with problems in the Data tab's table", () => this.host.showProblems(), "run-hint-link"));
      card.append(p);
    }
    const actions = el("div", "overview-actions");
    actions.append(button("View inputs", "The runs' input images in the Data tab", () => this.host.view("")),
      button("README", "The dataset's README, below", () => readme.scrollIntoView({ behavior: "smooth", block: "start" })));
    card.append(actions);
    return card;
  }

  /** When they ran: a bar per reconstruction on a shared time axis (approx. from file times). */
  private timeline(): HTMLElement {
    const box = el("section", "overview-card overview-timeline");
    const head = el("h3", "overview-h", "When they ran");
    const body = el("div", "timeline-body");
    box.append(head, body);
    body.append(el("p", "muted", "Reading the run times…"));
    void Promise.resolve(this.recons.map((r) => whenRan(r))).then((whens) => {
      const known = whens.map((w, i) => [w, this.recons[i]] as const).filter(([w]) => !!w) as [NonNullable<(typeof whens)[number]>, Recon][];
      if (!known.length) return body.replaceChildren(el("p", "muted", "No run times recorded."));
      const t0 = Math.min(...known.map(([w]) => w.start));
      const t1 = Math.max(...known.map(([w]) => w.end));
      const span = Math.max(t1 - t0, 60_000);
      const day = new Date(t0).toLocaleDateString(undefined, { day: "numeric", month: "short" });
      head.textContent = `When they ran · ${day}`;
      const rows: HTMLElement[] = [];
      for (const [w, r] of known) {
        const row = el("div", "timeline-row");
        const track = el("div", "timeline-track");
        const bar = el("button", "timeline-bar");
        bar.type = "button";
        bar.style.left = `${(100 * (w.start - t0)) / span}%`;
        bar.style.width = `${Math.max(0.8, (100 * (w.end - w.start)) / span)}%`;
        bar.style.background = r.colour;
        bar.title = `${r.name}: ${clock(w.start)}–${clock(w.end)}${w.approx ? " (approx., from the files' times)" : ""}\nClick: its images`;
        bar.addEventListener("click", () => this.host.view(r.deriv));
        track.append(bar);
        row.append(el("span", "timeline-name", r.name), track, el("span", "timeline-at", `${clock(w.start)}${w.approx ? " approx." : ""}`));
        rows.push(row);
      }
      const axis = el("div", "timeline-axis");
      axis.append(el("span", "", clock(t0)), el("span", "", clock(t0 + span / 2)), el("span", "", clock(t1)));
      body.replaceChildren(...rows, axis);
    });
    return box;
  }

  /** The reconstructions, a row each: what, how many runs, when, how long, what differs. */
  private table(): HTMLElement {
    const box = el("section", "overview-card");
    const head = el("div", "overview-table-head");
    head.append(el("h3", "overview-h", "Reconstructions"), el("span", "run-head-gap"));
    if (this.host.runPipeline) head.append(button("Run pipeline…", "Run a pipeline on this dataset's runs", (b) => this.host.runPipeline?.(b), "run-head-button primary"));
    box.append(head);
    if (!this.recons.length) {
      box.append(el("p", "muted", "No reconstructions yet: Run pipeline… makes one."));
      return box;
    }
    const table = el("table", "dataset-table overview-table");
    const hr = table.createTHead().insertRow();
    for (const c of ["Reconstruction", "Pipeline", "Runs", "Last run", "Time", "Settings", ""]) hr.append(el("th", "", c));
    const body = table.createTBody();
    for (const r of this.recons) {
      const tr = body.insertRow();
      const name = el("td", "overview-name");
      const dot = el("span", "recon-dot");
      dot.style.background = r.colour;
      name.append(dot, el("span", "", r.name));
      if (r.unnamed) name.append(" ", button("Name this…", "Keep these results as a named reconstruction (qsmxt variants keep)", (b) => {
        const entry = this.host.menu(r, b).find(([l]) => l.startsWith("Name this"));
        entry?.[1]?.();
      }, "run-hint-link"));
      const runs = el("td", "");
      runs.append(`${r.ok}/${r.total}`);
      if (r.running) runs.append(" ", el("span", "running-note", "running"));
      else if (r.failed) runs.append(" ", el("span", "bad", `${r.failed} failed`));
      // Its multi-orientation groups, after the runs (never counted as runs).
      if (r.groups.length) {
        const g = el("span", "muted", groupsNote(r));
        g.title = r.groups.join("\n");
        runs.append(g);
      }
      const last = el("td", "muted", "");
      const w = whenRan(r);
      last.textContent = w ? `${clock(w.end)}${w.approx ? " approx." : ""}` : "";
      const differs = el("td", "muted", "…");
      void this.host.settings(r).then((got) => {
        if (!got) return (differs.textContent = "");
        const { against, differs: d } = got;
        const n = `${d.length} setting${d.length === 1 ? "" : "s"}`;
        const saved = r.info?.kind === "saved";
        differs.textContent = r.axes ?? (saved ? (d.length ? `${n} changed since saved` : "matches saved pipeline") : `${against.name} · ${d.length ? `${n} changed` : "as is"}`);
        differs.title = [`Against ${against.name}, the pipeline it was run with:`, ...d.map((x) => `${x.label}: ${x.from} → ${x.to}`)].join("\n");
      });
      const actions = el("td", "overview-row-actions");
      const compare = button(this.host.compared(r.deriv) ? "Comparing ✓" : "Compare", "Put it beside the others in the Data tab (⇄)", () => this.host.toggleCompare(r.deriv), "run-head-button");
      if (this.host.compared(r.deriv)) compare.classList.add("on");
      const more = button("⋯", "Re-run, download, rename, delete", (b) => popupMenu(b, this.host.menu(r, b)), "datasets-more");
      actions.append(button("View", "Its images in the Data tab", () => this.host.view(r.deriv)), compare, button("Details", "Its pipeline, settings and methods text", () => this.host.details(r.deriv)), more);
      const kind = el("td", "");
      kind.append(el("span", "run-badge", r.kind));
      tr.append(name, kind, runs, last, el("td", "muted", r.seconds ? seconds(r.seconds) : ""), differs, actions);
      tr.addEventListener("dblclick", () => this.host.view(r.deriv));
      tr.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        popupMenu(more, this.host.menu(r, more), e);
      });
    }
    box.append(table);
    return box;
  }
}
