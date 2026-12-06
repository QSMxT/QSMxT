/**
 * The Dataset view's Overview tab: a header with the dataset and its inputs (subjects, sessions,
 * runs, what was acquired, what the runs can make as chips, their problems); then, in two columns
 * on a wide panel, the reconstructions as a table (each: its pipeline, its runs, when and how
 * long, what it changes from the pipeline it was run with, and its actions), the dicompare
 * acquisition check and when each reconstruction ran, beside the dataset's README.
 */
import { abilities } from "./capabilities.ts";
import { ReadmePanel } from "./readme.ts";
import { clock, groupsNote, whenRan, type Against, type Recon } from "./recon.ts";
import type { ValidateReport } from "./recognise.ts";
import type { SettingDiff } from "../protocol/index.ts";
import { popupMenu, type MenuEntry } from "./runhead.ts";
import { seconds } from "./runtabs.ts";
import type { Vfs } from "./vfs.ts";
import { el } from "../app/dom.ts";
import { sourcePills } from "./compose.ts";


function button(label: string, title: string, run: (b: HTMLButtonElement) => void, className = "run-head-button"): HTMLButtonElement {
  const b = el("button", className, label);
  b.type = "button";
  b.title = title;
  b.addEventListener("click", () => run(b));
  return b;
}

