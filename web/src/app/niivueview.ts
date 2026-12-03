/**
 * One place for a NiiVue view's life: its canvas, attaching it once (on first show), loading
 * volumes from the page's files without copying them first (a blob copies them once), loads in
 * order, and a real dispose that frees the WebGL context at once (browsers keep only about 16).
 * The viewers (viewers.ts), the run and overlay views (qsmxt/volumes.ts), the mask preview and
 * the BIDS builder's previews are all made with it.
 */
import { MULTIPLANAR_TYPE, Niivue, SHOW_RENDER } from "@niivue/niivue";

/** Every view's options: the three planes in a row, no 3D render tile (a mesh still renders). */
export const NIIVUE_OPTIONS = {
  backColor: [0.08, 0.09, 0.11, 1] as [number, number, number, number], show3Dcrosshair: true, dragAndDropEnabled: false,
  multiplanarShowRender: SHOW_RENDER.NEVER, multiplanarLayout: MULTIPLANAR_TYPE.ROW,
};

/** A file's bytes as a blob URL, copied once (into the blob), not twice. */
export function blobUrl(bytes: Uint8Array, type?: string): string {
  return URL.createObjectURL(new Blob([bytes as Uint8Array<ArrayBuffer>], type ? { type } : undefined));
}

/** One volume to show: its bytes (a view of the file is enough) and how it looks. */
export interface VolumeLayer {
  name: string;
  bytes: Uint8Array;
  colormap?: string;
  opacity?: number;
  cal_min?: number;
  cal_max?: number;
}

export class NiivueView {
  readonly element = document.createElement("div");
  readonly canvas = document.createElement("canvas");
  readonly nv: Niivue;
  private attached: Promise<void> | undefined;
  private queue: Promise<void> = Promise.resolve();
  private disposed = false;

  /** `setup` runs once the canvas is attached (a slice type, interpolation). */
  constructor(className = "view-niivue", options: Record<string, unknown> = {}, private readonly setup?: (nv: Niivue) => void) {
    this.element.className = className;
    this.element.append(this.canvas);
    this.nv = new Niivue({ ...NIIVUE_OPTIONS, ...options });
  }

  /** Attaches on first show; later shows only re-measure. */
  shown(): void {
    if (this.disposed) return;
    if (this.attached) {
      this.nv.resizeListener();
      return;
    }
    this.attached = this.nv.attachToCanvas(this.canvas).then(() => {
      this.nv.setSliceType(this.nv.sliceTypeMultiplanar);
      this.setup?.(this.nv);
    });
  }

  /** Runs `work` once attached, after any earlier load (so loads never overlap). */
  whenReady(work: (nv: Niivue) => Promise<void> | void): Promise<void> {
    this.queue = this.queue.then(async () => {
      if (this.disposed) return;
      this.shown();
      await this.attached;
      if (!this.disposed) await work(this.nv);
    }).catch((error) => console.warn("NiiVue could not show the volumes", error));
    return this.queue;
  }

  /** Shows `layers`, the first at the bottom (an empty list clears the view). */
  load(layers: VolumeLayer[]): Promise<void> {
    return this.whenReady(async (nv) => {
      const urls = layers.map((layer) => blobUrl(layer.bytes));
      try {
        await nv.loadVolumes(layers.map((layer, i) => ({
          url: urls[i], name: layer.name, colormap: layer.colormap ?? "gray", opacity: layer.opacity ?? 1,
          ...(layer.cal_min !== undefined ? { cal_min: layer.cal_min, cal_max: layer.cal_max } : {}),
        })));
      } finally {
        // NiiVue has read them: the blobs can go.
        for (const url of urls) URL.revokeObjectURL(url);
      }
    });
  }

  /** Frees the view's WebGL context now. */
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    try {
      this.nv.cleanup();
    } catch {
      // Not attached yet: nothing to clean up.
    }
    const gl = (this.nv as unknown as { gl?: WebGL2RenderingContext | null }).gl ?? null;
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
    this.canvas.width = this.canvas.height = 1;
  }
}
