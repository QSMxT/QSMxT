/**
 * The Mask preview's NiiVue view: the image a section thresholds, with the mask over it as a
 * label layer whose voxels are replaced in place on every preview (no reload, so the view keeps
 * its slice and zoom). It can show the mask filled or as its outline, a pinned mask to compare
 * against (both, flicker, or where they differ), and lets the mask be painted and erased by hand
 * with NiiVue's drawing tools.
 */
import { NVImage, Niivue } from "@niivue/niivue";
import { gunzipSync } from "fflate";
import { blobUrl, NiivueView } from "../../app/niivueview.ts";

/** A NIfTI-1 file's grid and voxel bytes (uint8 masks only). */
export interface MaskVolume {
  dims: [number, number, number];
  data: Uint8Array;
  /** The whole file, to load or to write back with new voxels. */
  file: Uint8Array;
}

/** A uint8 NIfTI's grid and voxels (gunzipped when needed). */
export function readMask(bytes: Uint8Array): MaskVolume {
  const file = bytes[0] === 0x1f && bytes[1] === 0x8b ? gunzipSync(bytes) : bytes;
  const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
  const dims: [number, number, number] = [view.getInt16(42, true), view.getInt16(44, true), view.getInt16(46, true)];
  const offset = Math.round(view.getFloat32(108, true));
  const n = dims[0] * dims[1] * dims[2];
  if (view.getInt16(70, true) !== 2) throw new Error("not a uint8 mask");
  return { dims, data: file.subarray(offset, offset + n), file };
}

/** `template` with its voxels replaced by `data` (same grid, uint8). */
export function withVoxels(template: Uint8Array, data: Uint8Array): Uint8Array {
  const view = new DataView(template.buffer, template.byteOffset, template.byteLength);
  const offset = Math.round(view.getFloat32(108, true));
  const out = new Uint8Array(offset + data.length);
  out.set(template.subarray(0, offset));
  out.set(data, offset);
  return out;
}

export type CompareView = "current" | "pinned" | "both" | "flicker";

// Label values: 1 the mask (or only the current one), 2 only the pinned one, 3 both.
const LUT = { R: [0, 255, 79, 245], G: [0, 77, 209, 196], B: [0, 77, 232, 107], A: [0, 255, 255, 255], I: [0, 1, 2, 3] };

export class MaskViewer {
  private readonly view = new NiivueView("view-niivue mask-viewer", { isColorbar: false }, (nv) => nv.setInterpolation(true));
  readonly element = this.view.element;
  /** Its NiiVue: the view is pinned in the context pool (painting by hand would not survive a new one). */
  get nv(): Niivue {
    return this.view.nv;
  }
  private current: MaskVolume | undefined;
  private pinned: Uint8Array | undefined;
  private overlay: NVImage | undefined;
  private loading = Promise.resolve();
  private flickerTimer: ReturnType<typeof setInterval> | undefined;
  private flickerPhase = false;
  outline = false;
  compare: CompareView = "current";
  opacity = 0.45;
  editing = false;
  /** The slice the crosshair is on along the third axis, when it moves. */
  onSlice: ((z: number) => void) | undefined;

  constructor() {
    this.view.pinned = true;
    this.nv.onLocationChange = (location: unknown) => {
      const vox = (location as { vox?: number[] }).vox;
      if (vox && this.onSlice) this.onSlice(vox[2]);
    };
  }

  shown(): void {
    this.view.shown();
  }

  get hasPinned(): boolean {
    return !!this.pinned;
  }

  /** The image under the mask, and the mask (a uint8 NIfTI on the image's grid). */
  setImage(image: Uint8Array, mask: Uint8Array): Promise<void> {
    const current = readMask(mask);
    this.current = current;
    if (this.pinned && this.pinned.length !== current.data.length) this.pinned = undefined;
    const token = this.view.busy("the mask preview");
    this.loading = this.view.whenReady(async () => {
      const urls = [blobUrl(image), blobUrl(current.file)];
      try {
        await this.nv.loadVolumes([
          { url: urls[0], name: "image.nii", colormap: "gray" },
          { url: urls[1], name: "mask.nii", colormap: "gray", opacity: this.opacity },
        ]);
      } finally {
        urls.forEach((u) => URL.revokeObjectURL(u));
      }
      this.overlay = this.nv.volumes[1];
      this.overlay.setColormapLabel(LUT);
      this.paint();
    }).finally(() => this.view.idle(token));
    return this.loading;
  }

  /** A new mask on the same grid as the image shown. */
  setMask(mask: Uint8Array): void {
    this.current = readMask(mask);
    void this.loading.then(() => this.paint());
  }

  /** The current mask's voxels, kept to compare later ones with; `undefined` clears it. */
  pin(data: Uint8Array | undefined): void {
    this.pinned = data?.slice();
    if (!this.pinned && this.compare !== "current") this.setCompare("current");
    this.paint();
  }

  get pinnedMask(): Uint8Array | undefined {
    return this.pinned;
  }

