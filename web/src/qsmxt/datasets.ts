/**
 * The sidebar's Datasets tab: what the page recognised in /data (the Welcome cards' knowledge:
 * recognise.ts and guide.ts's cards), as a tree to move around in rather than files. Each dataset
 * has its status and actions; a BIDS dataset opens into subjects, sessions and runs, each run with
 * what it has (echoes, echo times, field strength), whether it has results (✓ done, ✗ failed) and
 * a mask edited by hand (●). A run with results opens in the results view; one without, its first
 * magnitude image. Runs and subjects can be selected together (Ctrl/Shift-click) and run, or their
 * results viewed. The open entries and the tab are kept for the session.
 */
import { popupMenu, type MenuEntry } from "./runhead.ts";
import { shownPaths } from "../app/paths.ts";
import { runMenu, type PipelinesHost } from "./pipelines.ts";
import { customMasks, datasetOf, keyParts, resultsSources, runResults, type RunResult } from "./datamodel.ts";
import type { DataCard, Guide } from "./guide.ts";
import type { Found, Recogniser, ValidateReport } from "./recognise.ts";
import type { Vfs } from "./vfs.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export interface DatasetsHost {
  vfs: Vfs;
  recogniser: Recogniser;
  guide: Guide;
  /** Opens a dataset's results, on run `run` when given. */
  viewResults(deriv: string, run?: string): void;
  openFile(path: string): void;
  /** Runs `line` in a job tab of its own. */
  command(line: string): void;
  tui(dir: string): void;
  /** Saved pipelines (pipelines.ts): their section, and Run pipeline…. */
  pipelines: PipelinesHost;
  tuiRunning(): boolean;
  /** View dataset (datasetview.ts): its runs' inputs, or run `run`'s. */
  viewDataset?(bids: string, run?: string): void;
  /** Deletes run `run`'s results in `deriv`, asking first. */
  deleteRunResults?(deriv: string, run: string): void;
}

type Filter = "all" | "none" | "failed" | "mask";
const FILTERS: [Filter, string][] = [["all", "All"], ["none", "No results"], ["failed", "Failed"], ["mask", "Custom mask"]];
const KEY = "qsmxt-datasets";
const KIND: Record<string, string> = { bids: "BIDS", dicom: "DICOM", nifti: "Loose NIfTI", results: "Results" };

type Run = ValidateReport["runs"][number];

/** A selected run or subject: its dataset and the --include pattern it stands for. */
interface Picked {
  bids: string;
  include: string;
  label: string;
}

