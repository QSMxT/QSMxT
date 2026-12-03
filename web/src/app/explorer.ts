import { formatSize, type Entry, type WorkspaceFiles } from "./files.ts";
import { EMPTY_NOTEBOOK } from "./notebook.ts";
import { ask, askChoice, startsSomething, uniqueLabels } from "./ui.ts";
import { revealIn } from "./scroll.ts";

/** The type of an explorer drag's data: the dragged entry's workspace path. */
const DRAG_TYPE = "application/x-workspace-path";

export interface ExplorerActions {
  /**
   * Opens a file. `editing`: as text (a double-click, "Edit as text"). `preview`: a single
   * click, which a page may show in a tab the next single click reuses.
   */
  open(path: string, editing?: boolean, preview?: boolean): void;
  /** Opens the terminal in a workspace directory. */
  terminalHere(dir: string): void;
  /** A file or folder was renamed or moved (dragged to another folder): tabs follow it. */
  renamed(from: string, to: string): void;
  deleted(path: string): void;
  error(message: string): void;
}

/** How a page that is not the containers page shows the explorer. */
export interface ExplorerOptions {
  /** Offer "New notebook" (default true). */
  notebooks?: boolean;
  /** The empty workspace's hint, and its buttons (label and the selector of the button they press). */
  emptyText?: string;
  emptyActions?: [string, string][];
  /** Where the workspace is, for paths shown and copied (default /data). */
  location?: string;
  /** A badge after an entry's name: what the page recognised it as. */
  badge?(entry: Entry): Badge | undefined;
  /** Actions on an entry, listed first in its context menu (a separator follows them). */
  menu?(entry: Entry): MenuItem[];
  /** Actions on several entries selected together (Ctrl- or Shift-click), for their context menu. */
  menuMany?(entries: Entry[]): MenuItem[];
  /** Deleting an entry the page handles itself (asking first): its handler, else the usual Delete. */
  remove?(entry: Entry): (() => void) | undefined;
}

export interface Badge {
  text: string;
  /** Shown on hover. */
  title?: string;
  tone?: "ok" | "warn" | "info" | "busy";
}

/** A context-menu entry: its label, its shortcut, and what it does. */
export type MenuItem = [string, string, () => void];

const ICONS = {
  folder: '<path d="M3 6.5A1.5 1.5 0 0 1 4.5 5h4l1.5 2h7.5A1.5 1.5 0 0 1 19 8.5v8a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 3 16.5z"/>',
  folderOpen: '<path d="M3 6.5A1.5 1.5 0 0 1 4.5 5h4l1.5 2h7.5A1.5 1.5 0 0 1 19 8.5V10H7.2a1.5 1.5 0 0 0-1.4 1L3.6 17.5M3.6 17.5 6 11h15l-2.3 6.1a1.5 1.5 0 0 1-1.4.9H4.5a1 1 0 0 1-.9-.5"/>',
  drive: '<rect x="3" y="6" width="18" height="12" rx="2"/><path d="M7 14h.01M11 14h6"/>',
  file: '<path d="M6 3h8l4 4v13a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/><path d="M14 3v4h4"/>',
  brain: '<path d="M12 5a3 3 0 0 0-5.6 1.5A3 3 0 0 0 5 12a3 3 0 0 0 2 5 3 3 0 0 0 5 1.5V5zM12 5a3 3 0 0 1 5.6 1.5A3 3 0 0 1 19 12a3 3 0 0 1-2 5 3 3 0 0 1-5 1.5"/>',
  table: '<rect x="4" y="5" width="16" height="14" rx="1"/><path d="M4 10h16M4 14.5h16M10 5v14"/>',
  image: '<rect x="4" y="5" width="16" height="14" rx="1"/><circle cx="9" cy="10" r="1.5"/><path d="m20 16-5-5-8 8"/>',
  text: '<path d="M6 3h8l4 4v13a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z"/><path d="M14 3v4h4M8.5 12h7M8.5 15.5h7"/>',
  code: '<path d="m9 8-4 4 4 4M15 8l4 4-4 4"/>',
  notebook: '<rect x="5" y="3" width="14" height="18" rx="1.5"/><path d="M9 3v18M12 8h4M12 12h4"/>',
};

