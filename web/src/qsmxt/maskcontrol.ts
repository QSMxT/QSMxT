/**
 * The control for a mask drawn over an image: a switch to show or hide it and its opacity, in the
 * page's style. Each place that shows masks keeps its own setting for the session (localStorage,
 * where allowed), so it holds while outputs change under it.
 */
function el<K extends keyof HTMLElementTagNameMap>(tag: K, className = "", text = ""): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text) element.textContent = text;
  return element;
}

export interface MaskLook {
  visible: boolean;
  /** 0 to 1. */
  opacity: number;
}

export class MaskControl {
  readonly element = el("span", "mask-control");
  private readonly box = el("input");
  private readonly slider = el("input");
  private readonly value = el("span", "mask-control-value");
  private look: MaskLook;

  /** `key`: where the setting is kept for the session; `changed`: apply it to the overlay. */
  constructor(private readonly key: string, fallback: MaskLook, private readonly changed: (look: MaskLook) => void) {
    this.look = { ...fallback, ...this.load() };
    const label = el("label", "mask-control-toggle");
    this.box.type = "checkbox";
    this.box.checked = this.look.visible;
    this.box.setAttribute("aria-label", "Show the mask");
    label.title = "Show or hide the mask";
    label.append(this.box, el("span", "mask-control-switch"), el("span", "", "Mask"));
    this.slider.type = "range";
    this.slider.min = "0";
    this.slider.max = "100";
    this.slider.step = "5";
    this.slider.value = String(Math.round(this.look.opacity * 100));
    this.slider.className = "mask-control-slider";
    this.slider.title = "Mask opacity";
    this.slider.setAttribute("aria-label", "Mask opacity");
    this.box.addEventListener("change", () => this.set({ visible: this.box.checked }));
    this.slider.addEventListener("input", () => this.set({ opacity: Number(this.slider.value) / 100, visible: true }));
    this.element.append(label, this.slider, this.value);
    this.render();
  }

  get current(): MaskLook {
    return { ...this.look };
  }

  /** The opacity the overlay should have now (0 when hidden). */
  get opacity(): number {
    return this.look.visible ? this.look.opacity : 0;
  }

  private set(change: Partial<MaskLook>): void {
    this.look = { ...this.look, ...change };
    this.box.checked = this.look.visible;
    this.render();
    try {
      localStorage.setItem(this.key, JSON.stringify(this.look));
    } catch {
      // Not kept: it holds for this tab only.
    }
    this.changed(this.current);
  }

  private render(): void {
    this.value.textContent = `${Math.round(this.look.opacity * 100)}%`;
    this.slider.disabled = !this.look.visible;
    this.element.classList.toggle("off", !this.look.visible);
  }

  private load(): Partial<MaskLook> {
    try {
      const saved = JSON.parse(localStorage.getItem(this.key) ?? "null") as Partial<MaskLook> | null;
      if (!saved) return {};
      return {
        ...(typeof saved.visible === "boolean" ? { visible: saved.visible } : {}),
        ...(typeof saved.opacity === "number" && saved.opacity >= 0 && saved.opacity <= 1 ? { opacity: saved.opacity } : {}),
      };
    } catch {
      return {};
    }
  }
}
