/**
 * The run view's viewer settings, in a quiet toolbar: the layout (the three planes, or one of
 * them) and the colourbar, kept for the session (localStorage, where allowed) and applied to every
 * viewer the run view shows (its own, and each Compare pane).
 */
import { SLICE_TYPE, type Niivue } from "@niivue/niivue";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

type Layout = "multi" | "axial" | "coronal" | "sagittal";

interface Look {
  layout: Layout;
  colorbar: boolean;
}

const KEY = "qsmxt-viewer-look";
const LAYOUTS: [Layout, string, string][] = [
  ["multi", "3", "The three planes"], ["axial", "A", "Axial"], ["coronal", "C", "Coronal"], ["sagittal", "S", "Sagittal"],
];

export class ViewerLook {
  readonly element = el("span", "viewer-look");
  private look: Look = { layout: "multi", colorbar: false };
  private readonly buttons = new Map<Layout | "colorbar", HTMLButtonElement>();

  /** `changed`: apply the settings to every viewer now shown. */
  constructor(private readonly changed: () => void) {
    try {
      const saved = JSON.parse(localStorage.getItem(KEY) ?? "null") as Partial<Look> | null;
      if (saved && LAYOUTS.some(([l]) => l === saved.layout)) this.look.layout = saved.layout!;
      if (typeof saved?.colorbar === "boolean") this.look.colorbar = saved.colorbar;
    } catch {}
    const group = el("span", "viewer-look-group");
    group.role = "group";
    group.setAttribute("aria-label", "Layout");
    for (const [layout, label, title] of LAYOUTS) {
      const b = el("button", "viewer-look-button", label);
      b.type = "button";
      b.title = title;
      b.addEventListener("click", () => this.set({ layout }));
      group.append(b);
      this.buttons.set(layout, b);
    }
    const bar = el("button", "viewer-look-button wide", "Colourbar");
    bar.type = "button";
    bar.title = "Show or hide the colourbar";
    bar.addEventListener("click", () => this.set({ colorbar: !this.look.colorbar }));
    this.buttons.set("colorbar", bar);
    this.element.append(group, bar);
    this.render();
  }

  /**
   * Several runs side by side: one plane each (the grid's) unless all three were asked for here
   * ("3" pressed while they show).
   */
  allPlanesSideBySide = false;

  private set(change: Partial<Look>): void {
    if (change.layout === "multi") this.allPlanesSideBySide = true;
    this.look = { ...this.look, ...change };
    try {
      localStorage.setItem(KEY, JSON.stringify(this.look));
    } catch {}
    this.render();
    this.changed();
  }

  private render(): void {
    for (const [key, b] of this.buttons) {
      const on = key === "colorbar" ? this.look.colorbar : key === this.look.layout;
      b.classList.toggle("on", on);
      b.setAttribute("aria-pressed", String(on));
    }
  }

  /** Puts the settings on viewer `nv` (attached). */
  apply(nv: Niivue, onePlane?: "axial" | "coronal" | "sagittal"): void {
    const layout = onePlane && this.look.layout === "multi" && !this.allPlanesSideBySide ? onePlane : this.look.layout;
    const type = { multi: SLICE_TYPE.MULTIPLANAR, axial: SLICE_TYPE.AXIAL, coronal: SLICE_TYPE.CORONAL, sagittal: SLICE_TYPE.SAGITTAL }[layout];
    nv.opts.isColorbar = this.look.colorbar;
    nv.setSliceType(type);
  }
}
