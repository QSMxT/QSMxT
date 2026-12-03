/**
 * The run view's small menus (Download, a run's or a reconstruction's actions): in-page popovers,
 * in the page's style; and a run's name as people read it.
 */
import { startsSomething } from "../app/ui.ts";
import { el } from "../app/dom.ts";


/** A run's name as people read it: `sub-1 · MEGRE`. */
export const runLabel = (run: string) => run.replace(/_/g, " · ");

/** Closes `pop` on a click outside it or Escape; `closed` runs after. */
function dismissible(pop: HTMLElement, anchor: HTMLElement, closed: () => void): () => void {
  const outside = (event: Event) => {
    if (!pop.contains(event.target as Node) && !anchor.contains(event.target as Node)) close();
  };
  const escape = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      close();
      anchor.focus();
    }
  };
  const close = () => {
    pop.remove();
    document.removeEventListener("pointerdown", outside, true);
    document.removeEventListener("keydown", escape, true);
    closed();
  };
  setTimeout(() => {
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape, true);
  }, 0);
  return close;
}

/** Places `pop` under `anchor`, inside the window. */
function place(pop: HTMLElement, anchor: HTMLElement, alignRight = false): void {
  document.body.append(pop);
  const box = anchor.getBoundingClientRect();
  const width = pop.offsetWidth;
  const left = alignRight ? box.right - width : box.left;
  pop.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
  pop.style.top = `${box.bottom + 4}px`;
}

/**
 * One entry of a menu: an action (`[label, run]`, with an optional title, and `disabled`), or a
 * section's header (`[label, null]`).
 */
/** `danger`: removes something (red, after a separator). */
export type MenuEntry = [string, (() => void) | null, { title?: string; disabled?: boolean; danger?: boolean }?];

/** A small menu of actions under `anchor`: actions that start something in the accent colour, no repeats. */
export function popupMenu(anchor: HTMLElement, items: MenuEntry[]): void {
  document.querySelector(".layout-popup")?.remove();
  const menu = el("div", "context-menu layout-popup");
  menu.role = "menu";
  let close = () => {};
  for (const [label, run, opts] of dedupe(items)) {
    if (run === null) {
      menu.append(el("div", "menu-header", label));
      continue;
    }
    if (opts?.danger && !menu.querySelector("button.danger")) menu.append(el("hr"));
    const item = el("button", opts?.danger ? "danger" : startsSomething(label) ? "starts" : "", label);
    item.type = "button";
    item.role = "menuitem";
    if (opts?.title) item.title = opts.title;
    if (opts?.disabled) item.disabled = true;
    item.addEventListener("click", () => {
      close();
      run();
    });
    menu.append(item);
  }
  place(menu, anchor, true);
  close = dismissible(menu, anchor, () => {});
  menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
}

/** The entries without a repeated action (headers kept). */
function dedupe(items: MenuEntry[]): MenuEntry[] {
  const seen = new Set<string>();
  return items.filter(([label, run]) => run === null || (!seen.has(label) && !!seen.add(label)));
}


