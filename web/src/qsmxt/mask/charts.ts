/**
 * The Mask preview's two small charts, drawn from what QSMxT reports: the histogram of the
 * image a section thresholds, with the threshold as a line that can be dragged, and how much of
 * each slice the mask covers, which moves the viewer to a slice when clicked.
 */
import type { Histogram } from "./server.ts";

const COLORS = { bar: "#5b6b86", line: "#ff6b6b", otsu: "#f5c46b", axis: "#9aa1ad", fill: "#9d6bff", compare: "#4fd1e8" };

function setup(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const ratio = window.devicePixelRatio || 1;
  const { width, height } = canvas.getBoundingClientRect();
  canvas.width = Math.max(1, Math.round(width * ratio));
  canvas.height = Math.max(1, Math.round(height * ratio));
  const ctx = canvas.getContext("2d")!;
  ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
  ctx.clearRect(0, 0, width, height);
  return ctx;
}

/** Number shown compactly: 0.118, 42.5, 1.2e+4. */
export function short(x: number): string {
  if (!Number.isFinite(x)) return "–";
  const a = Math.abs(x);
  return a !== 0 && (a < 0.001 || a >= 1e5) ? x.toExponential(2) : String(+x.toPrecision(3));
}

export class HistogramChart {
  readonly element = document.createElement("div");
  private readonly canvas = document.createElement("canvas");
  private readonly caption = document.createElement("div");
  private histogram: Histogram | undefined;
  private threshold: number | null = null;
  private dragging = false;

  /** `drag(value, done)`: the threshold dragged to `value` (an intensity). */
  constructor(private readonly drag: (value: number, done: boolean) => void) {
    this.element.className = "mask-histogram";
    this.caption.className = "mask-caption";
    this.canvas.title = "Histogram of the image the shown section thresholds (log counts). Drag to set the threshold.";
    this.element.append(this.canvas, this.caption);
    const at = (event: PointerEvent) => {
      const h = this.histogram;
      if (!h) return undefined;
      const { left, width } = this.canvas.getBoundingClientRect();
      const f = Math.min(1, Math.max(0, (event.clientX - left) / width));
      return h.low + f * (h.high - h.low);
    };
    this.canvas.addEventListener("pointerdown", (event) => {
      const v = at(event);
      if (v === undefined) return;
      this.dragging = true;
      this.canvas.setPointerCapture(event.pointerId);
      this.threshold = v;
      this.draw();
      this.drag(v, false);
    });
    this.canvas.addEventListener("pointermove", (event) => {
      if (!this.dragging) return;
      const v = at(event);
      if (v === undefined) return;
      this.threshold = v;
      this.draw();
      this.drag(v, false);
    });
    const end = (event: PointerEvent) => {
      if (!this.dragging) return;
      this.dragging = false;
      const v = at(event);
      if (v !== undefined) this.drag(v, true);
    };
    this.canvas.addEventListener("pointerup", end);
    this.canvas.addEventListener("pointercancel", end);
  }

  set(histogram: Histogram | undefined, threshold: number | null, what: string): void {
    this.histogram = histogram ?? this.histogram;
    if (!this.dragging) this.threshold = threshold;
    const h = this.histogram;
    this.caption.textContent = h
      ? `${what}: ${short(h.min)} to ${short(h.max)} · Otsu ${short(h.otsu)}${this.threshold !== null ? ` · threshold ${short(this.threshold)}` : ""}`
      : what;
    this.draw();
  }

  draw(): void {
    const h = this.histogram;
    const ctx = setup(this.canvas);
    if (!h) return;
    const { width, height } = this.canvas.getBoundingClientRect();
    const logs = h.counts.map((c) => Math.log1p(c));
    const top = Math.max(...logs, 1);
    const w = width / logs.length;
    ctx.fillStyle = COLORS.bar;
    logs.forEach((v, i) => {
      const bar = (v / top) * (height - 4);
      ctx.fillRect(i * w, height - bar, Math.max(1, w - 0.3), bar);
    });
    const x = (value: number) => ((value - h.low) / (h.high - h.low || 1)) * width;
    ctx.fillStyle = COLORS.otsu;
    ctx.fillRect(x(h.otsu) - 0.5, 0, 1, height);
    if (this.threshold !== null) {
      const tx = x(this.threshold);
      ctx.fillStyle = "rgba(255, 107, 107, 0.12)";
      ctx.fillRect(tx, 0, width - tx, height);
      ctx.fillStyle = COLORS.line;
      ctx.fillRect(tx - 1, 0, 2, height);
    }
  }
}

export class CoverageChart {
  readonly element = document.createElement("div");
  private readonly canvas = document.createElement("canvas");
  private slices: number[] = [];
  private compare: number[] | undefined;
  private perSlice = 1;
  private current: number | undefined;

  /** `pick(z)`: the slice clicked. */
  constructor(pick: (z: number) => void) {
    this.element.className = "mask-coverage";
    this.canvas.title = "Fraction of each slice (along the third axis) in the mask. Click to go to a slice.";
    this.element.append(this.canvas);
    this.canvas.addEventListener("click", (event) => {
      if (!this.slices.length) return;
      const { left, width } = this.canvas.getBoundingClientRect();
      pick(Math.min(this.slices.length - 1, Math.max(0, Math.floor(((event.clientX - left) / width) * this.slices.length))));
    });
  }

  set(slices: number[], perSlice: number, compare?: number[]): void {
    this.slices = slices;
    this.perSlice = perSlice || 1;
    this.compare = compare;
    this.draw();
  }

  mark(z: number | undefined): void {
    this.current = z;
    this.draw();
  }

  draw(): void {
    const ctx = setup(this.canvas);
    const n = this.slices.length;
    if (!n) return;
    const { width, height } = this.canvas.getBoundingClientRect();
    const peak = Math.max(...this.slices, ...(this.compare ?? []), 1) / this.perSlice;
    const path = (values: number[], color: string, fill: boolean) => {
      ctx.beginPath();
      values.forEach((v, i) => {
        const x = ((i + 0.5) / n) * width;
        const y = height - (v / this.perSlice / peak) * (height - 3);
        if (i) ctx.lineTo(x, y);
        else ctx.moveTo(x, y);
      });
      if (fill) {
        ctx.lineTo(width, height);
        ctx.lineTo(0, height);
        ctx.fillStyle = `${color}55`;
        ctx.fill();
      } else {
        ctx.strokeStyle = color;
        ctx.lineWidth = 1.5;
        ctx.stroke();
      }
    };
    path(this.slices, COLORS.fill, true);
    if (this.compare && this.compare.length === n) path(this.compare, COLORS.compare, false);
    if (this.current !== undefined) {
      ctx.fillStyle = COLORS.axis;
      ctx.fillRect(((this.current + 0.5) / n) * width - 0.5, 0, 1, height);
    }
  }
}
