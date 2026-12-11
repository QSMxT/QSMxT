/**
 * The box dragged to select several runs at once: over the Data view's tiles, the runs table's
 * rows or the Processing tab's. One implementation for all three, so they behave alike.
 *
 * The box belongs to the scroll area it started in: it is drawn only inside that area (never over
 * the panels beside it), and the area scrolls when the pointer goes past its edge, the box growing
 * with it. A plain drag selects what the box touches, Shift adds it to the selection, Ctrl (⌘)
 * toggles it; the click that ends a drag is not a click.
 */
import { el } from "../app/dom.ts";

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export type MarqueeMode = "only" | "add" | "toggle";

/** The box between two points. */
export function rectOf(a: { x: number; y: number }, b: { x: number; y: number }): Rect {
  return { left: Math.min(a.x, b.x), top: Math.min(a.y, b.y), right: Math.max(a.x, b.x), bottom: Math.max(a.y, b.y) };
}

/** `r` cut to `bounds` (empty, zero-sized, when they do not meet). */
export function clampRect(r: Rect, bounds: Rect): Rect {
  const left = Math.min(Math.max(r.left, bounds.left), bounds.right);
  const top = Math.min(Math.max(r.top, bounds.top), bounds.bottom);
  return { left, top, right: Math.max(left, Math.min(r.right, bounds.right)), bottom: Math.max(top, Math.min(r.bottom, bounds.bottom)) };
}

/** Whether two boxes meet (only their rows' heights when `rowsOnly`: a table row is as wide as the table). */
export function meets(a: Rect, b: Rect, rowsOnly = false): boolean {
  return a.bottom >= b.top && a.top <= b.bottom && (rowsOnly || (a.right >= b.left && a.left <= b.right));
}

/** The selection a box makes: what it touches alone, added to those selected before, or toggled. */
export function combine(before: readonly string[], boxed: readonly string[], mode: MarqueeMode): string[] {
  if (mode === "only") return [...boxed];
  if (mode === "add") return [...new Set([...before, ...boxed])];
  const inBox = new Set(boxed);
  return [...before.filter((k) => !inBox.has(k)), ...boxed.filter((k) => !before.includes(k))];
}

/** Pixels to scroll this frame along one axis: the further past the edge (or within `zone` of it), the faster. */
export function autoScrollStep(pos: number, lo: number, hi: number, zone = 24, max = 28): number {
  if (pos < lo + zone) return -Math.min(max, Math.ceil((lo + zone - pos) / 3));
  if (pos > hi - zone) return Math.min(max, Math.ceil((pos - (hi - zone)) / 3));
  return 0;
}

export interface MarqueeOptions {
  /** The scroll area the box is drawn in and scrolls (pointer presses in it start a box). */
  scroller: HTMLElement;
  /** Whether a press can start a box (not on a control, a header, …). */
  canStart(e: PointerEvent): boolean;
  /** The things a box selects, each with its key (none: not selectable). */
  items(): Iterable<HTMLElement>;
  key(item: HTMLElement): string | undefined;
  /** Table rows: touched by height alone. */
  rows?: boolean;
  /** Pixels at the area's top the box keeps out of (a sticky header). */
  top?(): number;
  /** Whether a touch can start a box (else only a mouse or pen: a finger scrolls). */
  touch?: boolean;
  /** The selection now (what Shift adds to and Ctrl toggles). */
  selected(): string[];
  /** Sets the selection (each time it changes during a drag). */
  apply(keys: string[]): void;
}

