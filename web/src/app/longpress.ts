/**
 * A long press on a touch screen opens what a right-click opens: the page's menus listen for
 * `contextmenu`, which iOS never sends for a touch and Android sends only for some elements. A
 * finger held still for LONG_MS sends one at its place; the browser's own (Android's) and the click
 * the lifted finger makes are then dropped, so the menu opens once and nothing under it is tapped.
 */
const LONG_MS = 500;
const SLOP_PX = 10;

export function longPressMenus(): void {
  let timer = 0;
  let start: { x: number; y: number } | undefined;
  /** This touch opened a menu (ours or the browser's): its click and any other contextmenu go. */
  let opened = false;
  /** Our own contextmenu is being sent now (not to be dropped). */
  let sending = false;
  const cancel = () => {
    clearTimeout(timer);
    start = undefined;
  };
  window.addEventListener("pointerdown", (event) => {
    cancel();
    opened = false;
    if (event.pointerType !== "touch" || !event.isPrimary) return;
    const target = event.target as Element | null;
    // Text fields, terminals and NiiVue keep their own long press (select, paste, a held crosshair).
    if (!target || target.closest("input, textarea, select, [contenteditable], .xterm, .cm-editor, .niivue-canvas")) return;
    start = { x: event.clientX, y: event.clientY };
    timer = window.setTimeout(() => {
      if (!start || !target.isConnected) return;
      opened = true;
      sending = true;
      try {
        target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true, clientX: start.x, clientY: start.y, button: 2, buttons: 2 }));
      } finally {
        sending = false;
      }
      start = undefined;
      navigator.vibrate?.(8);
    }, LONG_MS);
  }, true);
  window.addEventListener("pointermove", (event) => {
    if (start && Math.hypot(event.clientX - start.x, event.clientY - start.y) > SLOP_PX) cancel();
  }, true);
  window.addEventListener("pointerup", () => { clearTimeout(timer); start = undefined; }, true);
  window.addEventListener("pointercancel", cancel, true);
  window.addEventListener("contextmenu", (event) => {
    if (sending) return;
    if (opened) {
      // Ours went first: the browser's own is a second one.
      event.preventDefault();
      event.stopImmediatePropagation();
    } else if (start) {
      // The browser's went first (Android): it is the one, ours is not sent.
      cancel();
      opened = true;
    }
  }, true);
  window.addEventListener("click", (event) => {
    if (!opened) return;
    opened = false;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);
}