function icon(entry: Entry, open: boolean): [string, string] {
  if (entry.mounted) return [ICONS.drive, "mounted"];
  if (entry.dir) return [open ? ICONS.folderOpen : ICONS.folder, "folder"];
  const name = entry.name.toLowerCase();
  if (/\.(nii(\.gz)?|mgz|mgh|nrrd|mha|mhd|mif|gii|trk|tck|trx|stl|obj|vtk)$/.test(name)) return [ICONS.brain, "nifti"];
  if (/\.ipynb$/.test(name)) return [ICONS.notebook, "notebook"];
  if (/\.(csv|tsv)$/.test(name)) return [ICONS.table, "table"];
  if (/\.(png|jpe?g|gif|webp|svg|bmp|pdf)$/.test(name)) return [ICONS.image, "image"];
  if (/\.(sh|py|m|r|jl|js|ts|json|ya?ml|toml|lua|c|h|cpp|rs|html?)$/.test(name)) return [ICONS.code, "code"];
  if (/\.(txt|md|markdown|log|bvec|bval|tex)$/.test(name)) return [ICONS.text, "text"];
  return [ICONS.file, "file"];
}

function svg(paths: string): string {
  return `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths}</svg>`;
}

function parentOf(path: string): string {
  return path.split("/").slice(0, -1).join("/");
}

/** A keyboard-driven file tree of the workspace, in the style of a code editor's explorer. */
export class Explorer {
  readonly element: HTMLElement;
  private readonly workspace: WorkspaceFiles;
  private readonly actions: ExplorerActions;
  private readonly options: ExplorerOptions;
  private readonly expanded = new Set<string>();
  private readonly menu: HTMLElement;
  private selected: string | undefined;
  /** Entries selected together with `selected` (Ctrl- or Shift-click); always includes it. */
  private selection = new Set<string>();
  private highlighted: string | undefined;
  private entries = new Map<string, Entry>();
  private renaming: { path: string; isNew: boolean } | undefined;
  private rendering: Promise<void> | undefined;
  private renderAgain = false;
  /** The entry being dragged within the tree. */
  private dragging: string | undefined;
  private dropTarget: string | undefined;
  private expandTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(element: HTMLElement, workspace: WorkspaceFiles, actions: ExplorerActions, options: ExplorerOptions = {}) {
    this.element = element;
    this.workspace = workspace;
    this.actions = actions;
    this.options = options;
    element.tabIndex = 0;
    element.role = "tree";
    element.addEventListener("keydown", (event) => this.keydown(event));
    element.addEventListener("contextmenu", (event) => {
      if (event.target === element) {
        event.preventDefault();
        this.select(undefined);
        this.showMenu(event, undefined);
      }
    });
    element.addEventListener("click", (event) => { if (event.target === element) this.select(undefined); });
    this.listenForMoves();
    this.menu = document.createElement("div");
    this.menu.className = "context-menu";
    this.menu.hidden = true;
    document.body.append(this.menu);
    document.addEventListener("pointerdown", (event) => { if (!this.menu.contains(event.target as Node)) this.menu.hidden = true; });
    document.addEventListener("keydown", (event) => { if (event.key === "Escape") this.menu.hidden = true; });
  }

  private get location(): string {
    return this.options.location ?? "/data";
  }

  /** The selected entries' paths: several after Ctrl- or Shift-click, else the one selected. */
  selectedPaths(): string[] {
    return this.selection.size ? [...this.selection] : this.selected ? [this.selected] : [];
  }

  /** The directory new files go in: the selected folder, or the selected file's folder. */
  currentDir(): string {
    if (!this.selected) return "";
    return this.entries.get(this.selected)?.dir ? this.selected : parentOf(this.selected);
  }

  expand(path: string): void {
    const parts = path.split("/");
    for (let i = 1; i <= parts.length; i++) this.expanded.add(parts.slice(0, i).join("/"));
  }

