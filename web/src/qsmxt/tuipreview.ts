/**
 * The images the TUI's NIfTI → BIDS conversion has in focus (its `tui_preview` events): that
 * scan's echo, magnitude and phase side by side, so a role or echo that looks wrong can be seen
 * before the dataset is written. One view, kept while the TUI moves between images.
 */
import type { View } from "../app/viewers.ts";
import type { Vfs } from "./vfs.ts";
import { layeredView, type LayeredView } from "./volumes.ts";

export interface TuiPreview {
  magnitude?: string | null;
  phase?: string | null;
  label?: string;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export class TuiPreviewView implements View {
  readonly element = el("div", "tui-preview");
  private readonly caption = el("p", "tui-preview-caption");
  private readonly panes: { figure: HTMLElement; title: HTMLElement; view: LayeredView }[] = [];

  constructor(private readonly vfs: Vfs) {
    const grid = el("div", "tui-preview-grid");
    for (const label of ["Magnitude", "Phase"]) {
      const figure = el("figure", "tui-preview-pane");
      const title = el("figcaption", "", label);
      const view = layeredView();
      figure.append(title, view.element);
      grid.append(figure);
      this.panes.push({ figure, title, view });
    }
    this.element.append(this.caption, grid);
  }

  /** Shows the images of `preview` (a pane with none says so). */
  show(preview: TuiPreview): void {
    this.caption.textContent = `${preview.label ?? ""} · as the TUI would write it`;
    for (const [i, path] of [preview.magnitude, preview.phase].entries()) {
      const pane = this.panes[i];
      const name = path?.split("/").pop();
      pane.title.textContent = `${i ? "Phase" : "Magnitude"}: ${name ?? "none in this scan and echo"}`;
      if (!path || !name) {
        pane.view.set([]);
        continue;
      }
      void this.vfs.load(path).then((bytes) => pane.view.set([{ name, bytes, colormap: "gray" }]), () => pane.view.set([]));
    }
  }

  shown(): void {
    for (const p of this.panes) p.view.shown?.();
  }

  dispose(): void {
    for (const p of this.panes) p.view.dispose?.();
  }
}