const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;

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
  /** That menu shown (with its "Run on this…" entries), at `anchor` or a right-click's cursor. */
  popup?(recon: Recon, anchor: HTMLElement, at?: MouseEvent): void;
  /** The dataset's dicompare report card (dicompare/), shown after the reconstructions. */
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
    const main = el("div", "overview-main");
    main.append(this.table());
    const dicompare = this.host.dicompare?.(this.bids);
    if (dicompare) main.append(dicompare);
    if (this.recons.length) main.append(this.timeline());
    const readme = el("section", "overview-card overview-readme");
    this.readme = new ReadmePanel({ vfs: this.host.vfs, canWrite: this.host.canWrite, report: undefined, note: (t) => this.host.note(t) }, this.bids);
    readme.append(el("h3", "overview-h", "README"), this.readme.element);
    const side = el("div", "overview-side");
    side.append(readme);
    const columns = el("div", "overview-columns");
    columns.append(main, side);
    const page = el("div", "overview-page");
    page.append(this.header(), columns);
    this.element.replaceChildren(page);
  }

  /** The header: the dataset, its inputs (how many, what was acquired), what they can make, their problems. */
  private header(): HTMLElement {
    const head = el("div", "overview-hero");
    const title = el("h2", "overview-title", this.bids.split("/").pop() || this.bids);
    void this.host.vfs.load(`${this.bids}/dataset_description.json`).then((bytes) => {
      const name = (JSON.parse(new TextDecoder().decode(bytes)) as { Name?: unknown }).Name;
      if (typeof name === "string" && name.trim()) title.textContent = name.trim();
    }).catch(() => {});
    head.append(title, el("p", "overview-path", this.bids.replace(/^\/data\/?/, "") || this.bids));
    const r = this.report;
    if (!r) {
      head.append(el("p", "muted", "Inputs not checked yet (qsmxt validate)."));
      return head;
    }
    const facts = el("div", "overview-facts");
    const stat = (n: number, w: string) => {
      const s = el("span", "overview-stat");
      s.append(el("strong", "", String(n)), ` ${w}${n === 1 ? "" : "s"}`);
      return s;
    };
    facts.append(stat(r.subjects.length, "subject"));
    if (r.sessions.length) facts.append(stat(r.sessions.length, "session"));
    facts.append(stat(r.runs.length, "run"));
    if (r.runs.length) {
      const echoes = r.runs.map((x) => x.echoes);
      const fields = [...new Set(r.runs.map((x) => x.field_strength_t.toFixed(1)))];
      const lo = Math.min(...echoes);
      const hi = Math.max(...echoes);
      facts.append(el("span", "overview-stat overview-acq", `GRE · ${lo === hi ? lo : `${lo}–${hi}`} echoes · ${fields.join(", ")} T`));
      if (r.runs.some((x) => !x.magnitude)) facts.append(el("span", "overview-stat muted", "some runs without magnitude"));
    }
    head.append(facts);
    const chips = this.abilities(r);
    if (chips) head.append(chips);
    if (r.problems.length) {
      const p = el("p", "overview-problems", `⚠ ${plural(r.problems.length, "problem")}: ${r.problems[0]}${r.problems.length > 1 ? " …" : ""} `);
      p.title = r.problems.join("\n");
      p.append(button("Show the runs", "The runs with problems in the Data tab's table", () => this.host.showProblems(), "run-hint-link"));
      head.append(p);
    }
    return head;
  }

  /** What the runs can make, a chip each: ✓ every run, k/N some, — none (QSMxT's validate decides). */
  private abilities(r: ValidateReport): HTMLElement | undefined {
    const n = r.runs.length;
    const counts = new Map<string, { k: number; notes: Set<string> }>();
    for (const run of r.runs) {
      for (const a of abilities(run)) {
        const c = counts.get(a.label) ?? { k: 0, notes: new Set<string>() };
        if (a.ok) c.k++;
        c.notes.add(a.note);
        counts.set(a.label, c);
      }
    }
    if (!counts.size) return undefined;
    const chips = el("div", "overview-chips");
    chips.append(el("span", "overview-chips-label", "Can run"));
    for (const [label, { k, notes }] of counts) {
      const chip = el("span", `overview-chip ${k === n ? "yes" : k ? "some" : "no"}`);
      chip.append(el("span", "", label), el("span", "overview-chip-mark", k === n ? "✓" : k ? `${k}/${n}` : "—"));
      chip.title = [...notes].join("\n");
      chips.append(chip);
    }
    return chips;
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
      // The first and last times; the middle one only when it differs and has room.
      const ends = [...new Set([clock(t0), clock(t1)])];
      const middle = clock(t0 + span / 2);
      const mid = ends.length > 1 && !ends.includes(middle) ? el("span", "", middle) : undefined;
      axis.append(el("span", "", ends[0]), ...(mid ? [mid] : []), ...ends.slice(1).map((t) => el("span", "", t)));
      body.replaceChildren(...rows, axis);
      if (mid) {
        const fit = () => { mid.hidden = false; mid.hidden = axis.scrollWidth > axis.clientWidth; };
        new ResizeObserver(fit).observe(axis);
      }
    });
    return box;
  }

  /** The sets a reconstruction builds on, as chips (click: show it), and whether they changed. */
  private buildsOn(r: Recon): HTMLElement {
    const td = el("td", "overview-sources");
    for (const src of r.info?.sources ?? []) {
      const of = this.recons.find((x) => x.info?.slug === src.slug);
      const chip = el(of ? "button" : "span", "source-chip", src.name ?? src.slug);
      chip.title = `${src.need}: ${src.name ?? src.slug}${src.detail ? `\n${src.detail}` : ""}`;
      if (of && chip instanceof HTMLButtonElement) {
        chip.type = "button";
        chip.addEventListener("click", () => this.host.view(of.deriv));
      }
      td.append(chip);
    }
    td.append(...sourcePills(r.info));
    return td;
  }

  /** The reconstructions, a row each: what, how many runs, when, how long, what differs. */
  private table(): HTMLElement {
    const box = el("section", "overview-card overview-recons");
    const head = el("div", "overview-card-head");
    head.append(el("h3", "overview-h", "Reconstructions"));
    if (this.recons.length) head.append(el("span", "overview-count", String(this.recons.length)));
    const run = this.host.runPipeline && button("Run pipeline…", "Run a pipeline on this dataset's runs", (b) => this.host.runPipeline?.(b), "run-head-button primary");
    if (!this.recons.length) {
      const empty = el("div", "overview-empty");
      empty.append(el("p", "", "No reconstructions yet. A pipeline run on this dataset's runs makes one."));
      if (run) empty.append(run);
      box.append(head, empty);
      return box;
    }
    if (run) head.append(run);
    box.append(head);
    const table = el("table", "dataset-table overview-table");
    const hr = table.createTHead().insertRow();
    // Builds on: only when a set builds on another.
    const chained = this.recons.some((r) => r.info?.sources.length);
    for (const c of ["Reconstruction", "Pipeline", ...(chained ? ["Builds on"] : []), "Runs", "Last run", "Time", "Settings", ""]) hr.append(el("th", "", c));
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
      const popup = (anchor: HTMLElement, at?: MouseEvent) => (this.host.popup ? this.host.popup(r, anchor, at) : popupMenu(anchor, this.host.menu(r, anchor), at));
      const more = button("⋯", "Re-run, download, rename, delete", (b) => popup(b), "datasets-more");
      actions.append(button("View", "Its images in the Data tab", () => this.host.view(r.deriv)), compare, button("Details", "Its pipeline, settings and methods text", () => this.host.details(r.deriv)), more);
      const kind = el("td", "");
      kind.append(el("span", "run-badge", r.kind));
      tr.append(name, kind, ...(chained ? [this.buildsOn(r)] : []), runs, last, el("td", "muted", r.seconds ? seconds(r.seconds) : ""), differs, actions);
      tr.addEventListener("dblclick", () => this.host.view(r.deriv));
      tr.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        popup(more, e);
      });
    }
    const scroll = el("div", "overview-table-scroll");
    scroll.append(table);
    box.append(scroll);
    return box;
  }
}
