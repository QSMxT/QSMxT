/**
 * The Dataset tab's header views that show only while open, each with a ✕: File (one of the
 * dataset's files, its metadata or one image over another) and TUI (a TUI of the dataset's own).
 * Overview | Data | Pipeline stay; these come after them.
 */
import { el } from "../../../app/dom.ts";
import type { RunView } from "./view.ts";
import "../../datasettab.css";

export type ExtraKind = "file" | "tui";
export const EXTRA_KINDS: readonly ExtraKind[] = ["file", "tui"];

/** What an extra view shows: its tab's label, its element, and what its ✕ does. */
export interface ExtraView {
  label: string;
  tooltip?: string;
  element: HTMLElement;
  /** Unsaved edits (a dot on its tab). */
  dirty?: boolean;
  shown?(): void;
  focus?(): void;
  /** Its ✕: closes it (asking first where something would be lost). */
  close(): void | Promise<void>;
  /** It is gone from this tab (replaced or closed); a view the page keeps elsewhere has none. */
  dispose?(): void;
  /** Whether it may be replaced by another (unsaved edits asked about). */
  confirmClose?(): boolean | Promise<boolean>;
}

export function isExtra(tab: string | undefined): tab is ExtraKind {
  return tab === "file" || tab === "tui";
}

/** Puts `view` in the header as `kind` (or, undefined, takes it away), shown at once unless `show` is false. */
export function setExtra(v: RunView, kind: ExtraKind, view: ExtraView | undefined, show = true): void {
  const old = v.extras.get(kind);
  if (old && old !== view) old.dispose?.();
  if (view) v.extras.set(kind, view);
  else v.extras.delete(kind);
  if (!view) v.panels[kind].replaceChildren();
  renderExtraTabs(v);
  if (view && show) v.showTab(kind);
  else if (!view && v.tab === kind) v.showTab(v.ui.tabBefore ?? "images");
}

/** The extra views' tabs: shown while open, each with its label and ✕. */
export function renderExtraTabs(v: RunView): void {
  for (const kind of EXTRA_KINDS) {
    let b = v.tabs.querySelector<HTMLButtonElement>(`.run-tab[data-tab="${kind}"]`);
    const x = v.extras.get(kind);
    if (!b) {
      b = el("button", "run-tab run-tab-extra");
      b.type = "button";
      b.role = "tab";
      b.dataset.tab = kind;
      b.addEventListener("click", (event) => {
        if ((event.target as HTMLElement).closest(".run-tab-close")) return;
        v.showTab(kind);
      });
      // A middle click closes it, as a tab.
      b.addEventListener("auxclick", (event) => { if (event.button === 1) void v.extras.get(kind)?.close(); });
      v.tabs.append(b);
    }
    b.hidden = !x;
    if (!x) continue;
    const close = el("span", "run-tab-close", "✕");
    close.role = "button";
    close.title = kind === "tui" ? "Close the TUI (it stops)" : "Close";
    close.addEventListener("click", (event) => {
      event.stopPropagation();
      void x.close();
    });
    b.title = x.tooltip ?? x.label;
    b.replaceChildren(el("span", "run-tab-label", `${x.dirty ? "● " : ""}${x.label}`), close);
  }
}

/** Shows extra view `kind` in its panel. */
export function showExtra(v: RunView, kind: ExtraKind): void {
  const x = v.extras.get(kind);
  if (!x) return;
  const panel = v.panels[kind];
  if (panel.firstElementChild !== x.element) panel.replaceChildren(x.element);
  requestAnimationFrame(() => {
    x.shown?.();
    x.focus?.();
  });
}