  /** Marks the file shown in the active tab. */
  highlight(path: string | undefined): void {
    this.highlighted = path;
    for (const row of this.element.querySelectorAll<HTMLElement>(".row")) row.classList.toggle("active", row.dataset.path === path);
  }

  select(path: string | undefined, extend: "" | "toggle" | "range" | "keep" = ""): void {
    if (extend === "range" && this.selected && path) {
      const rows = this.visibleRows().map((row) => row.dataset.path!);
      const [a, b] = [rows.indexOf(this.selected), rows.indexOf(path)].sort((x, y) => x - y);
      if (a >= 0) for (const p of rows.slice(a, b + 1)) this.selection.add(p);
      this.selection.add(this.selected);
    } else if (extend === "toggle" && path) {
      if (!this.selection.size && this.selected) this.selection.add(this.selected);
      if (this.selection.has(path)) {
        this.selection.delete(path);
        path = [...this.selection].pop();
      } else this.selection.add(path);
    } else if (extend !== "keep") {
      this.selection.clear();
    }
    if (this.selection.size === 1) this.selection.clear();
    this.selected = path;
    for (const row of this.element.querySelectorAll<HTMLElement>(".row")) {
      const selected = row.dataset.path === path || this.selection.has(row.dataset.path!);
      row.classList.toggle("selected", selected);
      row.setAttribute("aria-selected", String(selected));
      if (selected) revealIn(this.element, row);
    }
  }

  /** Re-reads the workspace. Waits while a name is being edited. */
  refresh(): Promise<void> {
    if (this.renaming) return Promise.resolve();
    if (this.rendering) {
      this.renderAgain = true;
      return this.rendering;
    }
    this.rendering = (async () => {
      do {
        this.renderAgain = false;
        const entries = new Map<string, Entry>();
        const list = document.createElement("ul");
        list.role = "group";
        await this.renderLevel(list, "", 0, entries);
        if (this.renaming) return;
        this.entries = entries;
        this.element.replaceChildren(...(list.childNodes.length ? [list] : [this.emptyHint()]));
        if (this.selected && !entries.has(this.selected)) this.selected = undefined;
        for (const p of [...this.selection]) if (!entries.has(p)) this.selection.delete(p);
        this.select(this.selected, "keep");
        this.highlight(this.highlighted);
      } while (this.renderAgain);
    })().finally(() => { this.rendering = undefined; });
    return this.rendering;
  }

  private emptyHint(): HTMLElement {
    const hint = document.createElement("div");
    hint.className = "empty";
    const title = document.createElement("p");
    title.textContent = "Your workspace is empty";
    const detail = document.createElement("p");
    detail.className = "muted";
    detail.textContent = this.options.emptyText ?? "Files here are at /data in every container. Drop files anywhere in this panel, or:";
    const actions = document.createElement("div");
    actions.className = "empty-actions";
    for (const [label, target] of this.options.emptyActions ?? [["Upload files", "#upload"], ["Add an example image", "#example"], ["New notebook", "#new-notebook"]]) {
      const action = document.createElement("button");
      action.type = "button";
      action.textContent = label;
      action.addEventListener("click", () => document.querySelector<HTMLButtonElement>(target)?.click());
      actions.append(action);
    }
    hint.append(title, detail, actions);
    return hint;
  }

