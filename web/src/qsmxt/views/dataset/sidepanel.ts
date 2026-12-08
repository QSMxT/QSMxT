/**
 * The Data tab's side panel (Showing, Steps and outputs): its sash drags to resize it, and the tab
 * on the sash hides it (the viewer takes the room) and shows it again at the width it had, as the
 * file sidebar's (wiring/chrome.ts). Kept per browser. On a phone the panel sits under the images
 * (phone.css): no sash, never hidden.
 */
import { el } from "../../../app/dom.ts";

const KEY = "qsmxt-run-side";
const WIDTH = 300;

/** The sash between the viewer and `side`, in `body` (a grid: the viewer, the sash, the panel). */
export function sidePanelSash(body: HTMLElement, side: HTMLElement): HTMLElement {
  const panel = { width: WIDTH, hidden: false };
  try {
    Object.assign(panel, JSON.parse(localStorage.getItem(KEY) ?? "{}"));
  } catch {
    // No storage: shown, at the default width.
  }
  side.id ||= `run-side-${Math.random().toString(36).slice(2, 8)}`;
  const sash = el("div", "run-side-sash");
  sash.tabIndex = 0;
  sash.setAttribute("role", "separator");
  sash.setAttribute("aria-orientation", "vertical");
  sash.setAttribute("aria-label", "Side panel width (arrows resize, Enter hides or shows it)");
  sash.title = "Drag: resize the side panel · double-click: hide or show it";
  const edgeTab = el("button", "run-side-edge-tab");
  edgeTab.type = "button";
  edgeTab.setAttribute("aria-controls", side.id);
  // A press on the tab is a click, never the start of a drag.
  edgeTab.addEventListener("pointerdown", (e) => e.stopPropagation());
  edgeTab.addEventListener("dblclick", (e) => e.stopPropagation());
  edgeTab.addEventListener("click", (e) => {
    e.stopPropagation();
    toggle();
  });
  sash.append(edgeTab);
  const apply = (save = true) => {
    const room = body.getBoundingClientRect().width || innerWidth;
    panel.width = Math.round(Math.max(200, Math.min(panel.width, Math.max(200, room * 0.6))));
    body.style.setProperty("--run-side-width", `${panel.width}px`);
    body.classList.toggle("side-hidden", panel.hidden);
    sash.setAttribute("aria-valuenow", String(panel.hidden ? 0 : panel.width));
    edgeTab.textContent = panel.hidden ? "‹" : "›";
    edgeTab.title = panel.hidden ? "Show the side panel" : "Hide the side panel";
    edgeTab.setAttribute("aria-label", edgeTab.title);
    edgeTab.setAttribute("aria-expanded", String(!panel.hidden));
    if (!save) return;
    try {
      localStorage.setItem(KEY, JSON.stringify(panel));
    } catch {
      // Not kept.
    }
  };
  const toggle = () => {
    panel.hidden = !panel.hidden;
    apply();
  };
  sash.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    sash.setPointerCapture(e.pointerId);
    const right = body.getBoundingClientRect().right;
    sash.classList.add("dragging");
    const move = (ev: PointerEvent) => {
      // Dragging a hidden panel's edge out shows it again.
      if (panel.hidden && right - ev.clientX > 80) panel.hidden = false;
      if (!panel.hidden) panel.width = right - ev.clientX;
      apply(false);
    };
    const up = () => {
      sash.classList.remove("dragging");
      sash.removeEventListener("pointermove", move);
      apply();
    };
    sash.addEventListener("pointermove", move);
    sash.addEventListener("pointerup", up, { once: true });
    sash.addEventListener("pointercancel", up, { once: true });
  });
  sash.addEventListener("dblclick", toggle);
  sash.addEventListener("keydown", (e) => {
    if (e.target !== sash) return;
    const step = e.shiftKey ? 50 : 10;
    if (e.key === "ArrowLeft") panel.width += step;
    else if (e.key === "ArrowRight") panel.width -= step;
    else if (e.key === "Enter") return toggle();
    else return;
    e.preventDefault();
    panel.hidden = false;
    apply();
  });
  apply(false);
  return sash;
}
