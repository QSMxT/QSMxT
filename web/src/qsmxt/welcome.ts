/**
 * The Welcome tab: a compact hero, the ways to start ("Get started"), what is in the workspace
 * with what can be done with each item ("Your data", kept up to date as files arrive), and a
 * footer of links. It is a dock panel (not kept in the saved layout) opened first on each
 * load unless the visitor turned that off; the Layout menu's "Show welcome" brings it back.
 */
import type { DataCard } from "./guide.ts";
import type { Found, Pending } from "./recognise.ts";
import { datasetOf, resultsSources, runResults, variantName } from "./datamodel.ts";
import type { Vfs } from "./vfs.ts";

export interface WelcomeHost {
  /** The files (variant names for nested results). */
  vfs?: Vfs;
  /** The datasets running now (their cards say so). */
  processing?(): Set<string>;
  /** What the intro says (the native back end says where QSMxT runs). */
  intro?: string;
  example(): void;
  uploadFiles(): void;
  uploadFolder(): void;
  /** Works in a folder on this computer (linked.ts), when the browser can. */
  linkFolder?(): void;
  openTui(): void;
  openShell(): void;
  /** What QSMxT recognised in /data, newest first. */
  found(): Found[];
  /** A recognised item's card: what it is and its actions (guide.ts). */
  card(found: Found): DataCard;
  /** What is being written now (a download, an upload), shown as cards from the start. */
  pending(): Pending[];
}

const SKIP_KEY = "qsmxt-welcome-skip";

/** Whether the Welcome tab opens when the page loads. */
export function welcomeOnStart(): boolean {
  try {
    return localStorage.getItem(SKIP_KEY) !== "1";
  } catch {
    return true;
  }
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className?: string, text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text !== undefined) e.textContent = text;
  return e;
}

// Icons drawn like the file toolbar's (24 × 24, stroked with the text colour).
const ICONS: Record<string, string> = {
  example: '<path d="M12 3l1.8 4.7L18.5 9.5l-4.7 1.8L12 16l-1.8-4.7L5.5 9.5l4.7-1.8z"/><path d="M19 15l.7 1.8 1.8.7-1.8.7-.7 1.8-.7-1.8-1.8-.7 1.8-.7z"/>',
  upload: '<path d="M12 15V4M7.5 8.5 12 4l4.5 4.5"/><path d="M4 15v3a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-3"/>',
  tui: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 8h18M6.5 6h.01M9 6h.01"/><path d="M7 12h10M7 15.5h6"/>',
  shell: '<path d="M5 8l5 4-5 4"/><path d="M12 17h7"/>',
  mask: '<circle cx="12" cy="12" r="8"/><path d="M12 4a8 8 0 0 0 0 16z" fill="currentColor" stroke="none" opacity=".45"/><path d="M4 12h16"/>',
  bids: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M9 13l2 2 4-4"/>',
  dicom: '<rect x="4" y="3" width="16" height="18" rx="2"/><circle cx="12" cy="11" r="3.5"/><path d="M8 18h8"/>',
  nifti: '<path d="M13 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9z"/><path d="M13 3v6h6M9 14h6M9 17h4"/>',
  results: '<path d="M4 19V5M4 19h16"/><path d="M8 15l3-4 3 2 4-6"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6"/><path d="M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3"/>',
};