  private async renderLevel(parent: HTMLElement, path: string, depth: number, entries: Map<string, Entry>): Promise<void> {
    let children: Entry[] = [];
    try {
      children = await this.workspace.list(path);
    } catch (error) {
      this.actions.error(`Could not list /data/${path}: ${error instanceof Error ? error.message : error}`);
    }
    for (const entry of children) {
      entries.set(entry.path, entry);
      const open = entry.dir && this.expanded.has(entry.path);
      const item = document.createElement("li");
      const row = document.createElement("div");
      row.className = "row";
      row.role = "treeitem";
      row.dataset.path = entry.path;
      row.style.setProperty("--depth", String(depth));
      if (entry.dir) row.setAttribute("aria-expanded", String(open));
      const [paths, kind] = icon(entry, open);
      const twisty = document.createElement("span");
      twisty.className = `twisty${entry.dir ? (open ? " open" : " closed") : ""}`;
      const glyph = document.createElement("span");
      glyph.className = `icon ${kind}`;
      glyph.innerHTML = svg(paths);
      const name = document.createElement("span");
      name.className = "name";
      name.textContent = entry.name;
      const detail = document.createElement("span");
      detail.className = "detail";
      detail.textContent = entry.mounted ? "mounted" : formatSize(entry.size);
      row.append(twisty, glyph, name);
      const badge = this.options.badge?.(entry);
      if (badge) {
        const tag = document.createElement("span");
        tag.className = `badge${badge.tone ? ` ${badge.tone}` : ""}`;
        tag.textContent = badge.text;
        if (badge.title) tag.title = badge.title;
        row.append(tag);
      }
      row.append(detail);
      row.draggable = !entry.mounted;
      row.title = entry.mounted ? `/data/${entry.path} (folder on this computer)` : `${this.location}/${entry.path}`;
      row.addEventListener("click", (event) => {
        this.element.focus({ preventScroll: true });
        if (event.ctrlKey || event.metaKey || event.shiftKey) {
          this.select(entry.path, event.shiftKey ? "range" : "toggle");
          return;
        }
        this.select(entry.path);
        if (entry.dir) this.toggle(entry.path);
        else this.actions.open(entry.path, false, true);
      });
      row.addEventListener("dblclick", () => { if (!entry.dir) this.actions.open(entry.path, true); });
      row.addEventListener("contextmenu", (event) => {
        event.preventDefault();
        if (this.selection.size > 1 && this.selection.has(entry.path)) {
          this.showManyMenu(event, [...this.selection].map((p) => this.entries.get(p)).filter((e): e is Entry => !!e));
          return;
        }
        this.select(entry.path);
        this.showMenu(event, entry);
      });
      item.append(row);
      parent.append(item);
      if (open) {
        const group = document.createElement("ul");
        group.role = "group";
        item.append(group);
        await this.renderLevel(group, entry.path, depth + 1, entries);
      }
    }
  }

  /**
   * Moving by drag and drop: a dragged entry drops onto a folder (into it), onto a file (into its
   * folder) or onto empty space (into the workspace root). Folders open while hovered. Drags
   * from outside the page (files to upload) are left to the page.
   */
  private listenForMoves(): void {
    const tree = this.element;
    tree.addEventListener("dragstart", (event) => {
      const row = (event.target as HTMLElement).closest<HTMLElement>(".row");
      if (!row?.dataset.path || this.renaming) return;
      this.dragging = row.dataset.path;
      event.dataTransfer?.setData(DRAG_TYPE, row.dataset.path);
      event.dataTransfer?.setData("text/plain", `${this.location}/${row.dataset.path}`);
      if (event.dataTransfer) event.dataTransfer.effectAllowed = "move";
      row.classList.add("dragging");
    });
    tree.addEventListener("dragover", (event) => {
      if (!this.dragging || !event.dataTransfer?.types.includes(DRAG_TYPE)) return;
      event.stopPropagation();
      const target = this.targetOf(event);
      this.showDropTarget(target !== undefined && this.canMove(this.dragging, target) ? target : undefined);
      if (this.dropTarget === undefined) {
        event.dataTransfer.dropEffect = "none";
        return;
      }
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
    });
    tree.addEventListener("dragleave", (event) => {
      if (!this.dragging || tree.contains(event.relatedTarget as Node)) return;
      this.showDropTarget(undefined);
    });
    tree.addEventListener("drop", (event) => {
      if (!this.dragging || !event.dataTransfer?.types.includes(DRAG_TYPE)) return;
      event.preventDefault();
      event.stopPropagation();
      const [from, to] = [this.dragging, this.dropTarget];
      this.endDrag();
      if (to !== undefined) void this.move(from, to);
    });
    // The dragged row may be re-rendered away (a folder opening) before its dragend.
    document.addEventListener("dragend", () => this.endDrag());
  }

