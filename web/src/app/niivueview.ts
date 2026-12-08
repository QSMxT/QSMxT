/**
 * One place for a NiiVue view's life: its canvas, attaching it (on first show), loading volumes
 * from the page's files without copying them first (a blob copies them once), loads in order, and
 * a real dispose that frees the WebGL context at once. The viewers (viewers.ts), the run and
 * overlay views (qsmxt/volumes.ts), the comparison panes, the mask preview and the BIDS builder's
 * previews are all made with it.
 *
 * Browsers keep only about 16 WebGL contexts, so the page keeps at most `MAX_LIVE` NiiVue views
 * live at once (the context pool): past that, the view used least recently that is not on screen
 * gives its context back ("parked"). Shown again, it gets a new NiiVue on a new canvas and its
 * content is loaded again. So nothing may keep a view's `nv`: holders ask the view for it
 * (`view.nv`) when they use it, and redo what they set on it in `onAttach` (the probe's handlers,
 * the viewer settings, linked crosshairs).
 */
import { MULTIPLANAR_TYPE, Niivue, SHOW_RENDER } from "@niivue/niivue";
import { Maximiser } from "./maximise.ts";

/**
 * Every view's options: the three planes in a row, no 3D render tile (a mesh still renders). On a
 * phone (body.phone: a tall, narrow panel) NiiVue lays the planes out by the panel's shape.
 */
export const NIIVUE_OPTIONS = {
  backColor: [0.08, 0.09, 0.11, 1] as [number, number, number, number], show3Dcrosshair: true,
  // QSMbly blue (--brand, #3b82f6).
  crosshairColor: [0.231, 0.510, 0.965, 1] as [number, number, number, number], dragAndDropEnabled: false,
  multiplanarShowRender: SHOW_RENDER.NEVER,
  get multiplanarLayout(): MULTIPLANAR_TYPE {
    return document.body.classList.contains("phone") ? MULTIPLANAR_TYPE.AUTO : MULTIPLANAR_TYPE.ROW;
  },
};

/** The WebGL contexts the page keeps live at most (a browser loses the oldest past about 16). */
export const MAX_LIVE = 12;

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

/** Loads `layers` into `nv`, the first at the bottom (an empty list clears it). */
export async function loadLayers(nv: Niivue, layers: VolumeLayer[]): Promise<void> {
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
}

/** What a view holder needs: the view's NiiVue now, and word when it is a new one. */
export interface NiivueSource {
  readonly nv: Niivue;
  /** `work` on each NiiVue the view attaches (its first, and each after it was parked); returns an unsubscribe. */
  onAttach(work: (nv: Niivue) => void): () => void;
}

/** The live views, least recently used first. */
const live: NiivueView[] = [];

/** A view attached or shown: the most recently used; past `MAX_LIVE`, the oldest off screen parks. */
function touch(view: NiivueView): void {
  const at = live.indexOf(view);
  if (at >= 0) live.splice(at, 1);
  live.push(view);
  for (let i = 0; live.length > MAX_LIVE && i < live.length - 1;) {
    const old = live[i];
    if (old.pinned || old.onScreen()) i++;
    else {
      live.splice(i, 1);
      old.park();
    }
  }
}

function forget(view: NiivueView): void {
  const at = live.indexOf(view);
  if (at >= 0) live.splice(at, 1);
}

/** How many views hold a WebGL context now (for tests). */
export function liveViews(): number {
  return live.length;
}

export class NiivueView implements NiivueSource {
  readonly element = document.createElement("div");
  private canvas = document.createElement("canvas");
  private current: Niivue;
  private attached: Promise<void> | undefined;
  private queue: Promise<void> = Promise.resolve();
  private disposed = false;
  /** What the view shows (`show`): loaded again on a new NiiVue after it was parked. */
  private content: ((nv: Niivue) => Promise<void> | void) | undefined;
  private readonly listeners = new Set<(nv: Niivue) => void>();
  private readonly observer: IntersectionObserver | undefined;
  private visible = false;
  /** Never parked (a view being edited by hand: the mask preview's painting would be lost). */
  pinned = false;
  /**
   * Its Maximise button, in its top-right corner: the view (or what a holder sets as `target`, a
   * pane with its caption) fills the window, its NiiVue kept as it is.
   */
  readonly maximiser = new Maximiser(this.element, () => {
    if (this.attached) this.current.resizeListener();
  });

