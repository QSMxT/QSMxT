/**
 * The docking layout of qsmxt.html (dockview): every content area is a panel with a tab, and
 * panels can be dragged between groups, split off to any edge of a group, resized, maximised,
 * and closed. The layout is kept in localStorage.
 *
 * main.ts makes the page's one Dock, `dock`, and hands it to the modules that open panels (it is
 * also `window.qsmxt.dock`, for the console and for tests). Opening a panel, e.g. a masking tool:
 *
 *   const handle = dock.open({
 *     id: "mask",                       // reopening the same id replaces the content in place
 *     title: "Masking",
 *     element: myRoot,                  // or render: () => HTMLElement, or view: View
 *     view: { element: myRoot, shown() {…}, dispose() {…} },  // optional hooks (see View)
 *     position: { referencePanel: "terminal", direction: "right" },  // optional
 *   });
 *   handle.close(); handle.setTitle("…"); handle.setDirty(true); handle.pin();
 *
 * Preview tabs (as in VS Code): `open({ …, preview: true })` opens a tab with an italic title that
 * the next preview opened in the same group replaces (one preview tab per group). It becomes a
 * normal tab with `dock.pin(id)` (or `handle.pin()`), on a double-click on its tab, when the user
 * clicks another tab, or when it is opened again without `preview`. A file page pins its preview
 * when the file is edited. Opening an id that is open already never turns it back into a preview.
 * `dock.rename(from, to, title)` gives an open panel a new id and title and keeps its content
 * (a file moved or renamed).
 *
 * Without a position a panel goes to the group files open in (the most recently active group
 * that is not the terminal's own), or a new group above the terminal when there is none.
 * `view.shown()` runs whenever the panel becomes visible or changes size (a NiiVue view calls
 * `nv.resizeListener()` there); `view.dispose()` runs when the panel is closed, not when it is
 * moved. `dock.activeViewer()` is the NiiVue instance of the active (or last active) viewer.
 */
import { createDockview, themeDark, type ContextMenuItem, type DockviewApi, type DockviewGroupPanel, type GroupPanelPartInitParameters, type IContentRenderer, type IDockviewPanel, type IHeaderActionsRenderer, type IGroupHeaderProps, type ITabRenderer, type IWatermarkRenderer, type SerializedDockview, type TabPartInitParameters } from "dockview";
import { shownPaths } from "../app/paths.ts";
import "dockview/dist/styles/dockview.css";
import type { View } from "../app/viewers.ts";

type Direction = "left" | "right" | "above" | "below" | "within";

export interface PanelSpec {
  /** Unique; opening an id that is open already replaces its content and keeps its place. */
  id: string;
  title: string;
  /** The tab's tooltip. */
  tooltip?: string;
  /** The content: an element, a function making one, or a View (element plus hooks). */
  element?: HTMLElement;
  render?: () => HTMLElement;
  view?: View;
  /** Where a new panel goes; `within` adds it as a tab of that panel's (or group's) group. */
  position?: { referencePanel?: string; referenceGroup?: string; direction?: Direction };
  /** With a `within` position: the tab's place in that group (0 = first). */
  index?: number;
  /** False: the tab has no close button and the panel's menus offer no Close (the terminal). */
  closable?: boolean;
  /** Asked before the user closes the panel; false keeps it open (unsaved changes). */
  confirmClose?: () => boolean | Promise<boolean>;
  /** After the panel is closed (its view is disposed already). */
  onClose?: () => void;
  /** Kept in the saved layout (the page re-creates its content on load). */
  persistent?: boolean;
  /** False: open without taking focus from the active panel. */
  activate?: boolean;
  /** A preview tab: italic, and replaced by the next preview opened in its group. */
  preview?: boolean;
  /** For a preview: whether the next preview may replace it now (a running job may not). */
  replaceable?: () => boolean;
  /** Belongs with the terminals (a terminal, a job, the welcome): files do not open in its group. */
  withTerminal?: boolean;
}

export interface PanelHandle {
  readonly id: string;
  close(): void;
  setTitle(title: string): void;
  setDirty(dirty: boolean): void;
  focus(): void;
  /** Makes a preview tab a normal one. */
  pin(): void;
}