  get currentMask(): MaskVolume | undefined {
    return this.current;
  }

  setCompare(view: CompareView): void {
    this.compare = view;
    clearInterval(this.flickerTimer);
    this.flickerTimer = undefined;
    if (view === "flicker") {
      this.flickerTimer = setInterval(() => {
        this.flickerPhase = !this.flickerPhase;
        this.paint();
      }, 600);
    }
    this.paint();
  }

  setOpacity(opacity: number): void {
    this.opacity = opacity;
    if (this.overlay && !this.editing) this.nv.setOpacity(1, opacity);
  }

  /** Moves the crosshair to slice `z` along the third axis. */
  goToSlice(z: number): void {
    const back = this.nv.volumes[0];
    if (!back?.dims) return;
    const frac = this.nv.scene.crosshairPos;
    const nz = back.dims[3];
    this.nv.scene.crosshairPos = [frac[0], frac[1], (z + 0.5) / nz] as typeof frac;
    this.nv.updateGLVolume();
  }

  /** The label layer from the current and pinned masks, as the view asks. */
  private paint(): void {
    const overlay = this.overlay;
    const current = this.current;
    if (!overlay?.img || !current || overlay.img.length !== current.data.length) return;
    const a = current.data;
    const b = this.pinned;
    const n = a.length;
    const out = overlay.img as Uint8Array;
    let view = b ? this.compare : "current";
    if (view === "flicker") view = this.flickerPhase ? "pinned" : "current";
    for (let i = 0; i < n; i++) {
      out[i] = view === "current" ? a[i] : view === "pinned" ? (b![i] ? 2 : 0) : (a[i] ? 1 : 0) | (b![i] ? 2 : 0);
    }
    if (view === "current") for (let i = 0; i < n; i++) if (out[i]) out[i] = 1;
    if (this.outline) outlineInPlace(out, current.dims);
    overlay.cal_min = 0;
    overlay.cal_max = 3;
    this.nv.setOpacity(1, this.editing ? 0 : this.opacity);
    this.nv.updateGLVolume();
  }

  /** Paint (`pen` 1) or erase (`pen` 0) the mask by hand, starting from the current one. */
  async startEditing(pen: 0 | 1): Promise<void> {
    if (!this.current) return;
    if (!this.editing) {
      const url = blobUrl(withVoxels(this.current.file, this.current.data));
      try {
        const image = await NVImage.loadFromUrl({ url, name: "mask.nii" });
        this.nv.loadDrawing(image);
      } finally {
        URL.revokeObjectURL(url);
      }
      this.nv.setDrawColormap("$slicer3d");
      this.nv.setDrawOpacity(0.6);
      this.editing = true;
      this.nv.setOpacity(1, 0);
    }
    this.nv.setDrawingEnabled(true);
    // Pen value 0 erases; a filled pen closes the outline drawn.
    this.nv.setPenValue(pen, false);
  }

  undoEdit(): void {
    if (this.editing) this.nv.drawUndo();
  }

  /** The mask as drawn, on the image's grid; drawing ends. */
  async finishEditing(): Promise<Uint8Array | undefined> {
    if (!this.editing || !this.current) return undefined;
    const saved = await this.nv.saveImage({ filename: "", isSaveDrawing: true, volumeByIndex: 0 });
    this.stopEditing();
    if (!(saved instanceof Uint8Array)) return undefined;
    const file = saved[0] === 0x1f && saved[1] === 0x8b ? gunzipSync(saved) : saved;
    const view = new DataView(file.buffer, file.byteOffset, file.byteLength);
    const offset = Math.round(view.getFloat32(108, true));
    const drawn = file.subarray(offset, offset + this.current.data.length);
    return drawn.map((v) => (v ? 1 : 0));
  }

  stopEditing(): void {
    if (!this.editing) return;
    this.editing = false;
    this.nv.setDrawingEnabled(false);
    this.nv.closeDrawing();
    this.nv.setOpacity(1, this.opacity);
    this.paint();
  }

  dispose(): void {
    clearInterval(this.flickerTimer);
    this.view.dispose();
  }
}

/** Keeps only the boundary of each label: voxels with a face neighbour of another value. */
function outlineInPlace(labels: Uint8Array, [nx, ny, nz]: [number, number, number]): void {
  const src = labels.slice();
  const nxy = nx * ny;
  for (let z = 0; z < nz; z++) {
    for (let y = 0; y < ny; y++) {
      for (let x = 0, i = z * nxy + y * nx; x < nx; x++, i++) {
        const v = src[i];
        if (!v) continue;
        const inner = x > 0 && x < nx - 1 && y > 0 && y < ny - 1 && z > 0 && z < nz - 1
          && src[i - 1] === v && src[i + 1] === v && src[i - nx] === v && src[i + nx] === v
          && src[i - nxy] === v && src[i + nxy] === v;
        if (inner) labels[i] = 0;
      }
    }
  }
}
