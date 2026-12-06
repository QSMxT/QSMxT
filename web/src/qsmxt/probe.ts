/**
 * What a NiiVue view's image holds where you look: the value under the crosshair (with its units),
 * and a region of interest's statistics (mean ± SD, median, voxel count). The region is a box or a
 * sphere around the crosshair (it follows it), or the mask drawn over the image; a box or sphere is
 * drawn over the image (green). Statistics are of the bottom layer (the image), in its own units.
 */
import type { Niivue } from "@niivue/niivue";
import type { NiivueSource } from "../app/niivueview.ts";
import { el } from "../app/dom.ts";


export type RoiShape = "off" | "box" | "sphere" | "mask";

/** What the probe needs to know about the image shown. */
export interface ProbeSource {
  /** The units of the image's values ("ppm"), when known. */
  units(): string | undefined;
  /** What the values are ("χ"), when worth saying. */
  quantity(): string | undefined;
  /** The layer drawn as a mask over the image, if any. */
  maskLayer(): number | undefined;
  /** Draws the image's mask over it (for a Mask ROI), if there is one: whether it will. */
  showMask?(): boolean;
}

export interface RoiStats {
  count: number;
  mean: number;
  sd: number;
  median: number;
}

/** A NiiVue volume as far as the probe reads it. */
interface Volume {
  img?: ArrayLike<number>;
  hdr: { dims: number[]; scl_slope: number; scl_inter: number } | null;
  dimsRAS?: number[];
  pixDimsRAS?: number[];
  img2RASstep?: number[];
  img2RASstart?: number[];
}

/** A value to show: a few significant digits, not a run of them. */
export function fmt(value: number): string {
  if (!Number.isFinite(value)) return "–";
  if (value === 0) return "0";
  const magnitude = Math.abs(value);
  if (magnitude >= 1e4 || magnitude < 1e-3) return value.toExponential(2);
  return value.toPrecision(magnitude >= 100 ? 5 : 3);
}

/** Mean, SD (sample), median and count of `values`. */
export function stats(values: Float64Array): RoiStats {
  const count = values.length;
  if (!count) return { count, mean: NaN, sd: NaN, median: NaN };
  let sum = 0;
  for (const v of values) sum += v;
  const mean = sum / count;
  let squares = 0;
  for (const v of values) squares += (v - mean) ** 2;
  const sorted = values.slice().sort();
  const middle = count >> 1;
  return {
    count, mean, sd: count > 1 ? Math.sqrt(squares / (count - 1)) : 0,
    median: count % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2,
  };
}

const SHAPES: [RoiShape, string][] = [["off", "No ROI"], ["box", "Box"], ["sphere", "Sphere"], ["mask", "Mask"]];
/** The ROI's colour in NiiVue's drawing colours (2: green), apart from the red mask. */
const PEN = 2;

/** The ROI's shape and size: one per view, or one for several views (Compare). */
export class RoiControl {
  readonly element = el("span", "probe-roi");
  private readonly select = el("select", "probe-shape");
  private readonly input = el("input", "probe-size");
  private readonly sizeLabel = el("label", "probe-size-label");
  private readonly listeners = new Set<() => void>();
  shape: RoiShape = "off";

  constructor(key = "qsmxt-roi") {
    this.select.title = "A region of interest: a box or sphere around the crosshair, or the mask";
    this.select.setAttribute("aria-label", "Region of interest");
    for (const [value, label] of SHAPES) {
      const option = el("option", "", label);
      option.value = value;
      this.select.append(option);
    }
    this.input.type = "number";
    this.input.min = "1";
    this.input.max = "100";
    this.input.step = "1";
    this.input.value = "10";
    this.input.setAttribute("aria-label", "ROI size in mm");
    this.sizeLabel.title = "The box's side, or the sphere's diameter, in mm";
    this.sizeLabel.append(this.input, el("span", "", "mm"));
    try {
      const saved = JSON.parse(localStorage.getItem(key) ?? "null") as { shape?: RoiShape; size?: number } | null;
      if (saved?.shape && SHAPES.some(([s]) => s === saved.shape)) this.shape = saved.shape;
      if (saved?.size && saved.size > 0) this.input.value = String(saved.size);
    } catch {}
    this.select.value = this.shape;
    const changed = () => {
      try {
        localStorage.setItem(key, JSON.stringify({ shape: this.shape, size: this.size }));
      } catch {}
      this.render();
      for (const listener of this.listeners) listener();
    };
    this.select.addEventListener("change", () => {
      this.shape = this.select.value as RoiShape;
      changed();
    });
    this.input.addEventListener("input", changed);
    this.element.append(this.select, this.sizeLabel);
    this.render();
  }

