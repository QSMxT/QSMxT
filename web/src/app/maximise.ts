/**
 * A viewer's Maximise button: the viewer fills the browser window (in place, in the top layer, so
 * its NiiVue keeps its slice, contrast, crosshair and layout), with Esc or the button again to
 * restore; while maximised, a second button goes true full screen (the Fullscreen API) and back.
 * Every NiiVue view has one (niivueview.ts); a comparison has one for all its panes (compare.ts).
 */

const MAXIMISE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7"/></svg>';
const RESTORE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20 10h-6V4M4 14h6v6M14 10l7-7M10 14l-7 7"/></svg>';
const FULL = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5"/></svg>';
const FULL_EXIT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 4v5H4M20 9h-5V4M15 20v-5h5M4 15h5v5"/></svg>';

/** The maximised targets, the topmost last: Esc restores the topmost alone. */
const open: Maximiser[] = [];

function onKey(event: KeyboardEvent): void {
  if (event.key !== "Escape" || document.fullscreenElement) return;
  const top = open[open.length - 1];
  if (!top) return;
  // Before the page's own Esc (back to every run's tiles, closing a menu).
  event.preventDefault();
  event.stopImmediatePropagation();
  top.restore();
}

export class Maximiser {
  /** The buttons, for the holder to place (a corner of the viewer, a toolbar). */
  readonly element = document.createElement("span");
  private readonly button = document.createElement("button");
  private readonly full = document.createElement("button");
  private maximised = false;

  /** `target`: what fills the window; `resized`: after it changes size (the viewer re-measures). */
  constructor(public target: HTMLElement, private readonly resized?: () => void) {
    this.element.className = "maximise-tools";
    this.button.type = this.full.type = "button";
    this.button.className = "maximise-button";
    this.full.className = "maximise-button maximise-full";
    this.full.hidden = true;
    // A press is a click, never a viewer's drag or a pane's selection.
    for (const b of [this.button, this.full]) {
      b.addEventListener("pointerdown", (e) => e.stopPropagation());
      b.addEventListener("dblclick", (e) => e.stopPropagation());
    }
    this.button.addEventListener("click", (e) => {
      e.stopPropagation();
      this.toggle();
    });
    this.full.addEventListener("click", (e) => {
      e.stopPropagation();
      void this.toggleFullscreen();
    });
    this.element.append(this.button, this.full);
    this.render();
  }

  get on(): boolean {
    return this.maximised;
  }

  toggle(): void {
    if (this.maximised) this.restore();
    else this.maximise();
  }

  maximise(): void {
    if (this.maximised || !this.target.isConnected) return;
    this.maximised = true;
    open.push(this);
    if (open.length === 1) window.addEventListener("keydown", onKey, true);
    document.addEventListener("fullscreenchange", this.fullscreenChanged);
    this.target.classList.add("maximised");
    this.lift();
    this.render();
    this.button.focus({ preventScroll: true });
    this.changed();
  }

  restore(): void {
    if (!this.maximised) return;
    this.maximised = false;
    const at = open.indexOf(this);
    if (at >= 0) open.splice(at, 1);
    if (!open.length) window.removeEventListener("keydown", onKey, true);
    document.removeEventListener("fullscreenchange", this.fullscreenChanged);
    if (document.fullscreenElement === this.target) void document.exitFullscreen().catch(() => undefined);
    this.drop();
    this.target.classList.remove("maximised");
    this.render();
    if (this.button.isConnected) this.button.focus({ preventScroll: true });
    this.changed();
  }

  /** True full screen (from maximised) and back to maximised. */
  async toggleFullscreen(): Promise<void> {
    if (document.fullscreenElement) {
      await document.exitFullscreen().catch(() => undefined);
      return;
    }
    if (!this.target.requestFullscreen) return;
    // Entering full screen closes any open popover: the target leaves the top layer for it first.
    this.drop();
    try {
      await this.target.requestFullscreen();
    } catch {
      this.lift();
    }
  }

  /** Gone (the viewer disposed): restored first, so nothing is left over the page. */
  dispose(): void {
    this.restore();
    this.element.remove();
  }

  private readonly fullscreenChanged = (): void => {
    // Out of full screen (Esc, the button): maximised again, over the page.
    if (this.maximised && document.fullscreenElement !== this.target) this.lift();
    this.render();
    this.changed();
  };

  /** Into the top layer (over everything, whatever its ancestors' overflow or transforms). */
  private lift(): void {
    const t = this.target as HTMLElement & { showPopover?(): void };
    if (!t.showPopover || t.matches(":popover-open")) return;
    t.setAttribute("popover", "manual");
    try {
      t.showPopover();
    } catch {
      t.removeAttribute("popover");
    }
  }

  private drop(): void {
    const t = this.target as HTMLElement & { hidePopover?(): void };
    if (!t.hasAttribute("popover")) return;
    try {
      t.hidePopover?.();
    } catch {}
    t.removeAttribute("popover");
  }

  private changed(): void {
    // Measured again once the new size has been laid out.
    requestAnimationFrame(() => this.resized?.());
  }

  private render(): void {
    const fs = !!document.fullscreenElement && document.fullscreenElement === this.target;
    this.button.innerHTML = this.maximised ? RESTORE : MAXIMISE;
    this.button.title = this.maximised ? "Restore (Esc)" : "Maximise: fill the window";
    this.button.setAttribute("aria-label", this.maximised ? "Restore the viewer" : "Maximise the viewer");
    this.button.setAttribute("aria-pressed", String(this.maximised));
    this.full.hidden = !this.maximised || !document.fullscreenEnabled;
    this.full.innerHTML = fs ? FULL_EXIT : FULL;
    this.full.title = fs ? "Exit full screen (Esc)" : "Full screen";
    this.full.setAttribute("aria-label", fs ? "Exit full screen" : "Full screen");
  }
}
