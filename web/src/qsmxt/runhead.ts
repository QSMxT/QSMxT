/**
 * The run view's small menus (Download, a run's or a reconstruction's actions): in-page popovers,
 * in the page's style; and a run's name as people read it.
 */
import { startsSomething } from "../app/ui.ts";
import { el } from "../app/dom.ts";


/** A run's name as people read it: `sub-1 · MEGRE`. */
export const runLabel = (run: string) => run.replace(/_/g, " · ");

/** Closes `pop` on a click outside it or Escape; `closed` runs after. */
export function dismissible(pop: HTMLElement, anchor: HTMLElement, closed: () => void): () => void {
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
export function place(pop: HTMLElement, anchor: HTMLElement, alignRight = false): void {
  document.body.append(pop);
  const box = anchor.getBoundingClientRect();
  const width = pop.offsetWidth;
  const height = pop.offsetHeight;
  const left = alignRight ? box.right - width : box.left;
  pop.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
  // Under the anchor, else above it when it would leave the window.
  const below = box.bottom + 4;
  pop.style.top = `${Math.max(8, below + height > innerHeight - 8 && box.top - height - 4 > 8 ? box.top - height - 4 : Math.min(below, innerHeight - height - 8))}px`;
}

/**
 * A menu at a point (a right-click's cursor), in the viewport's coordinates (fixed, in the
 * page's body, not inside a scrolled or transformed panel): to the right of and below it, flipped
 * to the left or above where it would leave the window, and kept inside it.
 */
export function placeAt(pop: HTMLElement, x: number, y: number): void {
  if (pop.parentElement !== document.body) document.body.append(pop);
  pop.style.position = "fixed";
  const width = pop.offsetWidth;
  const height = pop.offsetHeight;
  const left = x + width > innerWidth - 4 ? x - width : x;
  const top = y + height > innerHeight - 4 ? y - height : y;
  pop.style.left = `${Math.max(4, Math.min(left, innerWidth - width - 4))}px`;
  pop.style.top = `${Math.max(4, Math.min(top, innerHeight - height - 4))}px`;
}

/** A menu opened from another's item: to its right, level with it (else to its left), in the window. */
function placeBeside(pop: HTMLElement, box: DOMRect): void {
  if (pop.parentElement !== document.body) document.body.append(pop);
  pop.style.position = "fixed";
  const width = pop.offsetWidth;
  const height = pop.offsetHeight;
  const left = box.right + width > innerWidth - 4 ? box.left - width : box.right;
  pop.style.left = `${Math.max(4, Math.min(left, innerWidth - width - 4))}px`;
  pop.style.top = `${Math.max(4, Math.min(box.top, innerHeight - height - 4))}px`;
}

/**
 * One entry of a menu: an action (`[label, run]`, with an optional title, and `disabled`), or a
 * section's header (`[label, null]`).
 */
/** `danger`: removes something (red, after a separator). */
export type MenuEntry = [string, (() => void) | null, { title?: string; disabled?: boolean; danger?: boolean }?];

/**
 * A small menu of actions under `anchor` (or, a right-click's, at its cursor `at`): actions that
 * start something in the accent colour, no repeats.
 */
/**
 * The menu item clicked last, for a menu its action opens (Copy to dataset…'s datasets): that menu
 * opens beside the item, where the pointer is, not at the first menu's anchor. Kept a moment, for
 * an action that asks something first.
 */
let followUp: { box: DOMRect; until: number } | undefined;

/** The element the last menu was opened on: where focus goes back to after what its item opened (a modal). */
let lastAnchor: HTMLElement | undefined;
export const menuAnchor = () => (lastAnchor?.isConnected ? lastAnchor : undefined);

export function popupMenu(anchor: HTMLElement, items: MenuEntry[], at?: { clientX: number; clientY: number }): void {
  document.querySelector(".layout-popup")?.remove();
  lastAnchor = anchor;
  const from = !at && followUp && performance.now() < followUp.until ? followUp.box : undefined;
  followUp = undefined;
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
    // Why it cannot run, under it, where there is no hover to show the title (phone.css).
    if (opts?.disabled && opts.title) item.append(el("small", "menu-why", opts.title));
    item.addEventListener("click", () => {
      followUp = { box: item.getBoundingClientRect(), until: performance.now() + 2000 };
      close();
      run();
    });
    menu.append(item);
  }
  if (at) placeAt(menu, at.clientX, at.clientY);
  else if (from) placeBeside(menu, from);
  else place(menu, anchor, true);
  close = dismissible(menu, anchor, () => {});
  menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
}

/** The entries without a repeated action (headers kept). */
function dedupe(items: MenuEntry[]): MenuEntry[] {
  const seen = new Set<string>();
  return items.filter(([label, run]) => run === null || (!seen.has(label) && !!seen.add(label)));
}