  /** The box's side or the sphere's diameter, in mm. */
  get size(): number {
    return Math.max(1, Number(this.input.value) || 10);
  }

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private render(): void {
    this.sizeLabel.hidden = this.shape === "off" || this.shape === "mask";
  }
}

export class Probe {
  readonly element = el("span", "probe");
  private readonly value = el("span", "probe-value");
  private readonly result = el("span", "probe-result");
  private readonly control: RoiControl;
  private readonly unlisten: () => void;
  private frame = 0;
  private drawn = false;
  /** A Mask ROI asked for the image's mask once (not again on every render). */
  private askedForMask = false;

  /** `control`: a shared ROI control (Compare); without one the probe shows its own. */
  /** `view`: the NiiVue view probed (its NiiVue asked for each time: the context pool may give it a new one). */
  constructor(private readonly view: NiivueSource, private readonly source: ProbeSource, control?: RoiControl) {
    this.value.title = "The image's value under the crosshair";
    this.control = control ?? new RoiControl();
    this.unlisten = this.control.onChange(() => this.refresh());
    this.result.setAttribute("aria-live", "polite");
    this.element.append(this.value, ...(control ? [] : [this.control.element]), this.result);
    this.listen(view.nv);
    // A new NiiVue for the view (it was parked): listened to again.
    this.unattach = view.onAttach((nv) => {
      this.listen(nv);
      this.refresh();
    });
    this.render();
  }

  private readonly unattach: () => void;

  private get nv(): Niivue {
    return this.view.nv;
  }

  private listen(nv: Niivue): void {
    nv.onLocationChange = () => this.later();
    // A new image (another output): its value and statistics.
    nv.onImageLoaded = () => this.later();
  }

  private get roi(): RoiShape {
    return this.control.shape;
  }

  /** The value and statistics again (the image or its mask changed). */
  refresh(): void {
    this.askedForMask = false;
    this.later();
  }