  /** The folder a drag over `event` would drop into ("" for the root), or undefined. */
  private targetOf(event: DragEvent): string | undefined {
    const row = (event.target as HTMLElement).closest<HTMLElement>(".row");
    if (!row) return "";
    const path = row.dataset.path!;
    const entry = this.entries.get(path);
    if (!entry) return undefined;
    if (entry.dir) {
      if (path !== this.dropTarget) {
        clearTimeout(this.expandTimer);
        if (!this.expanded.has(path)) this.expandTimer = setTimeout(() => this.toggle(path, true), 700);
      }
      return path;
    }
    return parentOf(path);
  }

  private canMove(from: string, dir: string): boolean {
    return parentOf(from) !== dir && dir !== from && !dir.startsWith(`${from}/`);
  }

  private showDropTarget(target: string | undefined): void {
    if (target !== this.dropTarget) clearTimeout(this.expandTimer);
    this.dropTarget = target;
    this.element.classList.toggle("drop-root", target === "");
    for (const row of this.element.querySelectorAll<HTMLElement>(".row")) {
      const path = row.dataset.path!;
      row.classList.toggle("drop-target", !!target && (path === target || path.startsWith(`${target}/`)));
    }
  }

  private endDrag(): void {
    clearTimeout(this.expandTimer);
    this.dragging = undefined;
    this.showDropTarget(undefined);
    for (const row of this.element.querySelectorAll(".row.dragging")) row.classList.remove("dragging");
  }

  /**
   * Moves `from` into the folder `dir` ("" is the root). A name that is taken asks: replace it,
   * keep both (the moved one renamed), or cancel. Moves into or out of a folder mounted from
   * this computer are refused (a different file system): the workspace's rename says why.
   */
  async move(from: string, dir: string): Promise<void> {
    if (!this.canMove(from, dir)) {
      if (dir === from || dir.startsWith(`${from}/`)) this.actions.error("A folder cannot move into itself");
      return;
    }
    const name = from.split("/").pop()!;
    let to = dir ? `${dir}/${name}` : name;
    try {
      if (await this.workspace.exists(to)) {
        const answer = await askChoice(`${this.location}/${to} already exists.`, [
          { label: "Replace it", value: "replace", danger: true },
          { label: "Keep both", value: "both" },
        ]);
        if (!answer) return;
        if (answer === "replace") {
          await this.workspace.remove(to);
          this.actions.deleted(to);
        } else to = await this.workspace.unique(dir, name);
      }
      await this.workspace.rename(from, to);
      this.actions.renamed(from, to);
      if (dir) this.expand(dir);
      this.selected = to;
    } catch (error) {
      this.actions.error(error instanceof Error ? error.message : String(error));
    }
    await this.refresh();
    this.element.focus({ preventScroll: true });
  }

  private toggle(path: string, open = !this.expanded.has(path)): void {
    if (open) this.expanded.add(path);
    else this.expanded.delete(path);
    void this.refresh();
  }

  private visibleRows(): HTMLElement[] {
    return [...this.element.querySelectorAll<HTMLElement>(".row")];
  }

  private keydown(event: KeyboardEvent): void {
    if (this.renaming || event.target !== this.element) return;
    const rows = this.visibleRows();
    const index = rows.findIndex((row) => row.dataset.path === this.selected);
    const entry = this.selected ? this.entries.get(this.selected) : undefined;
    const handled = () => event.preventDefault();
    switch (event.key) {
      case "ArrowDown":
        handled();
        this.select(rows[Math.min(rows.length - 1, index + 1)]?.dataset.path);
        break;
      case "ArrowUp":
        handled();
        this.select(rows[Math.max(0, index - 1)]?.dataset.path);
        break;
      case "ArrowRight":
        handled();
        if (entry?.dir && !this.expanded.has(entry.path)) this.toggle(entry.path, true);
        else if (entry?.dir) this.select(rows[index + 1]?.dataset.path);
        break;
      case "ArrowLeft":
        handled();
        if (entry?.dir && this.expanded.has(entry.path)) this.toggle(entry.path, false);
        else if (entry && parentOf(entry.path)) this.select(parentOf(entry.path));
        break;
      case "Enter":
        handled();
        if (entry?.dir) this.toggle(entry.path);
        else if (entry) this.actions.open(entry.path);
        break;
      case "F2":
        handled();
        if (entry) this.rename(entry.path);
        break;
      case "Delete":
      case "Backspace":
        if (event.key === "Backspace" && !event.metaKey) break;
        handled();
        if (entry) void this.delete(entry);
        break;
    }
  }