interface Entry {
  spec: PanelSpec;
  view: View;
  dirty: boolean;
  preview: boolean;
  /** The tab renderers of the panel (its header tab and its overflow-list tab). */
  tabs: Set<() => void>;
}

const STORAGE_KEY = "qsmxt-layout-v1";
const TERMINAL = "terminal";

function storage(): Storage | undefined {
  try {
    return localStorage;
  } catch {
    return undefined;
  }
}

/** The dock: panels in groups, in a grid of splits. */
export class Dock {
  readonly api: DockviewApi;
  private readonly entries = new Map<string, Entry>();
  /** Panels being moved or rebuilt, whose removal is not a close. */
  private quiet = false;
  /** The group files open in: the last active group that held something but the terminal. */
  private contentGroup: string | undefined;
  private lastViewer: string | undefined;
  /** The "+" on every group's header: a new terminal in that group. */
  newTerminal: ((groupId: string) => void) | undefined;
  private readonly activeListeners = new Set<(id: string | undefined) => void>();
  private saveTimer: ReturnType<typeof setTimeout> | undefined;
  /** One panel at a time (a phone): the active panel's group is kept maximised. */
  private single = false;
  private readonly changeListeners = new Set<() => void>();

  constructor(root: HTMLElement) {
    root.classList.add("dock");
    this.api = createDockview(root, {
      theme: { ...themeDark, className: "dockview-theme-dark dockview-theme-qsmxt" },
      defaultRenderer: "always",
      disableFloatingGroups: true,
      createComponent: ({ id }) => this.content(id),
      createTabComponent: ({ id }) => this.tab(id),
      createWatermarkComponent: () => watermark(),
      createRightHeaderActionComponent: (group) => this.headerActions(group),
      getTabContextMenuItems: ({ panel }) => this.contextMenu(panel),
    });
    this.api.onDidActiveGroupChange((group) => {
      if (group && this.isContentGroup(group)) this.contentGroup = group.id;
    });
    this.api.onDidActivePanelChange(({ panel }) => {
      if (panel && this.entries.get(panel.id)?.view.niivue) this.lastViewer = panel.id;
      for (const listener of this.activeListeners) listener(panel?.id);
      this.keepSingle();
      this.changed();
    });
    this.api.onDidRemovePanel((panel) => this.removed(panel.id));
    this.api.onDidAddPanel(() => {
      queueMicrotask(() => this.keepSingle());
      this.changed();
    });
    this.api.onDidLayoutChange(() => this.saveSoon());
    // Maximised: Esc (outside the terminals and editors, whose Esc is their own) and a double-click
    // on the tab strip restore it; a double-click there also maximises.
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !this.api.hasMaximizedGroup()) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest(".xterm, input, textarea, select, .cm-editor, [contenteditable]")) return;
      this.api.exitMaximizedGroup();
    });
    root.addEventListener("dblclick", (event) => {
      const target = event.target as HTMLElement;
      if (!target.closest(".dv-tabs-and-actions-container") || target.closest("button, .dock-actions")) return;
      const group = this.api.groups.find((g) => g.element.contains(target));
      if (!group) return;
      if (group.api.isMaximized()) group.api.exitMaximized();
      else if (group.panels.length && this.api.groups.length > 1) group.api.maximize();
    });
  }

  /** Closes the groups left empty when their last panel closed (unless it is the only one). */
  private dropEmptyGroups(): void {
    if (this.quiet) return;
    for (const group of [...this.api.groups]) {
      if (!group.panels.length && this.api.groups.length > 1) {
        if (group.api.isMaximized()) group.api.exitMaximized();
        this.api.removeGroup(group);
      }
    }
  }

  /** Opens (or replaces the content of) a panel. */
  open(spec: PanelSpec): PanelHandle {
    const view: View = spec.view ?? { element: spec.element ?? spec.render?.() ?? document.createElement("div") };
    const existing = this.entries.get(spec.id);
    const panel = this.api.getPanel(spec.id);
    if (existing && panel) {
      if (existing.view !== view) existing.view.dispose?.();
      existing.spec = spec;
      existing.view = view;
      existing.dirty = false;
      existing.preview &&= !!spec.preview;
      (panel.view.content as ContentRenderer).show(view);
      panel.api.setTitle(spec.title);
      for (const update of existing.tabs) update();
      if (spec.activate !== false) panel.api.setActive();
      return this.handle(spec.id);
    }
    this.entries.set(spec.id, { spec, view, dirty: false, preview: !!spec.preview, tabs: existing?.tabs ?? new Set() });
    const replaced = spec.preview ? this.previewIn(spec.position ? this.groupAt(spec.position) : this.api.activeGroup ?? this.contentTarget()) : undefined;
    if (replaced) {
      // In the old preview's place: added after it, then the old one closes.
      const old = this.api.getPanel(replaced)!;
      this.add({ ...spec, position: { referenceGroup: old.group.id, direction: "within" } }, old.group.panels.indexOf(old) + 1);
      this.close(replaced);
    } else this.add(spec, spec.index);
    return this.handle(spec.id);
  }

  /** Makes the preview tab `id` a normal tab. */
  pin(id: string): void {
    const entry = this.entries.get(id);
    if (!entry?.preview) return;
    entry.preview = false;
    for (const update of entry.tabs) update();
  }

  isPreview(id: string): boolean {
    return !!this.entries.get(id)?.preview && this.has(id);
  }

  /** Gives the open panel `from` the id `to` (and a new title), keeping its content and place. */
  rename(from: string, to: string, title?: string, tooltip?: string): void {
    const entry = this.entries.get(from);
    const panel = this.api.getPanel(from);
    if (!entry || !panel || from === to || this.has(to)) return;
    const group = panel.group;
    const index = group.panels.indexOf(panel);
    const visible = panel.api.isVisible;
    const active = this.api.activePanel === panel;
    this.entries.delete(from);
    entry.spec = { ...entry.spec, id: to, title: title ?? entry.spec.title, tooltip: tooltip ?? entry.spec.tooltip };
    this.entries.set(to, entry);
    if (this.lastViewer === from) this.lastViewer = to;
    this.quiet = true;
    try {
      this.api.addPanel({
        id: to, component: "content", tabComponent: "tab", title: entry.spec.title,
        position: { referenceGroup: group, direction: "within", index }, inactive: !visible,
      });
      this.api.removePanel(panel);
    } finally {
      this.quiet = false;
    }
    if (active) this.api.getPanel(to)?.api.setActive();
  }

  /** The group a position names. */
  private groupAt(p: NonNullable<PanelSpec["position"]>): DockviewGroupPanel | undefined {
    if (p.direction && p.direction !== "within") return undefined;
    if (p.referencePanel) return this.api.getPanel(p.referencePanel)?.group;
    return p.referenceGroup ? this.api.groups.find((g) => g.id === p.referenceGroup) : undefined;
  }

  /** The preview tab in `group`. */
  private previewIn(group: DockviewGroupPanel | undefined): string | undefined {
    return group?.panels.find((panel) => {
      const entry = this.entries.get(panel.id);
      return entry?.preview && (entry.spec.replaceable?.() ?? true);
    })?.id;
  }

  /** Knows `spec` without opening it: a persistent panel, before `restore` lays it out. */
  define(spec: PanelSpec): void {
    const view: View = spec.view ?? { element: spec.element ?? spec.render?.() ?? document.createElement("div") };
    this.entries.set(spec.id, { spec, view, dirty: false, preview: false, tabs: this.entries.get(spec.id)?.tabs ?? new Set() });
  }

  /** Opens a panel that `define` made known (or that was closed), where it goes by default. */
  reopen(id: string): void {
    const entry = this.entries.get(id);
    if (!entry) return;
    if (this.has(id)) return this.focus(id);
    this.add({ ...entry.spec, position: undefined });
    this.focus(id);
  }

  /**
   * Opens a `define`d panel as a tab of the active group (where the button that asked is, e.g.
   * the Welcome tab's), as a new tab opens; focused where it is when it is open already.
   */
  reopenHere(id: string): void {
    const entry = this.entries.get(id);
    if (!entry) return;
    if (this.has(id)) return this.focus(id);
    const active = this.api.activeGroup;
    this.add({ ...entry.spec, position: active ? { referenceGroup: active.id, direction: "within" } : undefined });
    this.focus(id);
  }

  /**
   * Opens a `define`d panel as a tab of the main area (the group files open in), full size and
   * focused: moved there when it is open in a split of its own (the terminal below), added there
   * when it is closed.
   */
  reopenAsTab(id: string): void {
    const entry = this.entries.get(id);
    if (!entry) return;
    const target = this.contentTarget();
    const panel = this.api.getPanel(id);
    if (!panel) this.add({ ...entry.spec, position: target ? { referenceGroup: target.id, direction: "within" } : undefined });
    else if (target && panel.group !== target) panel.api.moveTo({ group: target, position: "center" });
    this.focus(id);
  }

  has(id: string): boolean {
    return !!this.api.getPanel(id);
  }

  /** Whether there is a group files open in (one that is not the terminal's). */
  hasContentGroup(): boolean {
    return !!this.contentTarget();
  }

  /** Shows the panel and gives it the keyboard. */
  focus(id: string): void {
    const panel = this.api.getPanel(id);
    if (!panel) return;
    panel.api.setActive();
    this.entries.get(id)?.view.focus?.();
  }

  /** Where a main view (a run's) opens: the group files open in, else where the user is. */
  mainPosition(): PanelSpec["position"] {
    const g = this.contentTarget();
    return g ? { referenceGroup: g.id, direction: "within" } : undefined;
  }

  /**
   * A run's log (`log`, its job's tab) below its view (`view`): where it is already in another
   * group (the terminals' and jobs' group, below the main area, as other logs), it stays; in the
   * view's own group, it is split off below it (70/30). A dock too short for two keeps them as tabs.
   */
  logBelow(log: string, view: string): void {
    const logPanel = this.api.getPanel(log);
    const viewPanel = this.api.getPanel(view);
    if (!logPanel || !viewPanel || logPanel.group !== viewPanel.group || this.api.height < 500) return;
    const total = viewPanel.group.api.height;
    logPanel.api.moveTo({ group: viewPanel.group, position: "bottom" });
    const moved = this.api.getPanel(log);
    if (moved && moved.group !== viewPanel.group) moved.group.api.setSize({ height: Math.round(total * 0.3) });
    viewPanel.api.setActive();
  }

  /** Closes the panel (without asking). */
  close(id: string): void {
    const panel = this.api.getPanel(id);
    if (panel) panel.api.close();
  }

  handle(id: string): PanelHandle {
    return {
      id,
      close: () => this.close(id),
      setTitle: (title) => {
        const entry = this.entries.get(id);
        if (entry) entry.spec.title = title;
        this.api.getPanel(id)?.api.setTitle(title);
        this.changed();
      },
      setDirty: (dirty) => {
        const entry = this.entries.get(id);
        if (!entry || entry.dirty === dirty) return;
        entry.dirty = dirty;
        for (const update of entry.tabs) update();
      },
      focus: () => this.focus(id),
      pin: () => this.pin(id),
    };
  }

  get activeId(): string | undefined {
    return this.api.activePanel?.id;
  }

  /** The View in the panel `id`. */
  viewOf(id: string): View | undefined {
    return this.entries.get(id)?.view;
  }

  /** The NiiVue of the active viewer panel, or of the last one that was active. */
  activeViewer(): View["niivue"] {
    const active = this.activeId && this.entries.get(this.activeId)?.view.niivue;
    if (active) return active;
    return this.lastViewer && this.has(this.lastViewer) ? this.entries.get(this.lastViewer)?.view.niivue : undefined;
  }

  /** Calls `listener` with the id of each panel that becomes active. */
  onActive(listener: (id: string | undefined) => void): () => void {
    this.activeListeners.add(listener);
    return () => this.activeListeners.delete(listener);
  }

  /** Every open panel's id, in the order they were opened. */
  ids(): string[] {
    return [...this.entries.keys()].filter((id) => this.has(id));
  }

  /** The open panels, for a list of them (the phone's panel switcher), in the order they were opened. */
  panels(): { id: string; title: string; active: boolean; closable: boolean; dirty: boolean }[] {
    return this.ids().map((id) => {
      const entry = this.entries.get(id)!;
      return { id, title: this.api.getPanel(id)?.title || entry.spec.title, active: this.activeId === id, closable: entry.spec.closable !== false, dirty: entry.dirty };
    });
  }

  /** Calls `listener` when a panel opens, closes, becomes active or changes its title. */
  onChange(listener: () => void): () => void {
    this.changeListeners.add(listener);
    return () => this.changeListeners.delete(listener);
  }

  private changed(): void {
    for (const listener of this.changeListeners) listener();
  }

  /** Closes the panel as its tab's × does: asking first when it has unsaved changes or runs something. */
  requestClose(id: string): Promise<void> {
    return this.userClose(id);
  }

  /**
   * One panel at a time (a phone): the active panel's group stays maximised, so it fills the dock;
   * the layout itself (its splits) is kept, and comes back when this is turned off.
   */
  setSingle(on: boolean): void {
    this.single = on;
    if (on) this.keepSingle();
    else if (this.api.hasMaximizedGroup()) this.api.exitMaximizedGroup();
  }

  private keepSingle(): void {
    const group = this.api.activePanel?.group;
    if (!this.single || !group || this.api.groups.length < 2 || group.api.isMaximized()) return;
    group.api.maximize();
  }

  /** Lays the persistent panels out as saved (or `fallback` lays them out), at page load. */
  restore(fallback: () => void): void {
    const saved = this.load();
    if (saved) {
      try {
        this.quiet = true;
        this.api.fromJSON(saved);
        this.quiet = false;
        if (this.api.hasMaximizedGroup()) this.api.exitMaximizedGroup();
        if (this.ids().length) {
          // A layout saved before empty groups were left out: they go now.
          this.dropEmptyGroups();
          return;
        }
      } catch (error) {
        console.warn("The saved layout could not be restored", error);
      } finally {
        this.quiet = false;
      }
      this.api.clear();
    }
    fallback();
  }

  /** Puts every open panel back in the default arrangement, and forgets the saved layout. */
  reset(): void {
    const open = this.ids();
    this.quiet = true;
    try {
      this.api.clear();
    } finally {
      this.quiet = false;
    }
    this.contentGroup = undefined;
    // The terminal with the job logs and shells below; everything else (runs, files) above it.
    const below = (id: string) => id === TERMINAL || !!this.entries.get(id)?.spec.withTerminal && /^(job|shell):/.test(id);
    const terminal = open.includes(TERMINAL) ? [TERMINAL] : [];
    const logs = open.filter((id) => id !== TERMINAL && below(id));
    const main = open.filter((id) => !below(id));
    for (const id of terminal) {
      const entry = this.entries.get(id);
      if (entry) this.add({ ...entry.spec, position: undefined, activate: true });
    }
    for (const id of logs) {
      const entry = this.entries.get(id);
      if (!entry) continue;
      this.add({ ...entry.spec, position: terminal.length ? { referencePanel: TERMINAL, direction: "within" } : undefined, activate: false });
    }
    let first: string | undefined;
    for (const id of main) {
      const entry = this.entries.get(id);
      if (!entry) continue;
      const anchor = first ?? (terminal.length ? TERMINAL : logs[0]);
      const position: PanelSpec["position"] = first ? { referencePanel: first, direction: "within" } : anchor ? { referencePanel: anchor, direction: "above" } : undefined;
      this.add({ ...entry.spec, position, activate: true });
      if (!first) {
        first = id;
        const g = this.api.getPanel(id)?.group;
        if (g && anchor && this.api.height) g.api.setSize({ height: Math.round(this.api.height * 0.7) });
      }
    }
    storage()?.removeItem(STORAGE_KEY);
    this.saveSoon();
  }

  // Internals.

  private add(spec: PanelSpec, index?: number): void {
    const found = spec.position ? this.position(spec.position) : this.defaultPosition(spec.id);
    const position = found && index !== undefined ? { ...found, index } : found;
    const above = !spec.position && spec.id !== TERMINAL && !this.api.activeGroup && !this.contentTarget();
    this.api.addPanel({
      id: spec.id,
      component: "content",
      tabComponent: "tab",
      title: spec.title,
      inactive: spec.activate === false,
      ...(position ? { position } : {}),
      ...(above && this.api.height ? { initialHeight: Math.round(this.api.height * 0.48) } : {}),
    });
  }

  private position(p: NonNullable<PanelSpec["position"]>) {
    if (p.referencePanel && this.has(p.referencePanel)) return { referencePanel: p.referencePanel, direction: p.direction ?? "within" };
    if (p.referenceGroup && this.api.getGroup(p.referenceGroup)) return { referenceGroup: p.referenceGroup, direction: p.direction ?? "within" };
    return undefined;
  }

  private isContentGroup(group: DockviewGroupPanel): boolean {
    return group.panels.length === 0 || group.panels.some((panel) => panel.id !== TERMINAL && !this.entries.get(panel.id)?.spec.withTerminal);
  }

  /** The group a file opens in, if there is one. */
  private contentTarget(): DockviewGroupPanel | undefined {
    const last = this.contentGroup ? this.api.groups.find((g) => g.id === this.contentGroup) : undefined;
    if (last && this.isContentGroup(last)) return last;
    return this.api.groups.find((g) => g.panels.length === 0) ?? this.api.groups.find((g) => this.isContentGroup(g));
  }

  private defaultPosition(id: string) {
    if (id === TERMINAL) {
      const target = this.contentTarget();
      return target ? { referenceGroup: target, direction: "below" as const } : undefined;
    }
    // A new tab goes where the user is: the active group (the Welcome tab's, after one of its
    // buttons), else the group files open in; only with neither is a group split off.
    const active = this.api.activeGroup;
    if (active) return { referenceGroup: active, direction: "within" as const };
    const target = this.contentTarget();
    if (target) return { referenceGroup: target, direction: "within" as const };
    const terminal = this.api.getPanel(TERMINAL);
    return terminal ? { referenceGroup: terminal.group, direction: "above" as const } : undefined;
  }

  private removed(id: string): void {
    if (this.quiet) return;
    // A move between groups removes and re-adds the panel; only a panel that stays gone is closed.
    queueMicrotask(() => {
      if (this.quiet || this.has(id)) return;
      this.dropEmptyGroups();
      this.keepSingle();
      this.changed();
      const entry = this.entries.get(id);
      if (!entry) return;
      entry.view.dispose?.();
      if (!entry.spec.persistent) this.entries.delete(id);
      entry.spec.onClose?.();
    });
  }

  /** Closes the panel, asking first when it has unsaved changes. */
  private async userClose(id: string): Promise<void> {
    const entry = this.entries.get(id);
    if (!entry || entry.spec.closable === false) return;
    if (entry.spec.confirmClose && !await entry.spec.confirmClose()) return;
    this.close(id);
  }

  private content(id: string): IContentRenderer {
    return new ContentRenderer(() => this.entries.get(id)?.view);
  }

  private tab(id: string): ITabRenderer {
    const element = document.createElement("div");
    element.className = "dock-tab";
    const label = document.createElement("span");
    label.className = "dock-tab-label";
    const close = document.createElement("button");
    close.type = "button";
    close.className = "dock-tab-close";
    close.textContent = "×";
    close.title = "Close";
    close.tabIndex = -1;
    close.addEventListener("pointerdown", (event) => event.stopPropagation());
    close.addEventListener("click", (event) => {
      event.stopPropagation();
      void this.userClose(id);
    });
    element.append(label, close);
    element.addEventListener("auxclick", (event) => { if (event.button === 1) void this.userClose(id); });
    // A preview tab stays once the user double-clicks it, or clicks another tab.
    element.addEventListener("dblclick", () => this.pin(id));
    element.addEventListener("pointerdown", (event) => {
      if (event.button !== 0) return;
      const previous = this.api.activePanel?.id;
      if (previous && previous !== id) this.pin(previous);
      const group = this.api.getPanel(id)?.group;
      for (const panel of group?.panels ?? []) if (panel.id !== id) this.pin(panel.id);
    });
    let title = "";
    const update = () => {
      const entry = this.entries.get(id);
      label.textContent = title || entry?.spec.title || id;
      label.classList.toggle("unsaved", !!entry?.dirty);
      label.classList.toggle("preview", !!entry?.preview);
      label.title = entry?.preview ? "Preview: the next file you click replaces it (double-click to keep it)" : "";
      element.title = shownPaths(entry?.spec.tooltip ?? title);
      close.hidden = entry?.spec.closable === false;
    };
    let entryTabs: Set<() => void> | undefined;
    return {
      element,
      init: (params: TabPartInitParameters) => {
        title = params.title;
        params.api.onDidTitleChange((event) => { title = event.title; update(); });
        entryTabs = this.entries.get(id)?.tabs;
        entryTabs?.add(update);
        update();
      },
      dispose: () => { entryTabs?.delete(update); },
    };
  }

  private contextMenu(panel: IDockviewPanel) {
    const closable = this.entries.get(panel.id)?.spec.closable !== false;
    const others = () => panel.group.panels.filter((p) => p.id !== panel.id);
    const items: ContextMenuItem[] = [
      ...(this.isPreview(panel.id) ? [{ label: "Keep open (not a preview)", action: () => this.pin(panel.id) }] : []),
      ...(closable ? [{ label: "Close", action: () => void this.userClose(panel.id) }] : []),
      { label: "Close others in this group", action: () => { for (const p of others()) void this.userClose(p.id); } },
      "separator" as const,
      "maximize" as const,
      { label: "Reset layout", action: () => this.reset() },
    ];
    return items;
  }

  /** Closes a group's panels; a panel that cannot close (the terminal) moves to the next group. */
  private async closeGroup(group: DockviewGroupPanel): Promise<void> {
    for (const panel of [...group.panels]) await this.userClose(panel.id);
    const kept = group.panels;
    const other = this.api.groups.find((g) => g !== group);
    if (!other) return;
    if (kept.every((panel) => this.entries.get(panel.id)?.spec.closable === false)) {
      for (const panel of kept) panel.api.moveTo({ group: other });
    }
    if (!group.panels.length && this.api.getGroup(group.id)) this.api.removeGroup(group);
  }

  private headerActions(group: DockviewGroupPanel): IHeaderActionsRenderer {
    const element = document.createElement("div");
    element.className = "dock-actions";
    // Icon buttons drawn like the file toolbar's.
    const svg = (paths: string) => `<svg viewBox="0 0 24 24" aria-hidden="true">${paths}</svg>`;
    const ICON = {
      add: svg('<path d="M12 5v14M5 12h14"/>'),
      maximise: svg('<path d="M14 4h6v6M10 20H4v-6M20 4l-6 6M4 20l6-6"/>'),
      restore: svg('<path d="M20 10h-6V4M4 14h6v6M14 10l6-6M10 14l-6 6"/>'),
      close: svg('<path d="M6 6l12 12M18 6 6 18"/>'),
    };
    const maximise = document.createElement("button");
    maximise.type = "button";
    maximise.className = "dock-action";
    // While maximised: a plain "Restore" button, and a hint of the other ways back.
    const restore = document.createElement("button");
    restore.type = "button";
    restore.className = "dock-restore";
    restore.textContent = "Restore";
    restore.title = "Show every group again (Esc, or double-click the tab strip)";
    restore.addEventListener("click", () => group.api.exitMaximized());
    const hint = document.createElement("span");
    hint.className = "dock-max-hint";
    hint.textContent = "Maximised · Esc to restore";
    const update = () => {
      const max = group.api.isMaximized();
      maximise.innerHTML = max ? ICON.restore : ICON.maximise;
      maximise.title = max ? "Restore the layout" : "Maximise this group";
      maximise.setAttribute("aria-label", maximise.title);
      // Nothing to maximise: an empty group, or the only one.
      maximise.hidden = max || !group.panels.length || this.api.groups.length < 2;
      restore.hidden = hint.hidden = !max;
    };
    maximise.addEventListener("click", () => {
      if (group.api.isMaximized()) group.api.exitMaximized();
      else group.api.maximize();
      update();
    });
    const close = document.createElement("button");
    close.type = "button";
    close.className = "dock-action";
    close.innerHTML = ICON.close;
    close.title = "Close this group";
    close.setAttribute("aria-label", close.title);
    close.addEventListener("click", () => void this.closeGroup(group));
    const add = document.createElement("button");
    add.type = "button";
    add.className = "dock-action";
    add.innerHTML = ICON.add;
    add.title = "New terminal";
    add.setAttribute("aria-label", add.title);
    add.addEventListener("click", () => this.newTerminal?.(group.id));
    element.append(hint, restore, add, maximise, close);
    const disposers: { dispose(): void }[] = [];
    return {
      element,
      init: (params: IGroupHeaderProps) => {
        disposers.push(params.containerApi.onDidMaximizedGroupChange(() => update()));
        disposers.push(params.containerApi.onDidLayoutChange(() => update()));
        update();
      },
      dispose: () => { for (const d of disposers) d.dispose(); },
    };
  }

  private load(): SerializedDockview | undefined {
    try {
      const text = storage()?.getItem(STORAGE_KEY);
      return text ? JSON.parse(text) as SerializedDockview : undefined;
    } catch {
      return undefined;
    }
  }

  private saveSoon(): void {
    clearTimeout(this.saveTimer);
    this.saveTimer = setTimeout(() => this.save(), 300);
  }

  /**
   * Saves the layout with only the persistent panels in it. The groups that would come back empty
   * are left out (the others take their room), and it is never saved maximised.
   */
  private save(): void {
    if (!this.api.totalPanels) return;
    try {
      const layout = this.api.toJSON();
      const keep = new Set(Object.keys(layout.panels).filter((id) => this.entries.get(id)?.spec.persistent));
      layout.panels = Object.fromEntries(Object.entries(layout.panels).filter(([id]) => keep.has(id)));
      type Node = SerializedDockview["grid"]["root"];
      // Whether `node` keeps anything once pruned.
      const prune = (node: Node): boolean => {
        if (node.type === "leaf") {
          const group = node.data as { views: string[]; activeView?: string };
          group.views = group.views.filter((id) => keep.has(id));
          if (group.activeView && !keep.has(group.activeView)) group.activeView = group.views[0];
          return group.views.length > 0;
        }
        const children = (node.data as Node[]).filter(prune);
        // The children left share the room the removed ones had.
        const total = (node.data as Node[]).reduce((n, c) => n + (c.size ?? 0), 0);
        const left = children.reduce((n, c) => n + (c.size ?? 0), 0);
        if (left > 0 && total > left) for (const c of children) c.size = Math.round((c.size ?? 0) * total / left);
        (node as { data: Node[] }).data = children;
        return children.length > 0;
      };
      delete (layout.grid as { maximizedNode?: unknown }).maximizedNode;
      if (!prune(layout.grid.root)) {
        storage()?.removeItem(STORAGE_KEY);
        return;
      }
      const groups = new Set<string>();
      const collect = (node: Node): void => {
        if (node.type === "leaf") groups.add((node.data as { id: string }).id);
        else for (const c of node.data as Node[]) collect(c);
      };
      collect(layout.grid.root);
      if (layout.activeGroup && !groups.has(layout.activeGroup)) layout.activeGroup = undefined;
      storage()?.setItem(STORAGE_KEY, JSON.stringify(layout));
    } catch {
      // No storage (a private window): the layout is not kept.
    }
  }
}