  private later(): void {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.render();
    });
  }

  private image(): Volume | undefined {
    const volume = this.nv.volumes[0] as unknown as Volume | undefined;
    return volume?.img && volume.hdr && volume.dimsRAS && volume.img2RASstep && volume.img2RASstart ? volume : undefined;
  }

  private render(): void {
    const image = this.image();
    const units = this.source.units();
    const unit = units ? ` ${units}` : "";
    this.result.hidden = this.roi === "off";
    if (!image) {
      this.value.textContent = "";
      this.result.textContent = "";
      this.clearDrawing();
      return;
    }
    const centre = this.centre(image);
    const quantity = this.source.quantity();
    const value = this.read(image, centre);
    this.value.textContent = `${quantity ? `${quantity} ` : ""}${fmt(value)}${unit} at ${centre.join(", ")}`;
    if (this.roi === "off") return this.clearDrawing();
    const roi = this.region(image, centre);
    if (!roi) {
      // A Mask ROI with no mask drawn: the image's mask is drawn, and its statistics follow.
      const coming = this.roi === "mask" && !this.askedForMask && !!this.source.showMask?.();
      this.askedForMask = this.roi === "mask";
      this.result.textContent = this.roi === "mask" ? (coming ? "loading the mask…" : "no mask for this image") : "";
      return this.clearDrawing();
    }
    this.askedForMask = false;
    const s = stats(roi.values);
    this.result.textContent = s.count
      ? `${fmt(s.mean)} ± ${fmt(s.sd)}${unit} · median ${fmt(s.median)} · n ${s.count.toLocaleString()}`
      : "no voxels";
    this.result.title = s.count ? `Mean ± SD, median and voxel count of the ${this.roi === "mask" ? "masked voxels" : `${this.roi} around the crosshair`}` : "";
    if (roi.drawing) this.draw(roi.drawing);
    else this.clearDrawing();
  }

  /** The crosshair's voxel (RAS order, as NiiVue keeps the image). */
  private centre(image: Volume): number[] {
    const dims = image.dimsRAS!;
    const vox = this.nv.frac2vox(this.nv.scene.crosshairPos as never) as unknown as number[];
    return [0, 1, 2].map((a) => Math.max(0, Math.min(dims[a + 1] - 1, Math.round(vox[a]))));
  }

  /** The image's native index of a RAS voxel. */
  private nativeIndex(image: Volume, x: number, y: number, z: number): number {
    const start = image.img2RASstart!;
    const step = image.img2RASstep!;
    return start[0] + x * step[0] + start[1] + y * step[1] + start[2] + z * step[2];
  }

  private scale(image: Volume): [number, number] {
    const hdr = image.hdr!;
    return [isNaN(hdr.scl_slope) || hdr.scl_slope === 0 ? 1 : hdr.scl_slope, isNaN(hdr.scl_inter) ? 0 : hdr.scl_inter];
  }

  private read(image: Volume, [x, y, z]: number[]): number {
    const [slope, inter] = this.scale(image);
    return image.img![this.nativeIndex(image, x, y, z)] * slope + inter;
  }

  /** The ROI's voxel values, and (for a box or sphere) its drawing over the image. */
  private region(image: Volume, centre: number[]): { values: Float64Array; drawing?: Uint8Array } | undefined {
    const dims = image.dimsRAS!;
    const [nx, ny, nz] = [dims[1], dims[2], dims[3]];
    const img = image.img!;
    const [slope, inter] = this.scale(image);
    const values: number[] = [];
    if (this.roi === "mask") {
      const layer = this.source.maskLayer();
      const mask = layer === undefined ? undefined : (this.nv.volumes[layer] as unknown as Volume | undefined);
      const md = mask?.dimsRAS;
      if (!mask?.img || !md || md[1] !== nx || md[2] !== ny || md[3] !== nz || !mask.img2RASstart || !mask.img2RASstep) return undefined;
      for (let z = 0; z < nz; z++) for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++) {
        if (mask.img[this.nativeIndex(mask, x, y, z)] > 0) {
          const v = img[this.nativeIndex(image, x, y, z)] * slope + inter;
          if (Number.isFinite(v)) values.push(v);
        }
      }
      return { values: Float64Array.from(values) };
    }
    const size = this.control.size;
    const spacing = (image.pixDimsRAS ?? [1, 1, 1, 1]).slice(1, 4).map((p) => Math.abs(p) || 1);
    const half = spacing.map((p) => size / 2 / p);
    const lo = centre.map((c, a) => Math.max(0, Math.ceil(c - half[a])));
    const hi = centre.map((c, a) => Math.min([nx, ny, nz][a] - 1, Math.floor(c + half[a])));
    const drawing = new Uint8Array(nx * ny * nz);
    for (let z = lo[2]; z <= hi[2]; z++) for (let y = lo[1]; y <= hi[1]; y++) for (let x = lo[0]; x <= hi[0]; x++) {
      if (this.roi === "sphere") {
        const d = ((x - centre[0]) / half[0]) ** 2 + ((y - centre[1]) / half[1]) ** 2 + ((z - centre[2]) / half[2]) ** 2;
        if (d > 1) continue;
      }
      drawing[x + y * nx + z * nx * ny] = PEN;
      const v = img[this.nativeIndex(image, x, y, z)] * slope + inter;
      if (Number.isFinite(v)) values.push(v);
    }
    return { values: Float64Array.from(values), drawing };
  }

  private draw(drawing: Uint8Array): void {
    const nv = this.nv;
    if (!nv.drawBitmap || nv.drawBitmap.length !== drawing.length) nv.createEmptyDrawing();
    if (!nv.drawBitmap) return;
    nv.drawBitmap.set(drawing);
    nv.setDrawOpacity(0.4);
    nv.refreshDrawing(true);
    this.drawn = true;
  }

  private clearDrawing(): void {
    if (!this.drawn) return;
    this.drawn = false;
    try {
      this.nv.closeDrawing();
      this.nv.drawScene();
    } catch {}
  }

  dispose(): void {
    cancelAnimationFrame(this.frame);
    this.unlisten();
    this.unattach();
    this.nv.onLocationChange = () => {};
    this.nv.onImageLoaded = () => {};
  }
}