  /** `setup` runs once each NiiVue is attached (a slice type, interpolation). */
  constructor(className = "view-niivue", private readonly options: Record<string, unknown> = {}, private readonly setup?: (nv: Niivue) => void) {
    this.element.className = className;
    this.canvas.className = "niivue-canvas";
    this.element.append(this.canvas, this.maximiser.element);
    this.current = new Niivue({ ...NIIVUE_OPTIONS, ...options });
    // A parked view back on screen (scrolled to, its tab shown): attached again.
    if (typeof IntersectionObserver !== "undefined") {
      this.observer = new IntersectionObserver((entries) => {
        this.visible = entries.some((e) => e.isIntersecting);
        if (this.visible && this.parked) this.shown();
      });
      this.observer.observe(this.element);
    }
  }

  /** The NiiVue the view has now (a new one after it was parked: ask each time, never keep it). */
  get nv(): Niivue {
    return this.current;
  }

  /** Whether it is parked (its context given back), until shown again. */
  private parked = false;

  /** On screen now: never parked. */
  onScreen(): boolean {
    if (!this.element.isConnected || this.element.offsetParent === null) return false;
    // A tab behind another (the dock keeps it in place, hidden): not on screen.
    const e = this.element as HTMLElement & { checkVisibility?(o?: Record<string, boolean>): boolean };
    if (e.checkVisibility && !e.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true, opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true })) return false;
    if (this.observer) return this.visible;
    const r = this.element.getBoundingClientRect();
    return r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth && r.width > 0;
  }

  onAttach(work: (nv: Niivue) => void): () => void {
    this.listeners.add(work);
    return () => this.listeners.delete(work);
  }

  /** Attaches on first show (and after being parked); later shows only re-measure. */
  shown(): void {
    if (this.disposed) return;
    if (this.attached) {
      touch(this);
      this.current.resizeListener();
      return;
    }
    const nv = this.current;
    const again = this.parked;
    this.parked = false;
    touch(this);
    this.attached = nv.attachToCanvas(this.canvas).then(async () => {
      nv.setSliceType(nv.sliceTypeMultiplanar);
      this.setup?.(nv);
      // A new NiiVue for a parked view: its content again, then its holders' settings.
      if (again && this.content) await this.content(nv);
      if (nv === this.current) for (const work of this.listeners) work(nv);
    });
    this.queue = this.queue.then(() => this.attached).catch((error) => console.warn("NiiVue could not attach", error));
  }

  /** Runs `work` once attached, after any earlier load (so loads never overlap). Not run again after parking (`show` is). */
  whenReady(work: (nv: Niivue) => Promise<void> | void): Promise<void> {
    this.queue = this.queue.then(async () => {
      if (this.disposed) return;
      this.shown();
      await this.attached;
      if (!this.disposed) await work(this.current);
    }).catch((error) => console.warn("NiiVue could not show the volumes", error));
    return this.queue;
  }

  /**
   * Shows `content` (a load, and what styles it): now, and again on a new NiiVue after parking.
   * Loading (`label`: what), the image before stays, blurred, under a spinner, until it has drawn.
   */
  show(content: (nv: Niivue) => Promise<void> | void, label?: string): Promise<void> {
    this.content = content;
    const token = this.busy(label);
    return this.whenReady(content).finally(() => this.idle(token));
  }

  /** Shows `layers`, the first at the bottom (an empty list clears the view). */
  load(layers: VolumeLayer[], label?: string): Promise<void> {
    return this.show((nv) => loadLayers(nv, layers), label);
  }

  private loads = 0;

  /**
   * Loading `label` (its files being read, then drawn): the image before blurred and dimmed under
   * a spinner (CSS, after 150 ms, so a quick load does not flash). Its token, for `idle`.
   */
  busy(label?: string): number {
    this.element.dataset.loading = label ? `Loading ${label}…` : "Loading…";
    this.element.classList.add("nv-loading");
    return ++this.loads;
  }

  /** Loaded (or failed: the caller says so): the spinner goes, unless a later load is under way. */
  idle(token = this.loads): void {
    if (token === this.loads) this.element.classList.remove("nv-loading");
  }

  /** Gives the WebGL context back (the pool's choice); a later show attaches a new NiiVue. */
  park(): void {
    if (this.disposed || this.parked || this.pinned) return;
    this.release();
    this.parked = true;
    this.attached = undefined;
    const canvas = document.createElement("canvas");
    canvas.className = "niivue-canvas";
    this.canvas.replaceWith(canvas);
    this.canvas = canvas;
    this.current = new Niivue({ ...NIIVUE_OPTIONS, ...this.options });
  }

  private release(): void {
    const nv = this.current;
    try {
      nv.cleanup();
    } catch {
      // Not attached yet: nothing to clean up.
    }
    const gl = (nv as unknown as { gl?: WebGL2RenderingContext | null }).gl ?? null;
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
    this.canvas.width = this.canvas.height = 1;
  }

  /** Frees the view's WebGL context now. */
  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.maximiser.dispose();
    this.observer?.disconnect();
    this.listeners.clear();
    forget(this);
    if (!this.parked) this.release();
  }
}