/** Lets a box be dragged in `o.scroller` to select. Returns a function that removes it. */
export function marquee(o: MarqueeOptions): () => void {
  const area = o.scroller;
  type Drag = { id: number; x: number; y: number; mode: MarqueeMode; before: string[]; box?: HTMLElement; last?: string; px: number; py: number; frame?: number };
  let drag: Drag | undefined;
  // Where the area shows its content (inside its borders and scrollbars), in the page's pixels.
  const view = (): Rect => {
    const r = area.getBoundingClientRect();
    const left = r.left + area.clientLeft;
    const top = r.top + area.clientTop;
    return { left, top: top + (o.top?.() ?? 0), right: left + area.clientWidth, bottom: top + area.clientHeight };
  };
  // A point of the page as a point of the area's content (which moves as it scrolls).
  const content = (x: number, y: number) => {
    const r = area.getBoundingClientRect();
    return { x: x - r.left + area.scrollLeft, y: y - r.top + area.scrollTop };
  };
  const draw = () => {
    if (!drag?.box) return;
    const r = area.getBoundingClientRect();
    const now = content(drag.px, drag.py);
    const c = rectOf({ x: drag.x, y: drag.y }, now);
    // The whole box (in the page's pixels now), part of it maybe scrolled out of sight.
    const whole: Rect = { left: c.left + r.left - area.scrollLeft, right: c.right + r.left - area.scrollLeft, top: c.top + r.top - area.scrollTop, bottom: c.bottom + r.top - area.scrollTop };
    const shown = clampRect(whole, view());
    Object.assign(drag.box.style, { left: `${shown.left}px`, top: `${shown.top}px`, width: `${shown.right - shown.left}px`, height: `${shown.bottom - shown.top}px` });
    const boxed: string[] = [];
    for (const item of o.items()) {
      const k = o.key(item);
      if (k !== undefined && meets(item.getBoundingClientRect(), whole, o.rows)) boxed.push(k);
    }
    const next = combine(drag.before, boxed, drag.mode);
    const sig = next.join("\n");
    if (sig !== drag.last) {
      drag.last = sig;
      o.apply(next);
    }
  };
  // Past (or near) an edge: the area scrolls each frame until the pointer comes back or lets go.
  const scroll = () => {
    if (!drag?.box) return;
    drag.frame = undefined;
    const v = view();
    const dx = area.scrollWidth > area.clientWidth ? autoScrollStep(drag.px, v.left, v.right) : 0;
    const dy = area.scrollHeight > area.clientHeight ? autoScrollStep(drag.py, v.top, v.bottom) : 0;
    if (!dx && !dy) return;
    const [sx, sy] = [area.scrollLeft, area.scrollTop];
    area.scrollLeft += dx;
    area.scrollTop += dy;
    if (area.scrollLeft === sx && area.scrollTop === sy) return;
    draw();
    drag.frame = requestAnimationFrame(scroll);
  };
  const end = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id) return;
    const was = drag;
    drag = undefined;
    if (was.frame !== undefined) cancelAnimationFrame(was.frame);
    if (!was.box) return;
    was.box.remove();
    if (area.hasPointerCapture(e.pointerId)) area.releasePointerCapture(e.pointerId);
    // The click that ends the drag (wherever it lands) is not a click on a row, a tile or between them.
    const swallow = (c: Event) => {
      c.stopPropagation();
      c.preventDefault();
    };
    addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => removeEventListener("click", swallow, { capture: true }), 0);
  };
  const down = (e: PointerEvent) => {
    if (e.button !== 0 || drag?.box || (!o.touch && e.pointerType === "touch")) return;
    // A press on the area's own scrollbars scrolls.
    if (e.target === area && (e.offsetX >= area.clientWidth + area.clientLeft || e.offsetY >= area.clientHeight + area.clientTop)) return;
    if (!o.canStart(e)) return;
    const at = content(e.clientX, e.clientY);
    const mode: MarqueeMode = e.ctrlKey || e.metaKey ? "toggle" : e.shiftKey ? "add" : "only";
    drag = { id: e.pointerId, x: at.x, y: at.y, mode, before: [], px: e.clientX, py: e.clientY };
  };
  const move = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id) return;
    if (!(e.buttons & 1)) return end(e);
    drag.px = e.clientX;
    drag.py = e.clientY;
    if (!drag.box) {
      const at = content(e.clientX, e.clientY);
      if (Math.hypot(at.x - drag.x, at.y - drag.y) < 6) return;
      drag.before = o.selected();
      drag.box = el("div", "qc-marquee");
      document.body.append(drag.box);
      area.setPointerCapture(e.pointerId);
      document.getSelection()?.removeAllRanges();
    }
    draw();
    if (drag.frame === undefined) drag.frame = requestAnimationFrame(scroll);
  };
  // Scrolled with the wheel mid-drag: the box follows its content.
  const scrolled = () => { if (drag?.box) draw(); };
  area.addEventListener("pointerdown", down);
  area.addEventListener("pointermove", move);
  area.addEventListener("pointerup", end);
  area.addEventListener("pointercancel", end);
  area.addEventListener("scroll", scrolled, { passive: true });
  return () => {
    drag?.box?.remove();
    drag = undefined;
    area.removeEventListener("pointerdown", down);
    area.removeEventListener("pointermove", move);
    area.removeEventListener("pointerup", end);
    area.removeEventListener("pointercancel", end);
    area.removeEventListener("scroll", scrolled);
  };
}
