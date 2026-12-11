/**
 * Column widths a person sets in the page's data tables (the runs table, Processing): a handle on
 * each header's right edge, dragged (or moved with ← →, Shift for bigger steps) to resize, and
 * double-clicked (or Enter) to fit the column to its contents. Widths are remembered per table in
 * this browser. Until a column is resized the table sizes itself; after, every column has a width
 * of its own (those never set: as they were), and text too long for its cell is cut with "…".
 */
import { el } from "../app/dom.ts";

/** No column narrower than this, in pixels. */
export const MIN_WIDTH = 36;
const MAX_WIDTH = 1200;
/** The checkbox column's width (style.css, .dataset-tick-cell), for a table not laid out yet. */
const UNNAMED = 22;
const PREFIX = "qsmxt-column-widths-";

export type Widths = Record<string, number>;

/** A width as kept: whole pixels, at least the minimum. */
export function clampWidth(w: number): number {
  return Math.round(Math.min(MAX_WIDTH, Math.max(MIN_WIDTH, w)));
}

/** Widths as read back from storage: anything not a sensible width is dropped. */
export function parseWidths(text: string | null): Widths {
  try {
    const raw = JSON.parse(text ?? "{}") as unknown;
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return {};
    const out: Widths = {};
    for (const [k, v] of Object.entries(raw)) if (typeof v === "number" && Number.isFinite(v) && v > 0) out[k] = clampWidth(v);
    return out;
  } catch {
    return {};
  }
}

export function loadWidths(table: string): Widths {
  try {
    return parseWidths(localStorage.getItem(PREFIX + table));
  } catch {
    return {};
  }
}

function saveWidths(table: string, w: Widths): void {
  try {
    if (Object.keys(w).length) localStorage.setItem(PREFIX + table, JSON.stringify(w));
    else localStorage.removeItem(PREFIX + table);
  } catch {}
}

/** Whether table `table` has widths set by hand (Columns ▾ then offers to reset them). */
export function hasWidths(table: string): boolean {
  return Object.keys(loadWidths(table)).length > 0;
}

export function resetWidths(table: string): void {
  saveWidths(table, {});
}

/** The width a column's contents need: its widest cell (header included), with the cells' padding. */
function fitWidth(table: HTMLTableElement, th: HTMLTableCellElement): number {
  const index = th.cellIndex;
  const range = document.createRange();
  const need = (cell: HTMLTableCellElement) => {
    const handle = cell.querySelector(":scope > .col-resize");
    if (!cell.firstChild || cell.firstChild === handle) return 0;
    range.setStartBefore(cell.firstChild);
    if (handle) range.setEndBefore(handle);
    else range.setEndAfter(cell.lastChild!);
    const s = getComputedStyle(cell);
    return range.getBoundingClientRect().width + parseFloat(s.paddingLeft) + parseFloat(s.paddingRight) + 2;
  };
  let w = need(th);
  for (const row of table.tBodies[0]?.rows ?? []) {
    // A row with joined cells (a multi-orientation group's) does not line up with the columns.
    if ([...row.cells].some((c) => c.colSpan > 1)) continue;
    const cell = row.cells[index];
    if (cell) w = Math.max(w, need(cell));
  }
  return clampWidth(w);
}

/**
 * Makes `table`'s columns resizable: its first header row's cells with `data-col` (their names)
 * get handles; widths are kept under `name`. Call again whenever the table is made.
 */
