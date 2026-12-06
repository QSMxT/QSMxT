/**
 * Brings `element` into view inside `box` (a panel that scrolls; by default its nearest ancestor
 * that scrolls) alone: unlike `scrollIntoView`, never the document or the panels around it.
 */
export function revealIn(box: HTMLElement | null | undefined, element: HTMLElement | null | undefined): void {
  if (!element) return;
  let b = box ?? undefined;
  if (!b || !scrolls(b)) {
    for (let p = element.parentElement; p && p !== document.body; p = p.parentElement) {
      if (scrolls(p)) {
        b = p;
        break;
      }
    }
  }
  if (!b || !scrolls(b)) return;
  const r = b.getBoundingClientRect();
  const e = element.getBoundingClientRect();
  if (e.top < r.top) b.scrollTop -= r.top - e.top;
  else if (e.bottom > r.bottom) b.scrollTop += Math.min(e.bottom - r.bottom, e.top - r.top);
}

function scrolls(el: HTMLElement): boolean {
  const y = getComputedStyle(el).overflowY;
  return (y === "auto" || y === "scroll") && el.scrollHeight > el.clientHeight;
}