const quoteArg = (s: string) => (/^[\w./@=+:,-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

export class DatasetsView {
  readonly element = el("div", "datasets");
  private readonly search = el("input", "datasets-search");
  private readonly chips = el("div", "datasets-filters");
  private readonly searchRow = el("div", "datasets-search-row");
  private readonly filterButton = el("button", "icon-button datasets-filter-button");
  private readonly list = el("div", "datasets-list");
  private readonly bar = el("div", "datasets-bar");
  private filter: Filter = "all";
  private open = new Set<string>();
  private picked = new Map<string, Picked>();
  private timer = 0;

  constructor(private readonly host: DatasetsHost) {
    try {
      const saved = JSON.parse(sessionStorage.getItem(KEY) ?? "null") as { open?: string[] } | null;
      for (const p of saved?.open ?? []) this.open.add(p);
    } catch {}
    this.search.type = "search";
    this.search.placeholder = "Filter subjects and runs";
    this.search.setAttribute("aria-label", "Filter subjects and runs");
    this.search.addEventListener("input", () => this.render());
    // The filters behind one small button beside the search; the one set shows as a chip.
    this.filterButton.type = "button";
    this.filterButton.title = "Show only…";
    this.filterButton.setAttribute("aria-label", "Filter runs");
    this.filterButton.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 5h16l-6 7v6l-4 2v-8z"/></svg>';
    this.filterButton.addEventListener("click", () => popupMenu(this.filterButton, FILTERS.map(([f, label]): MenuEntry => [f === this.filter ? `✓ ${label}` : label, () => {
      this.filter = f;
      this.render();
    }])));
    this.searchRow.append(this.search, this.filterButton);
    this.bar.hidden = true;
    this.element.append(this.searchRow, this.chips, this.list, this.bar);
    host.recogniser.onUpdate(() => this.soon());
    this.render();
  }

  /** Again shortly (several changes come together). */
  soon(): void {
    clearTimeout(this.timer);
    this.timer = window.setTimeout(() => this.render(), 300);
  }

  private save(): void {
    try {
      sessionStorage.setItem(KEY, JSON.stringify({ open: [...this.open] }));
    } catch {}
  }

  private toggle(id: string): void {
    if (!this.open.delete(id)) this.open.add(id);
    this.save();
    this.render();
  }

  /** The datasets, results nested under their source where it is one of them. */
  private datasets(): { found: Found; results?: Found }[] {
    const found = [...this.host.recogniser.found.values()];
    const bids = new Set(found.filter((f) => f.kind === "bids").map((f) => f.path));
    const out: { found: Found; results?: Found }[] = [];
    for (const f of found.sort((a, b) => a.path.localeCompare(b.path))) {
      if (f.kind === "results") {
        const source = datasetOf(f.path);
        if (bids.has(source)) continue;
      }
      const results = f.kind === "bids" ? found.find((r) => r.kind === "results" && r.path === `${f.path}/derivatives/qsmxt`) : undefined;
      out.push({ found: f, results });
    }
    return out;
  }

  render(): void {
    const sets = this.datasets();
    // The search and filter only with enough runs to need them; the filter set shows as a chip.
    const runs = sets.reduce((n, s) => n + (s.found.kind === "bids" ? s.found.report?.runs.length ?? 0 : 0), 0);
    this.searchRow.hidden = runs <= 8 && !this.search.value && this.filter === "all";
    this.chips.replaceChildren();
    if (this.filter !== "all") {
      const chip = el("button", "datasets-chip on", `${FILTERS.find(([f]) => f === this.filter)?.[1]} ×`);
      chip.type = "button";
      chip.title = "Show all runs";
      chip.addEventListener("click", () => {
        this.filter = "all";
        this.render();
      });
      this.chips.append(chip);
    }
    this.chips.hidden = this.filter === "all";
    if (!sets.length) {
      this.list.replaceChildren(el("p", "datasets-empty", "No datasets yet."));
      this.renderBar();
      return;
    }
    const scroll = this.list.scrollTop;
    this.list.replaceChildren(...sets.map((s) => this.datasetEntry(s.found, s.results)));
    this.list.scrollTop = scroll;
    this.renderBar();
  }

  private datasetEntry(f: Found, results?: Found): HTMLElement {
    const card: DataCard = this.host.guide.card(f);
    const entry = el("div", "datasets-entry");
    const head = el("div", "datasets-head");
    const expandable = f.kind === "bids" && f.status === "done" && !!f.report?.runs.length;
    const opened = expandable && this.open.has(f.path);
    const twisty = el("button", "datasets-twisty", expandable ? (opened ? "▾" : "▸") : "");
    twisty.type = "button";
    twisty.disabled = !expandable;
    twisty.setAttribute("aria-label", opened ? "Close" : "Open");
    twisty.addEventListener("click", () => this.toggle(f.path));
    const name = el("button", "datasets-name", f.path.replace(/^\/data\/?/, "") || "/data");
    name.type = "button";
    name.title = shownPaths(f.path);
    // A dataset's name opens View dataset (its arrow opens its runs here); others, their first action.
    name.addEventListener("click", () => (f.kind === "bids" && f.report?.runs.length && this.host.viewDataset ? this.host.viewDataset(f.path) : expandable ? this.toggle(f.path) : card.actions[0]?.run()));
    // One small count and one status glyph; the full status on hover.
    const count = f.kind === "bids" ? `${f.report?.runs.length ?? 0} run${f.report?.runs.length === 1 ? "" : "s"}` : f.kind === "dicom" ? `${f.files} files` : KIND[f.kind] ?? f.kind;
    const kind = el("span", "datasets-count", f.kind === "results" || f.status === "done" ? count : "");
    const glyph = el(card.details ? "button" : "span", `datasets-glyph ${card.details ? "warn" : card.tone}`, card.tone === "warn" || card.details ? "⚠" : card.tone === "ok" ? "✓" : "");
    if (card.details) {
      // Problems: a click shows them in the Dataset view (the runs with problems).
      (glyph as HTMLButtonElement).type = "button";
      glyph.title = `${card.detail}\nClick: the runs with problems`;
      glyph.addEventListener("click", (e) => { e.stopPropagation(); card.details?.(); });
    }
    if (card.tone === "busy") glyph.append(el("span", "datasets-spin"));
    head.title = `${f.path.replace(/^\/data\/?/, "")} · ${KIND[f.kind] ?? f.kind}\n${card.detail}`;
    const icon = el("span", `datasets-icon ${f.kind}`);
    icon.innerHTML = f.kind === "results"
      ? '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 19V5M4 19h16"/><path d="M8 15l3-4 3 2 4-6"/></svg>'
      : '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>';
    const more = el("button", "datasets-more", "⋯");
    more.type = "button";
    more.title = "Actions";
    more.setAttribute("aria-label", `Actions on ${name.textContent}`);
    more.addEventListener("click", () => popupMenu(more, this.actions(f, card, more, results)));
    head.append(twisty, icon, name, kind, glyph, more);
    head.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      popupMenu(more, this.actions(f, card, more, results));
    });
    entry.append(head);
    // Its reconstructions (the plain results and each variant), each with how many runs it has done.
    if (f.kind === "bids" && f.status === "done") {
      const total = f.report?.runs.length ?? 0;
      for (const src of resultsSources(this.host.vfs, f.path)) {
        const res = runResults(this.host.vfs, src.deriv);
        const ok = [...res.values()].filter((x) => x === "done").length;
        const bad = [...res.values()].filter((x) => x === "failed").length;
        const row = this.plainRow("", src.variant ?? "QSMxT results (unnamed)", `${ok}/${total}${bad ? ` · ${bad} ✗` : ""}`, () => this.host.viewResults(src.deriv), "variant");
        row.classList.add("datasets-recon");
        row.title = `${src.variant ?? "QSMxT results (unnamed)"}: ${ok} of ${total} runs done${bad ? `, ${bad} failed` : ""}\nClick: its images in the Dataset view`;
        entry.append(row);
      }
    }
    if (opened && f.kind === "bids" && f.report) entry.append(this.subjects(f.path, f.report, results));
    return entry;
  }

  /** A dataset's actions: its card's (Run pipeline… at the ⋯ button), its results, then Delete…. */
  private actions(f: Found, card: DataCard, anchor: HTMLElement, results?: Found): MenuEntry[] {
    const items: MenuEntry[] = card.actions.filter((a) => !a.danger).map((a) => [a.label, () => a.run(anchor)]);
    if (f.kind === "bids" && results) items.push(["View results", () => this.host.viewResults(results.path)]);
    for (const a of card.actions.filter((x) => x.danger)) items.push([a.label, () => a.run(anchor), { danger: true }]);
    return items;
  }

  /** A BIDS dataset's subjects, sessions and runs, as the filters leave them. */
  private subjects(bids: string, report: ValidateReport, results?: Found): HTMLElement {
    const box = el("div", "datasets-tree");
    const done = results ? runResults(this.host.vfs, results.path) : new Map<string, RunResult>();
    const masks = customMasks(this.host.vfs, bids);
    const needle = this.search.value.trim().toLowerCase();
    const keep = (r: Run) => (!needle || r.key.toLowerCase().includes(needle))
      && (this.filter === "all" || (this.filter === "none" && !done.has(r.key)) || (this.filter === "failed" && done.get(r.key) === "failed") || (this.filter === "mask" && masks.has(r.key)));
    const bySubject = new Map<string, Run[]>();
    for (const r of report.runs.filter(keep)) {
      const sub = keyParts(r.key).subject;
      bySubject.set(sub, [...(bySubject.get(sub) ?? []), r]);
    }
    if (!bySubject.size) box.append(el("p", "datasets-empty", "No run matches."));
    for (const [sub, runs] of bySubject) {
      const id = `${bids}#sub-${sub}`;
      const opened = this.open.has(id) || !!needle || bySubject.size === 1;
      const counts = runs.filter((r) => done.get(r.key) === "done").length;
      const failed = runs.filter((r) => done.get(r.key) === "failed").length;
      // Only when there are results: how many runs have them.
      const progress = counts || failed ? `${counts}/${runs.length}${failed ? ` · ${failed} ✗` : ""}` : "";
      const row = this.row(id, `sub-${sub}`, progress,
        { bids, include: `sub-${sub}_*`, label: `sub-${sub}` }, () => this.toggle(id), opened ? "▾" : "▸");
      row.classList.add("subject");
      // A run's shortest label: its entities less those every run of the subject shares.
      const tokens = runs.map((r) => r.key.split("_").slice(1, -1));
      const shared = tokens[0]?.filter((t) => tokens.every((ts) => ts.includes(t))) ?? [];
      box.append(row);
      if (!opened) continue;
      for (const r of runs) {
        const tes = r.echo_times_s.length ? `TE ${r.echo_times_s.map((t) => +(t * 1000).toFixed(1)).join("/")} ms` : "";
        const what = [`${r.echoes} echo${r.echoes === 1 ? "" : "es"}`, r.magnitude ? "magnitude and phase" : "phase only", tes, `${+r.field_strength_t.toFixed(1)} T`].filter(Boolean).join(" · ");
        const result = done.get(r.key);
        const own = r.key.split("_").slice(1, -1).filter((t) => !shared.includes(t));
        const label = own.join(" · ") || r.key.split("_").pop() || r.key;
        const runRow = this.row(`${bids}#${r.key}`, label, "", { bids, include: r.key, label: r.key }, () => this.openRun(bids, r, results), undefined, result, masks.has(r.key));
        runRow.classList.add("run");
        runRow.title = `${r.key.replace(/_/g, " · ")}\n${what}${result === "done" ? "\nHas results" : result === "failed" ? "\nIts run failed" : ""}`;
        box.append(runRow);
      }
    }
    return box;
  }

  /** A subject's or run's row: Ctrl/Shift-click selects it, right-click (⋯) runs it. */
  private row(id: string, label: string, detail: string, pick: Picked, open: () => void, twisty?: string, result?: RunResult, mask = false): HTMLElement {
    const row = el("div", `datasets-row${this.picked.has(id) ? " picked" : ""}`);
    const mark = el("span", `datasets-mark ${twisty ? "twisty" : "none"}`, twisty ?? "");
    const status = el("span", `datasets-glyph ${result ?? ""}`, result === "done" ? "✓" : result === "failed" ? "✗" : "");
    mark.title = result === "done" ? "Has results" : result === "failed" ? "Its run failed" : twisty ? "" : "No results yet";
    const main = el("button", "datasets-row-main");
    main.type = "button";
    main.title = `${pick.label}\nClick: open · Ctrl/Shift-click: select several · right-click: run`;
    main.append(mark, el("span", "datasets-row-label", label), el("span", "datasets-row-detail", detail));
    if (mask) {
      const dot = el("span", "datasets-mask", "●");
      dot.title = "Has a mask edited by hand";
      main.append(dot);
    }
    main.append(status);
    main.addEventListener("click", (event) => {
      if (event.ctrlKey || event.metaKey || event.shiftKey) {
        if (!this.picked.delete(id)) this.picked.set(id, pick);
        this.render();
        return;
      }
      open();
    });
    main.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      const many = this.picked.has(id) && this.picked.size > 1;
      const one = !pick.include.includes("*");
      popupMenu(main, many ? this.manyActions(main) : [[`Run QSM for ${pick.label}`, () => this.runQsm([pick])], ["Run pipeline…", () => this.runWith(main, pick.bids, [pick.include])],
        ...(one && this.host.viewDataset ? [["View inputs", () => this.host.viewDataset?.(pick.bids, pick.include)] as MenuEntry] : []),
        ...(one && result && this.host.deleteRunResults ? [["Delete this run's results…", () => this.host.deleteRunResults?.(`${pick.bids}/derivatives/qsmxt`, pick.include), { danger: true }] as MenuEntry] : [])]);
    });
    row.append(main);
    return row;
  }

  /** A row with no selection or run actions (the Results child and its variants). */
  private plainRow(twisty: string, label: string, detail: string, open: () => void, kind: string): HTMLElement {
    const row = el("div", `datasets-row ${kind}`);
    const main = el("button", "datasets-row-main");
    main.type = "button";
    main.append(el("span", `datasets-mark ${twisty ? "twisty" : "none"}`, twisty), el("span", "datasets-row-label", label), el("span", "datasets-row-detail", detail));
    main.addEventListener("click", open);
    row.append(main);
    return row;
  }

  /** A run: its results, or its first magnitude image. */
  private openRun(bids: string, r: Run, results?: Found): void {
    if (results && runResults(this.host.vfs, results.path).get(r.key) === "done") return this.host.viewResults(results.path, r.key);
    const parts = keyParts(r.key);
    const dir = `${bids}/sub-${parts.subject}${parts.session ? `/ses-${parts.session}` : ""}/anat`;
    const tokens = r.key.split("_").slice(0, -1);
    let first: string | undefined;
    try {
      first = [...this.host.vfs.walk(dir)].map(([p]) => p)
        .filter((p) => /\.nii(\.gz)?$/.test(p) && /part-mag/.test(p) && tokens.every((t) => p.split("/").pop()!.includes(t)))
        .sort()[0];
    } catch {}
    if (first) this.host.openFile(first);
  }

  private runQsm(picked: Picked[]): void {
    const byDataset = new Map<string, string[]>();
    for (const p of picked) byDataset.set(p.bids, [...(byDataset.get(p.bids) ?? []), p.include]);
    for (const [bids, includes] of byDataset) this.host.command(`qsmxt run ${quoteArg(bids)} --include ${includes.map(quoteArg).join(" ")}`);
  }

  /** Run pipeline…: the pipelines to run `bids` (its runs `includes`, or all) with. */
  private runWith(anchor: HTMLElement, bids: string, includes: string[]): void {
    const found = this.host.recogniser.found.get(bids);
    const report = found?.kind === "bids" ? found.report : undefined;
    runMenu(this.host.pipelines, anchor, bids, includes, report);
  }

  /** Run pipeline… for the selection: one dataset at a time (a menu runs one). */
  private runPicked(anchor: HTMLElement): void {
    const picked = [...this.picked.values()];
    const datasets = new Set(picked.map((p) => p.bids));
    if (datasets.size > 1) return this.host.pipelines.note("Choose runs of one dataset for Run pipeline… (or Run QSM, which runs each dataset).", "info");
    this.runWith(anchor, picked[0].bids, picked.map((p) => p.include));
  }

  private manyActions(anchor: HTMLElement): [string, () => void][] {
    const picked = [...this.picked.values()];
    return [
      [`Run QSM for these ${picked.length}`, () => this.runQsm(picked)],
      ["Run pipeline…", () => this.runPicked(anchor)],
      ["Clear the selection", () => { this.picked.clear(); this.render(); }],
    ];
  }

  private renderBar(): void {
    this.bar.hidden = !this.picked.size;
    if (!this.picked.size) return;
    const run = el("button", "datasets-bar-button", `Run QSM (${this.picked.size})`);
    run.type = "button";
    run.addEventListener("click", () => this.runQsm([...this.picked.values()]));
    const runWith = el("button", "datasets-bar-button", "Run pipeline…");
    runWith.type = "button";
    runWith.title = "Run them with a custom pipeline, QSMxT's defaults or a toolbox pipeline";
    runWith.addEventListener("click", () => this.runPicked(runWith));
    const clear = el("button", "datasets-bar-button quiet", "Clear");
    clear.type = "button";
    clear.addEventListener("click", () => { this.picked.clear(); this.render(); });
    this.bar.replaceChildren(el("span", "", `${this.picked.size} selected`), run, runWith, clear);
  }
}