export function resizableColumns(table: HTMLTableElement, name: string): void {
  const heads = [...(table.tHead?.rows[0]?.cells ?? [])] as HTMLTableCellElement[];
  const named = heads.filter((th) => th.dataset.col);
  let widths = loadWidths(name);
  // Every column's width now: one set by hand, else as the table laid it out (once it shows).
  const apply = () => {
    if (!Object.keys(widths).length) {
      table.classList.remove("sized");
      table.style.width = "";
      for (const th of heads) th.style.width = "";
      return;
    }
    const missing = named.some((th) => widths[th.dataset.col!] === undefined);
    let natural = new Map<HTMLTableCellElement, number>();
    if (missing) {
      table.classList.remove("sized");
      table.style.width = "";
      for (const th of heads) th.style.width = "";
      // Hidden (another tab shown): laid out when it shows.
      if (!table.offsetWidth) return void whenShown();
      natural = new Map(heads.map((th) => [th, th.getBoundingClientRect().width]));
    }
    let total = 0;
    for (const th of heads) {
      // A column without a name (the checkboxes') keeps its own width from the style sheet.
      if (!th.dataset.col) {
        total += natural.get(th) ?? (th.offsetWidth || UNNAMED);
        continue;
      }
      const w = th.dataset.col && widths[th.dataset.col] !== undefined ? widths[th.dataset.col] : natural.get(th) ?? (th.offsetWidth || UNNAMED);
      th.style.width = `${w}px`;
      total += w;
    }
    table.style.width = `${total}px`;
    table.classList.add("sized");
  };
  let watching: ResizeObserver | undefined;
  const whenShown = () => {
    if (watching) return;
    watching = new ResizeObserver(() => {
      if (!table.isConnected) return void watching?.disconnect();
      if (!table.offsetWidth) return;
      watching?.disconnect();
      watching = undefined;
      apply();
    });
    watching.observe(table);
  };
  // Every column given its width as it is now (the first resize: from then on each has its own).
  const freeze = () => {
    for (const th of named) widths[th.dataset.col!] ??= clampWidth(th.getBoundingClientRect().width);
  };
  const set = (th: HTMLTableCellElement, w: number, handle: HTMLElement) => {
    freeze();
    widths[th.dataset.col!] = clampWidth(w);
    handle.setAttribute("aria-valuenow", String(widths[th.dataset.col!]));
    apply();
  };
  const save = () => {
    // Kept with any other columns' widths stored before (a column hidden now keeps its width).
    saveWidths(name, { ...loadWidths(name), ...widths });
  };
  for (const th of named) {
    const col = th.dataset.col!;
    th.querySelector(":scope > .col-resize")?.remove();
    const handle = el("span", "col-resize");
    handle.tabIndex = 0;
    handle.role = "separator";
    handle.setAttribute("aria-orientation", "vertical");
    handle.setAttribute("aria-label", `Resize the ${col} column`);
    handle.setAttribute("aria-valuemin", String(MIN_WIDTH));
    handle.setAttribute("aria-valuenow", String(Math.round(widths[col] ?? th.getBoundingClientRect().width)));
    handle.title = "Drag to resize · double-click to fit the contents · ← → with the handle focused";
    // Never a click on the header (that sorts).
    for (const type of ["click", "dblclick"] as const) handle.addEventListener(type, (e) => e.stopPropagation());
    handle.addEventListener("dblclick", () => {
      set(th, fitWidth(table, th), handle);
      save();
    });
    handle.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      e.preventDefault();
      const x0 = e.clientX;
      const w0 = th.getBoundingClientRect().width;
      handle.setPointerCapture(e.pointerId);
      handle.classList.add("dragging");
      const move = (ev: PointerEvent) => set(th, w0 + ev.clientX - x0, handle);
      const up = () => {
        handle.classList.remove("dragging");
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", up);
        handle.removeEventListener("pointercancel", up);
        save();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
      handle.addEventListener("pointercancel", up);
    });
    handle.addEventListener("keydown", (e) => {
      const step = e.shiftKey ? 50 : 10;
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") set(th, th.getBoundingClientRect().width + (e.key === "ArrowLeft" ? -step : step), handle);
      else if (e.key === "Enter" || e.key === " ") set(th, fitWidth(table, th), handle);
      else return;
      e.preventDefault();
      e.stopPropagation();
      save();
    });
    th.append(handle);
  }
  widths = Object.fromEntries(named.filter((th) => widths[th.dataset.col!] !== undefined).map((th) => [th.dataset.col!, widths[th.dataset.col!]]));
  apply();
}