  /** The context menu of a multi-selection: the page's actions on them, and copying their paths. */
  private showManyMenu(event: MouseEvent, entries: Entry[]): void {
    const items: MenuItem[] = [
      ...(this.options.menuMany?.(entries) ?? []),
      [`Copy ${entries.length} paths`, "", () => void navigator.clipboard?.writeText(entries.map((e) => `${this.location}/${e.path}`).join("\n"))],
    ];
    this.menu.replaceChildren(...items.map(([label, key, run], i) => {
      const item = document.createElement("button");
      item.type = "button";
      if (i < items.length - 1) item.className = startsSomething(label) ? "recognised starts" : "recognised";
      const text = document.createElement("span");
      text.textContent = label;
      const shortcut = document.createElement("kbd");
      shortcut.textContent = key;
      item.append(text, shortcut);
      item.addEventListener("click", () => {
        this.menu.hidden = true;
        run();
      });
      return item;
    }));
    this.placeMenu(event);
  }

  private placeMenu(event: MouseEvent): void {
    this.menu.hidden = false;
    const { innerWidth, innerHeight } = window;
    const box = this.menu.getBoundingClientRect();
    this.menu.style.left = `${Math.min(event.clientX, innerWidth - box.width - 4)}px`;
    this.menu.style.top = `${Math.min(event.clientY, innerHeight - box.height - 4)}px`;
  }

  private showMenu(event: MouseEvent, entry: Entry | undefined): void {
    const items: [string, string, () => void][] = [
      ["New file", "", () => void this.create("file")],
      ...(this.options.notebooks === false ? [] : [["New notebook", "", () => void this.create("notebook")] as [string, string, () => void]]),
      ["New folder", "", () => void this.create("folder")],
    ];
    if (entry) {
      if (!entry.dir) {
        items.unshift(["Open", "Enter", () => this.actions.open(entry.path)], ["Edit as text", "", () => this.actions.open(entry.path, true)]);
        items.push(["Download", "", () => void this.download(entry)]);
      }
      items.push(["Open terminal here", "", () => this.actions.terminalHere(entry.dir ? entry.path : parentOf(entry.path))]);
      items.push(["Copy path", "", () => void navigator.clipboard?.writeText(`${this.location}/${entry.path}`)]);
      if (!entry.mounted) {
        items.push(["Rename", "F2", () => this.rename(entry.path)]);
        // Last, red, after a separator (showMenu).
        items.push([this.options.remove?.(entry) ? "Delete…" : "Delete", "Del", () => void this.delete(entry)]);
      }
    }
    const extra = uniqueLabels(entry ? this.options.menu?.(entry) ?? [] : []);
    const separator = document.createElement("hr");
    this.menu.replaceChildren(...extra.map(([label, key, run]) => {
      const item = document.createElement("button");
      item.type = "button";
      item.className = startsSomething(label) ? "recognised starts" : "recognised";
      const text = document.createElement("span");
      text.textContent = label;
      const shortcut = document.createElement("kbd");
      shortcut.textContent = key;
      item.append(text, shortcut);
      item.addEventListener("click", () => {
        this.menu.hidden = true;
        run();
      });
      return item;
    }), ...(extra.length ? [separator] : []), ...items.flatMap(([label, key, run]) => {
      const item = document.createElement("button");
      item.type = "button";
      const danger = label.startsWith("Delete");
      if (danger) item.className = "danger";
      const text = document.createElement("span");
      text.textContent = label;
      const shortcut = document.createElement("kbd");
      shortcut.textContent = key;
      item.append(text, shortcut);
      item.addEventListener("click", () => {
        this.menu.hidden = true;
        run();
      });
      return danger ? [document.createElement("hr"), item] : [item];
    }));
    this.placeMenu(event);
  }