/** A panel's content: the View's element, re-measured when it is shown or resized. */
class ContentRenderer implements IContentRenderer {
  readonly element = document.createElement("div");
  private view: View | undefined;
  private frame = 0;
  private visible = false;

  constructor(private readonly current: () => View | undefined) {
    this.element.className = "dock-panel";
  }

  init(params: GroupPanelPartInitParameters): void {
    this.visible = params.api.isVisible;
    params.api.onDidVisibilityChange(({ isVisible }) => {
      this.visible = isVisible;
      if (isVisible) this.measure();
    });
    params.api.onDidDimensionsChange(() => this.measure());
    const view = this.current();
    if (view) this.show(view);
  }

  show(view: View): void {
    this.view = view;
    this.element.replaceChildren(view.element);
    this.measure();
  }

  /** `view.shown()` once the layout has settled, while the panel is visible and has a size. */
  private measure(): void {
    cancelAnimationFrame(this.frame);
    this.frame = requestAnimationFrame(() => {
      if (!this.visible || !this.element.offsetWidth || !this.element.offsetHeight) return;
      this.view?.shown?.();
    });
  }

  dispose(): void {
    cancelAnimationFrame(this.frame);
  }
}

function watermark(): IWatermarkRenderer {
  const element = document.createElement("div");
  element.className = "dock-watermark";
  element.textContent = "Open a file from the explorer, or drag a tab here.";
  return { element, init: () => {} };
}
