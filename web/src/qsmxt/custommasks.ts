/**
 * The masks edited by hand for a dataset's runs ("Save and use" in the Mask preview, which
 * `--use-custom-masks qsmxt-mask` reads): a quiet "Custom masks (N)" button listing them, each
 * with Open and Remove, and Remove all. Removing deletes the file; once none is left, the TUI
 * stops asking for them (`--use-custom-masks=`). Asked in-page first.
 */
import { ask } from "../app/ui.ts";
import { shownPaths } from "../app/paths.ts";
import { customMasks } from "./datamodel.ts";
import { runLabel } from "./runhead.ts";
import type { Vfs } from "./vfs.ts";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export interface CustomMaskHost {
  vfs: Vfs;
  openFile(path: string): void;
  /** Tells the TUI to stop using masks edited by hand; false when it is not running. */
  stopUsing(): boolean;
  note(text: string): void;
  /** After masks were removed (to redraw what shows them). */
  changed?(): void;
}

/** The button (hidden while there are none) for the custom masks of the dataset `bids()` names. */
export class CustomMaskButton {
  readonly element = el("button", "run-head-button custom-masks");

  constructor(private readonly host: CustomMaskHost, private readonly bids: () => string | undefined) {
    this.element.type = "button";
    this.element.title = "The masks edited by hand that QSMxT uses for some runs (--use-custom-masks)";
    this.element.setAttribute("aria-haspopup", "dialog");
    this.element.addEventListener("click", () => this.showList());
    this.render();
  }

  private masks(): Map<string, string> {
    const bids = this.bids();
    return bids ? customMasks(this.host.vfs, bids) : new Map();
  }

  /** How many custom masks the dataset has. */
  get count(): number {
    return this.masks().size;
  }

  render(): void {
    const n = this.masks().size;
    this.element.hidden = n === 0;
    this.element.textContent = `Custom masks (${n}) ▾`;
  }

  private async remove(paths: string[], what: string): Promise<void> {
    if (!(await ask(`Remove ${what}? The file is deleted, and those runs are masked by the recipe again.`, { confirm: "Remove", danger: true }))) return;
    for (const p of paths) {
      try {
        this.host.vfs.remove(p);
      } catch {}
    }
    const left = this.masks().size;
    if (!left) {
      const told = this.host.stopUsing();
      this.host.note(told ? "Removed. No custom masks are left: the TUI stops using them." : "Removed. No custom masks are left (open the TUI's Masking section to stop using them).");
    } else this.host.note(`Removed. ${left} custom mask${left === 1 ? "" : "s"} left.`);
    this.render();
    this.host.changed?.();
  }

  showList(anchor: HTMLElement = this.element): void {
    document.querySelector(".custom-masks-pop")?.remove();
    const masks = this.masks();
    const pop = el("div", "custom-masks-pop run-selector-pop");
    pop.append(el("p", "custom-masks-note", "Masks edited by hand: QSMxT uses them for these runs instead of the mask recipe."));
    const list = el("div", "run-selector-list");
    for (const [run, path] of masks) {
      const row = el("div", "run-selector-item");
      const name = el("span", "custom-masks-run", runLabel(run));
      name.title = shownPaths(path);
      const open = el("button", "run-copy", "Open");
      open.type = "button";
      open.addEventListener("click", () => { pop.remove(); this.host.openFile(path); });
      const remove = el("button", "run-copy", "Remove");
      remove.type = "button";
      remove.addEventListener("click", () => { pop.remove(); void this.remove([path], `the custom mask of ${runLabel(run)}`); });
      row.append(name, open, remove);
      list.append(row);
    }
    const all = el("button", "run-head-button danger", "Remove all custom masks");
    all.type = "button";
    all.addEventListener("click", () => { pop.remove(); void this.remove([...masks.values()], `all ${masks.size} custom masks`); });
    const foot = el("div", "custom-masks-foot");
    foot.append(all);
    pop.append(list, foot);
    document.body.append(pop);
    const box = anchor.getBoundingClientRect();
    pop.style.left = `${Math.max(8, Math.min(box.right - pop.offsetWidth, innerWidth - pop.offsetWidth - 8))}px`;
    pop.style.top = `${box.bottom + 4}px`;
    const outside = (event: Event) => {
      if (!pop.contains(event.target as Node) && event.target !== anchor) {
        pop.remove();
        document.removeEventListener("pointerdown", outside, true);
      }
    };
    setTimeout(() => document.addEventListener("pointerdown", outside, true), 0);
  }
}