  private async download(entry: Entry): Promise<void> {
    if (document.body.classList.contains("no-download")) return this.actions.error("Downloads are off on this server (its policy).");
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([(await this.workspace.read(entry.path)).slice()]));
    link.download = entry.name;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10_000);
  }

  /** Creates an untitled file, notebook or folder in the selected folder and starts naming it. */
  async create(kind: "file" | "notebook" | "folder"): Promise<void> {
    const dir = this.currentDir();
    try {
      const path = await this.workspace.unique(dir, { file: "untitled.txt", notebook: "untitled.ipynb", folder: "new_folder" }[kind]);
      if (kind === "folder") await this.workspace.mkdir(path);
      else await this.workspace.write(path, new TextEncoder().encode(kind === "notebook" ? EMPTY_NOTEBOOK : ""));
      if (dir) this.expand(dir);
      this.selected = path;
      await this.refresh();
      this.rename(path, true);
    } catch (error) {
      this.actions.error(error instanceof Error ? error.message : String(error));
    }
  }

  /** Edits a name in place: Enter keeps it, Escape cancels. */
  rename(path: string, isNew = false): void {
    const row = this.element.querySelector<HTMLElement>(`.row[data-path="${CSS.escape(path)}"]`);
    const entry = this.entries.get(path);
    if (!row || !entry || entry.mounted) return;
    this.renaming = { path, isNew };
    const label = row.querySelector<HTMLElement>(".name")!;
    const input = document.createElement("input");
    input.className = "rename";
    input.value = entry.name;
    input.spellcheck = false;
    label.replaceWith(input);
    row.classList.add("editing");
    input.focus();
    const dot = entry.dir ? -1 : entry.name.indexOf(".");
    input.setSelectionRange(0, dot > 0 ? dot : entry.name.length);
    let done = false;
    const finish = async (commit: boolean) => {
      if (done) return;
      done = true;
      const name = input.value.trim();
      this.renaming = undefined;
      let target = path;
      if (commit && name && name !== entry.name) {
        if (name.includes("/") || name === "." || name === "..") {
          this.actions.error("Names cannot contain /");
        } else {
          target = parentOf(path) ? `${parentOf(path)}/${name}` : name;
          try {
            await this.workspace.rename(path, target);
            this.actions.renamed(path, target);
          } catch (error) {
            target = path;
            this.actions.error(error instanceof Error ? error.message : String(error));
          }
        }
      }
      this.selected = target;
      await this.refresh();
      this.element.focus({ preventScroll: true });
      if (isNew && !entry.dir) this.actions.open(target, true);
    };
    input.addEventListener("keydown", (event) => {
      event.stopPropagation();
      // Keep Enter from also reaching the editor that opens next.
      if (event.key === "Enter" || event.key === "Escape") event.preventDefault();
      if (event.key === "Enter") void finish(true);
      else if (event.key === "Escape") void finish(false);
    });
    input.addEventListener("blur", () => void finish(true));
    input.addEventListener("click", (event) => event.stopPropagation());
  }

  private async delete(entry: Entry): Promise<void> {
    if (entry.mounted) return;
    const own = this.options.remove?.(entry);
    if (own) return own();
    if (!await ask(`Delete /data/${entry.path}${entry.dir ? " and everything in it" : ""}?`, { confirm: "Delete", danger: true })) {
      this.element.focus({ preventScroll: true });
      return;
    }
    const rows = this.visibleRows();
    const index = rows.findIndex((row) => row.dataset.path === entry.path);
    try {
      await this.workspace.remove(entry.path);
      this.actions.deleted(entry.path);
      this.selected = rows[index + 1]?.dataset.path ?? rows[index - 1]?.dataset.path;
    } catch (error) {
      this.actions.error(error instanceof Error ? error.message : String(error));
    }
    await this.refresh();
    this.element.focus({ preventScroll: true });
  }
}