function icon(name: string, className = "welcome-icon"): HTMLSpanElement {
  const span = el("span", className);
  span.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] ?? ""}</svg>`;
  return span;
}

function tileText(title: string, detail: string): HTMLSpanElement {
  const text = el("span", "welcome-tile-text");
  text.append(el("strong", "", title), el("span", "", detail));
  return text;
}

function tile(title: string, detail: string, iconName: string, run: () => void, id: string, primary = false): HTMLButtonElement {
  const b = el("button", `welcome-tile${primary ? " primary" : ""}`);
  b.type = "button";
  b.dataset.action = id;
  b.append(icon(iconName), tileText(title, detail));
  b.addEventListener("click", run);
  return b;
}

function link(text: string, href: string): HTMLAnchorElement {
  const a = el("a", "", text);
  a.href = href;
  a.target = "_blank";
  a.rel = "noopener";
  return a;
}

const KIND_ICON: Record<string, string> = { "BIDS dataset": "bids", "DICOM folder": "dicom", "Loose NIfTI": "nifti", "QSMxT results": "results" };

export class Welcome {
  readonly element = el("div", "welcome");
  private readonly data = el("div", "welcome-data-list");

  constructor(private readonly host: WelcomeHost) {
    const h = host;
    const inner = el("div", "welcome-inner");

    const hero = el("div", "welcome-hero");
    const logo = el("img");
    logo.src = "brand/qsmxt.svg";
    logo.alt = "";
    const heading = el("div");
    heading.append(el("h2", "welcome-title", "Welcome to QSMxT"),
      el("p", "welcome-intro", this.host.intro ?? "QSMxT runs entirely in your browser. Your files stay on your computer, kept in this browser until you clear them."));
    hero.append(logo, heading);

    // Upload is one tile: the tile chooses files; a quiet link inside it chooses a folder.
    const upload = el("div", "welcome-tile welcome-upload");
    upload.dataset.action = "upload-files";
    upload.tabIndex = 0;
    upload.setAttribute("role", "button");
    const uploadText = tileText("Upload your data", "NIfTI, BIDS or DICOM files");
    const folder = el("button", "welcome-folder", "or choose a folder");
    folder.type = "button";
    folder.dataset.action = "upload-folder";
    folder.addEventListener("click", (event) => {
      event.stopPropagation();
      h.uploadFolder();
    });
    uploadText.append(folder);
    if (h.linkFolder) {
      const link = el("button", "welcome-folder", "or work in a folder on this computer");
      link.type = "button";
      link.title = "Its files are read in, and results are written back to it";
      link.addEventListener("click", (event) => {
        event.stopPropagation();
        h.linkFolder?.();
      });
      uploadText.append(link);
    }
    upload.append(icon("upload"), uploadText);
    upload.addEventListener("click", () => h.uploadFiles());
    upload.addEventListener("keydown", (event) => {
      if (event.target === upload && (event.key === "Enter" || event.key === " ")) {
        event.preventDefault();
        h.uploadFiles();
      }
    });

    const start = el("section", "welcome-start");
    const tiles = el("div", "welcome-tiles");
    tiles.append(
      tile("Try the example", "A 5-echo 3D GRE scan, about 100 MB", "example", () => h.example(), "example", true),
      upload,
      tile("Open the TUI", "Choose every setting, then run", "tui", () => h.openTui(), "tui"),
      tile("Command line", "Type qsmxt commands", "shell", () => h.openShell(), "shell"),
    );
    start.append(el("h3", "", "Get started"), tiles);

    const data = el("section", "welcome-data");
    data.append(el("h3", "", "Your data"), this.data);

    const columns = el("div", "welcome-columns");
    columns.append(start, data);

    const foot = el("div", "welcome-foot");
    const links = el("p", "welcome-links");
    links.append(link("QSMxT documentation", "https://qsmxt.github.io/QSMxT/"));
    if (this.host.intro) {
      // qsmxt web: QSMxT is this computer's own.
    } else {
      links.append(document.createTextNode(" · For no memory limit and full speed, install QSMxT and run "),
        link("qsmxt web", "https://qsmxt.github.io/QSMxT/reference/cli/#qsmxt-web"),
        document.createTextNode(" on your computer · Works best in Chrome or Edge."));
    }
    const skip = el("label", "welcome-skip");
    const box = el("input");
    box.type = "checkbox";
    box.checked = !welcomeOnStart();
    box.addEventListener("change", () => {
      try {
        if (box.checked) localStorage.setItem(SKIP_KEY, "1");
        else localStorage.removeItem(SKIP_KEY);
      } catch {
        // Not kept: it shows again next time.
      }
    });
    skip.append(box, document.createTextNode(" Don't show on start"));
    foot.append(links, skip);

    inner.append(hero, columns, foot);
    this.element.append(inner);
    this.refresh();
  }

  /** "Your data": what is in /data now, as cards with their actions. */
  refresh(): void {
    const pending = this.host.pending();
    const writing = new Set(pending.map((p) => p.path));
    // A dataset's results go in its card (expandable), not cards of their own.
    const all = this.host.found().filter((f) => !writing.has(f.path));
    const datasets = new Set(all.filter((f) => f.kind === "bids").map((f) => f.path));
    const nested = new Map<string, Found[]>();
    for (const f of all) if (f.kind === "results" && datasets.has(datasetOf(f.path))) nested.set(datasetOf(f.path), [...(nested.get(datasetOf(f.path)) ?? []), f]);
    this.nested = nested;
    this.datasetCount = datasets.size;
    const found = all.filter((f) => !(f.kind === "results" && datasets.has(datasetOf(f.path)))).slice(0, Math.max(0, 6 - pending.length));
    const wasPending = this.wasPending;
    this.wasPending = writing;
    if (!found.length && !pending.length) {
      const empty = el("div", "welcome-empty");
      empty.append(icon("bids"), el("p", "", "Nothing here yet. Try the example, upload files, or drop a folder onto the file list: QSMxT recognises BIDS datasets, DICOM folders and loose NIfTI images."));
      this.data.replaceChildren(empty);
      return;
    }
    this.data.replaceChildren(...pending.map((p) => this.pendingCard(p)), ...found.map((f) => {
      const c = this.host.card(f);
      // A card that was being written settles in place, with a short fade.
      const card = el("article", `welcome-card ${c.tone}${wasPending.has(f.path) ? " settled" : ""}`);
      card.dataset.path = f.path;
      const head = el("div", "welcome-card-head");
      const title = el("div", "welcome-card-title");
      title.append(el("strong", "", c.path), el("span", "welcome-card-kind", c.kind));
      head.append(icon(KIND_ICON[c.kind] ?? "nifti", "welcome-card-icon"), title);
      const remove = c.actions.find((a) => a.danger);
      if (remove) {
        const trash = el("button", "welcome-card-trash");
        trash.type = "button";
        trash.title = `Delete ${c.path}`;
        trash.setAttribute("aria-label", trash.title);
        trash.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS.trash}</svg>`;
        trash.addEventListener("click", () => remove.run(trash));
        head.append(trash);
      }
      const detail = el("p", "welcome-card-detail", c.detail);
      if (c.details) {
        // "⚠ 2 problems · Details": the whole line opens the full report.
        const more = el("button", "welcome-card-details", c.detail);
        more.type = "button";
        more.addEventListener("click", () => c.details?.());
        detail.replaceChildren(more);
      }
      if (this.host.processing?.().has(f.path)) detail.prepend(el("span", "welcome-processing", "Processing… "));
      card.append(head, detail);
      const own = this.nested.get(f.path);
      const shown = c.actions.filter((a) => !a.menuOnly && !a.danger);
      if (shown.length) {
        const actions = el("div", "welcome-card-actions");
        for (const a of shown) {
          const b = el("button", a.primary ? "primary" : "", a.label);
          b.type = "button";
          b.addEventListener("click", () => a.run(b));
          actions.append(b);
        }
        card.append(actions);
      }
      if (own?.length) card.append(this.resultsBlock(f.path, own, f.kind === "bids" ? f.report?.runs.length ?? 0 : 0));
      return card;
    }));
  }

  private wasPending = new Set<string>();
  private nested = new Map<string, Found[]>();
  private datasetCount = 0;
  /** Each dataset card's results open or closed, for the session. */
  private readonly expanded = new Map<string, boolean>();

  /** A dataset's results, inside its card: a summary, and when open a row per results set. */
  private resultsBlock(dataset: string, results: Found[], total: number): HTMLElement {
    const box = el("div", "welcome-results");
    const open = this.expanded.get(dataset) ?? (this.datasetCount <= 3);
    const cards = results.map((r) => ({ found: r, card: this.host.card(r) }));
    // Its reconstructions in one line: "QSMxT defaults ✓ · MEDI toolbox 3/4".
    const summary = this.host.vfs ? resultsSources(this.host.vfs, dataset).map((src) => {
      const res = runResults(this.host.vfs!, src.deriv);
      const ok = [...res.values()].filter((x) => x === "done").length;
      const bad = [...res.values()].filter((x) => x === "failed").length;
      return `${src.variant ?? "QSMxT results (unnamed)"} ${total && ok === total && !bad ? "✓" : `${ok}/${total || res.size}`}${bad ? ` (${bad} ✗)` : ""}`;
    }).join(" · ") : `${results.length} results`;
    const toggle = el("button", "welcome-results-toggle", `${open ? "▾" : "▸"} ${summary}`);
    toggle.type = "button";
    toggle.setAttribute("aria-expanded", String(open));
    toggle.addEventListener("click", () => {
      this.expanded.set(dataset, !open);
      this.refresh();
    });
    box.append(toggle);
    if (!open) return box;
    for (const { found: r, card } of cards) {
      const row = el("div", "welcome-results-row");
      const variant = this.host.vfs ? variantName(this.host.vfs, r.path) : undefined;
      row.append(el("strong", "", variant ?? "QSMxT results"), el("span", "welcome-results-detail", card.detail));
      const actions = el("span", "welcome-results-actions");
      for (const a of card.actions) {
        if (a.menuOnly) continue;
        const b = el("button", a.danger ? "welcome-card-trash" : a.primary ? "primary" : "", a.danger ? "" : a.label);
        b.type = "button";
        if (a.danger) {
          b.title = `Delete ${r.path.replace(/^\/data\/?/, "")}`;
          b.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS.trash}</svg>`;
        }
        b.addEventListener("click", () => a.run(b));
        actions.append(b);
      }
      row.append(actions);
      box.append(row);
    }
    return box;
  }

  /** A download's or upload's card: its progress, or why it failed with a Retry. */
  private pendingCard(p: Pending): HTMLElement {
    const card = el("article", `welcome-card ${p.error ? "warn" : "busy"} pending`);
    card.dataset.path = p.path;
    const head = el("div", "welcome-card-head");
    const title = el("div", "welcome-card-title");
    title.append(el("strong", "", p.path.replace(/^\/data\/?/, "") || "/data"), el("span", "welcome-card-kind", p.kind));
    head.append(icon(KIND_ICON[p.kind] ?? (p.kind === "Upload" ? "upload" : "bids"), "welcome-card-icon"), title);
    card.append(head);
    if (p.error) {
      card.append(el("p", "welcome-card-detail", p.error));
      if (p.retry) {
        const actions = el("div", "welcome-card-actions");
        const retry = el("button", "primary", "Retry");
        retry.type = "button";
        retry.addEventListener("click", () => p.retry?.());
        actions.append(retry);
        card.append(actions);
      }
      return card;
    }
    const mb = p.bytes ? ` · ${(p.bytes / 1e6).toFixed(0)} MB` : "";
    const counts = p.total && !p.finished ? ` ${p.done} / ${p.total} files${mb}` : "";
    const label = p.label.replace(/\s*\d+\s*\/\s*\d+ files$/, "");
    card.append(el("p", "welcome-card-detail", `${label}${counts ? ` ·${counts}` : ""}`));
    const bar = el("div", "welcome-progress");
    const fill = el("span");
    if (p.finished || !p.total) bar.classList.add("indeterminate");
    else fill.style.width = `${Math.round((100 * p.done) / p.total)}%`;
    bar.setAttribute("role", "progressbar");
    if (p.total) {
      bar.setAttribute("aria-valuemin", "0");
      bar.setAttribute("aria-valuemax", String(p.total));
      bar.setAttribute("aria-valuenow", String(p.done));
    }
    bar.append(fill);
    card.append(bar);
    return card;
  }
}
