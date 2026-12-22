/**
 * The sidebar's Pipelines tab: every pipeline there is to run, in the TUI's sections: Defaults
 * (QSMxT's), Custom pipelines (the library's, and the datasets' own, tagged), and Toolbox
 * pipelines (the built-in reproductions of published toolboxes; those no dataset here can run
 * dimmed, with why). A click shows what a pipeline is (its description and the settings it
 * changes from QSMxT's defaults); a double-click opens it in the TUI; ⋯ runs it on a dataset (the Run modal),
 * or renames, duplicates, exports, deletes or copies it to a dataset. Import pipeline… (or a
 * .toml dropped on the tab) and New pipeline… are in the header.
 */
import { askText } from "../app/ui.ts";
import { importPipeline, savedPipelines, shortNames, type PipelinesHost, type SavedPipeline } from "./pipelines.ts";
import { popupMenu, type MenuEntry } from "./runhead.ts";
import { DEFAULTS_KEY } from "./runchoices.ts";
import type { Found } from "./recognise.ts";
import type { TuiState } from "./tuilink.ts";
import type { Vfs } from "./vfs.ts";
import { el } from "../app/dom.ts";


const quoteArg = (s: string) => (/^[\w./@=+:,-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

/** A pipeline as the tab lists it. */
interface Item {
  /** What `--pipeline` and `qsmxt pipelines` take: a built-in id, or a saved pipeline's slug. */
  arg: string;
  name: string;
  description: string;
  kind: "default" | "custom" | "toolbox";
  /** A dataset's own copy: that dataset. */
  dataset?: string;
  /** Why no dataset here can run it (a toolbox pipeline). */
  unavailable?: string;
  /** The TUI's untitled draft (not saved yet). */
  draft?: boolean;
  /** Open in the TUI now (saved as it is edited). */
  open?: boolean;
}

export interface PipelinesPanelHost extends PipelinesHost {
  vfs: Vfs;
  /** What the page recognised in /data (the BIDS datasets and their reports). */
  found(): Found[];
  /** What the running TUI has open, and its untitled draft; undefined when no TUI runs. */
  tuiState(): TuiState | undefined;
  /** Shows a pipeline's details tab (pipelineview.ts): a preview, or kept (`pin`). */
  showDetails?(pipeline: { key: string; arg: string; name: string; dataset?: string; unavailable?: string }, actions: (anchor: HTMLElement) => MenuEntry[], pin: boolean): void;
}

export class PipelinesPanel {
  readonly element = el("div", "pipelines-panel");
  private readonly input = el("input");
  private readonly list = el("div", "pipelines-list");
  private readonly summary = el("div", "pipelines-summary");
  /** The built-ins, from `qsmxt pipelines list` (once). */
  private builtIns: { id: string; name: string }[] | undefined;
  private selected: string | undefined;

  constructor(private readonly host: PipelinesPanelHost) {
    this.input.type = "file";
    this.input.accept = ".toml,text/plain";
    this.input.hidden = true;
    this.input.addEventListener("change", () => {
      const file = this.input.files?.[0];
      this.input.value = "";
      if (file) void importPipeline(host, file);
    });
    const head = el("div", "pipelines-panel-head");
    const importButton = el("button", "datasets-bar-button quiet", "Import pipeline…");
    importButton.type = "button";
    importButton.title = "Add a pipeline file (.toml) to your pipelines; you can also drop one here";
    importButton.addEventListener("click", () => this.chooseFile());
    const newButton = el("button", "datasets-bar-button", "New pipeline…");
    newButton.type = "button";
    newButton.title = "A new pipeline of your own, in the TUI: choose where it starts, then name it; it is saved as you edit it";
    newButton.addEventListener("click", () => this.newPipeline());
    head.append(newButton, importButton);
    this.summary.hidden = true;
    this.element.append(head, this.input, this.list, this.summary);
    // A pipeline file dropped on the tab is imported.
    this.element.addEventListener("dragover", (event) => {
      if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
    });
    this.element.addEventListener("drop", (event) => {
      const file = event.dataTransfer?.files?.[0];
      if (!file || !/\.toml$/i.test(file.name)) return;
      event.preventDefault();
      event.stopPropagation();
      void importPipeline(host, file);
    });
    void this.loadBuiltIns();
  }

  /** Chooses a pipeline file to import. */
  chooseFile(): void {
    this.input.click();
  }

  private async loadBuiltIns(): Promise<void> {
    // QSMxT's own (built in and toolbox), as `pipelines.list` names them.
    const all = await this.host.call("pipelines.list", { dataset: null }).catch(() => []);
    this.builtIns = all.filter((p) => p.kind !== "saved").map((p) => ({ id: p.id, name: p.name }));
    this.render();
  }

  /** The saved pipelines (the library's, and each dataset's own), as QSMxT last listed them. */
  private saved: { p: SavedPipeline; dataset?: string }[] = [];
  private savedTimer: ReturnType<typeof setTimeout> | undefined;

  /** The saved pipelines asked for again (`pipelines.list`), drawn again when they changed. */
  private loadSavedSoon(): void {
    clearTimeout(this.savedTimer);
    this.savedTimer = setTimeout(() => void (async () => {
      const datasets = this.bidsDatasets().map((f) => f.path);
      const [library, ...own] = await Promise.all([savedPipelines(this.host.call), ...datasets.map((d) => savedPipelines(this.host.call, d))]);
      const saved = [...library.map((p) => ({ p })), ...own.flatMap((list, i) => list.map((p) => ({ p, dataset: datasets[i] })))];
      if (JSON.stringify(saved) === JSON.stringify(this.saved)) return;
      this.saved = saved;
      this.render();
    })(), 150);
  }

  private bidsDatasets(): Found[] {
    return this.host.found().filter((f) => f.kind === "bids" && f.status === "done");
  }

  /** Every pipeline, in sections. */
  private items(): Item[] {
    const items: Item[] = [];
    const builtIns = this.builtIns ?? [];
    const defaults = builtIns.find((b) => b.name === "QSMxT defaults");
    items.push({ arg: defaults?.id ?? "qsmxt", name: "QSMxT defaults", description: "QSMxT's own settings", kind: "default" });
    const custom = this.saved;
    this.loadSavedSoon();
    // The TUI's untitled draft first, then the saved ones (the one open in the TUI marked).
    const tui = this.host.tuiState();
    if (tui?.draft) items.push({ arg: "", name: "Untitled pipeline", description: `from ${tui.draft.from_name} · not saved yet`, kind: "custom", draft: true, open: tui.pipeline_open?.kind === "draft" });
    const open = tui?.pipeline_open?.kind === "saved" ? tui.pipeline_open : undefined;
    for (const { p, dataset } of custom) {
      const isOpen = !!open && open.slug === p.slug && (open.place === "dataset") === !!dataset;
      items.push({ arg: p.slug, name: p.name, description: isOpen ? "open in the TUI · saved as you edit it" : p.description, kind: "custom", dataset, open: isOpen });
    }
    // Toolbox pipelines: those some dataset here can run, else why not.
    const reports = this.bidsDatasets().flatMap((f) => (f.kind === "bids" && f.report ? f.report.runs : []));
    for (const b of builtIns) {
      if (b === defaults) continue;
      const verdicts = reports.flatMap((r) => r.pipelines.filter((p) => p.id === b.id));
      const ok = !reports.length || verdicts.some((v) => v.ok);
      const reason = verdicts.find((v) => !v.ok)?.reason;
      items.push({ arg: b.id, name: b.name, description: "", kind: "toolbox", unavailable: ok ? undefined : reason ?? "No dataset here can run it" });
    }
    return items;
  }

  private short = new Map<string, string>();

  render(): void {
    const items = this.items();
    const sections: [Item["kind"], string][] = [["default", "Defaults"], ["custom", "Custom pipelines"], ["toolbox", "Toolbox pipelines"]];
    const children: HTMLElement[] = [];
    this.short = shortNames(items.map((i) => i.name));
    for (const [kind, title] of sections) {
      const these = items.filter((i) => i.kind === kind);
      // No custom pipelines yet: no empty section (New pipeline… and Import are in the bar).
      if (!these.length) continue;
      children.push(el("div", "pipelines-section", title));
      for (const item of these) children.push(this.row(item));
    }
    this.list.replaceChildren(...children);
  }

  private row(item: Item): HTMLElement {
    const key = `${item.kind}:${item.dataset ?? ""}:${item.arg}`;
    const row = el("div", `datasets-row${this.selected === key ? " picked" : ""}${item.unavailable ? " unavailable" : ""}${item.draft ? " draft" : ""}${item.open ? " open" : ""}`);
    const main = el("button", "datasets-row-main");
    main.type = "button";
    main.title = `${item.name}${item.unavailable ? `\n${item.unavailable}` : ""}\nClick: what it is · double-click: keep its tab · ↑ ↓: the next`;
    main.append(el("span", "datasets-row-label pipeline-name", this.short.get(item.name) ?? item.name), el("span", "datasets-row-detail", item.dataset ? `this dataset: ${item.dataset.replace(/^\/data\//, "")}` : item.description));
    main.dataset.key = key;
    main.addEventListener("click", () => this.pick(item, false));
    // Double-click: its tab kept (the untitled draft: the TUI).
    main.addEventListener("dblclick", () => (item.draft || !this.host.showDetails ? this.open(item) : this.pick(item, true)));
    main.addEventListener("keydown", (event) => {
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      event.preventDefault();
      const rows = [...this.list.querySelectorAll<HTMLButtonElement>(".datasets-row-main")];
      const next = rows[rows.indexOf(main) + (event.key === "ArrowDown" ? 1 : -1)];
      next?.click();
      this.list.querySelector<HTMLButtonElement>(`.datasets-row-main[data-key="${CSS.escape(next?.dataset.key ?? "")}"]`)?.focus();
    });
    const more = el("button", "datasets-more", "⋯");
    more.type = "button";
    more.title = "Actions";
    more.addEventListener("click", () => popupMenu(more, this.actions(item, more)));
    main.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      popupMenu(main, this.actions(item, main), event);
    });
    row.append(main, more);
    return row;
  }

  /** A pipeline chosen: its details tab (a preview; `pin`: kept), or the draft's summary here. */
  private pick(item: Item, pin: boolean): void {
    const key = `${item.kind}:${item.dataset ?? ""}:${item.arg}`;
    this.selected = key;
    this.render();
    this.list.querySelector<HTMLButtonElement>(`.datasets-row-main[data-key="${CSS.escape(key)}"]`)?.focus();
    if (item.draft || !this.host.showDetails) return void this.showSummary(item);
    this.summary.hidden = true;
    this.host.showDetails({ key, arg: item.arg, name: item.name, dataset: item.dataset, unavailable: item.unavailable }, (anchor) => this.actions(item, anchor), pin);
  }

  private open(item: Item): void {
    this.host.tui(item.draft ? { tab: "pipeline" } : { load_pipeline: item.arg, tab: "pipeline" });
  }

  /** What a pipeline is: its description and the settings it changes from QSMxT's defaults. */
  private async showSummary(item: Item): Promise<void> {
    this.summary.hidden = false;
    if (item.draft) {
      const save = el("button", "datasets-bar-button", "Save as…");
      save.type = "button";
      save.addEventListener("click", () => this.actions(item, save)[0][1]?.());
      const discard = el("button", "datasets-bar-button quiet", "Discard…");
      discard.type = "button";
      discard.addEventListener("click", () => this.actions(item, discard)[2][1]?.());
      this.summary.replaceChildren(el("strong", "", item.name), el("p", "muted", `The TUI's settings, changed ${item.description}. Save it to keep it as a pipeline of your own.`), save, discard);
      return;
    }
    this.summary.replaceChildren(el("strong", "", item.name), el("p", "muted", "Reading it…"));
    const args = ["pipelines", "show", item.arg, ...(item.dataset ? ["--bids", item.dataset] : [])];
    const r = await this.host.quiet(args);
    const lines = (r.code === 0 ? r.stdout : r.stderr).split("\n").map((l) => l.trimEnd()).filter(Boolean);
    // `qsmxt pipelines show`: its name, its description and where it is, then each setting it
    // changes ("Section  setting  default → value").
    const changes = lines.slice(1).filter((l) => /→/.test(l));
    const key = changes.filter((l) => /mask|unwrap|background|bg_removal|invers|algorithm/i.test(l));
    const parts: HTMLElement[] = [el("strong", "", item.name)];
    if (item.description) parts.push(el("p", "", item.description));
    if (item.unavailable) parts.push(el("p", "pipelines-unavailable", item.unavailable));
    if (r.code !== 0) parts.push(el("p", "run-error", lines.pop() ?? "Could not read it."));
    else if (item.kind === "default") parts.push(el("p", "muted", "QSMxT's own settings."));
    else {
      parts.push(el("p", "muted", `${changes.length} setting${changes.length === 1 ? "" : "s"} differ${changes.length === 1 ? "s" : ""} from QSMxT defaults`));
      const list = el("ul", "pipelines-changes");
      list.append(...(key.length ? key : changes).slice(0, 8).map((l) => el("li", "", l.trim())));
      parts.push(list);
    }
    const open = el("button", "datasets-bar-button", "Open in TUI");
    open.type = "button";
    open.addEventListener("click", () => this.open(item));
    parts.push(open);
    this.summary.replaceChildren(...parts);
  }

  private actions(item: Item, anchor: HTMLElement): MenuEntry[] {
    const h = this.host;
    if (item.draft) {
      return [
        ["Save as…", () => void (async () => {
          const name = await askText("Save the untitled pipeline as:", "");
          if (name) h.tui({ save_draft: name });
        })()],
        ["Open in TUI", () => h.tui({ tab: "pipeline" })],
        ["Discard…", () => void (async () => {
          const { ask } = await import("../app/ui.ts");
          if (await ask("Discard the untitled pipeline? Its settings go; the TUI goes back to the pipeline it started from.", { confirm: "Discard", danger: true })) h.tui({ discard_draft: true });
        })(), { danger: true }],
      ];
    }
    const bids = (item.dataset ? ["--bids", quoteArg(item.dataset)] : []).join(" ");
    const done = () => h.changed();
    const datasets = this.bidsDatasets();
    const items: MenuEntry[] = [
      // The Run modal with this pipeline chosen, on a dataset chosen there (its own, for a dataset's copy).
      ["Run…", () => h.run({ bids: item.dataset ?? datasets[0].path, pick: item.kind === "default" ? DEFAULTS_KEY : item.dataset ? `qsm:dataset:${item.arg}` : `qsm:${item.arg}`, chooseDataset: !item.dataset }),
        datasets.length ? undefined : { disabled: true, title: "No BIDS dataset in /data yet" }],
      ["Open in TUI", () => this.open(item)],
    ];
    // A saved pipeline (the library's or a dataset's): changed in a TUI tab of its own.
    if (item.kind === "custom") items.push(["Edit", () => h.editPipeline(item.arg, item.name, item.dataset)]);
    const pipelines = async (args: string[], note: string) => {
      const r = await h.quiet(["pipelines", ...args]);
      if (r.code !== 0) return h.note((r.stderr || r.stdout).trim().split("\n").pop() ?? "That did not work", "error");
      h.note(note, "info");
      done();
    };
    const library = item.kind === "custom" && !item.dataset;
    if (library) {
      items.push(["Rename…", () => void (async () => {
        const name = await askText(`Rename “${item.name}” to:`, item.name);
        if (name && name !== item.name) await pipelines(["rename", item.arg, name], `Renamed to “${name}”.`);
      })()]);
    }
    items.push(["Duplicate…", () => void (async () => {
      const name = await askText(`Copy “${item.name}” to your pipelines as:`, `${item.name} copy`);
      if (name) await pipelines(["copy", item.arg, name, ...(item.dataset ? ["--bids", item.dataset] : [])], `Copied as “${name}”.`);
    })()]);
    items.push(["Export", () => void (async () => {
      const path = `/tmp/qsmxt-import/export-${item.arg.replace(/[^\w.-]/g, "_")}.toml`;
      h.vfs.mkdirp("/tmp/qsmxt-import");
      const r = await h.quiet(["pipelines", "export", item.arg, path, ...(item.dataset ? ["--bids", item.dataset] : [])]);
      const bytes = r.code === 0 ? await h.readBack(path) : undefined;
      if (!bytes) return h.note((r.stderr || "Export failed").trim(), "error");
      h.download(bytes, `${item.arg}.toml`);
      h.vfs.remove(path);
    })()]);
    if (library) {
      if (datasets.length) {
        items.push(["Copy to dataset…", () => popupMenu(anchor, datasets.map((f): MenuEntry => [`Copy to ${f.path.replace(/^\/data\//, "")}`,
          () => void pipelines(["save-to-dataset", item.arg, f.path], `Copied to ${f.path.replace(/^\/data\//, "")}/code/qsmxt/pipelines.`)]))]);
      }
      items.push(["Delete…", () => void (async () => {
        const { ask } = await import("../app/ui.ts");
        if (await ask(`Delete “${item.name}” from your pipelines? Results made with it are kept.`, { confirm: "Delete", danger: true })) {
          await pipelines(["rm", item.arg], `Deleted “${item.name}”.`);
        }
      })(), { danger: true }]);
    }
    void bids;
    return items;
  }

  /** New pipeline…: `qsmxt pipelines new --tui` in a tab of its own; Save and exit names it. */
  private newPipeline(): void {
    this.host.newPipeline();
  }
}
