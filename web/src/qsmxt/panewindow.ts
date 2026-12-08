/**
 * A comparison pane's starting window/level, by the kind of image it shows (pure: no DOM, tested
 * in panewindow.test.ts): a wrapped phase over its whole range (−π to π in radians), a magnitude
 * from black to its 99.5th percentile, a field symmetric about 0, χ symmetric in ppm (±0.1, as
 * volumes.ts's layerStyle), anything else its 1st to 99.5th percentile. Zeros (outside the
 * brain) are left out.
 */

/** At most this many voxels are sampled (evenly) for a percentile. */
const SAMPLE = 200_000;

/** The finite, nonzero values of `img` (scaled by `slope` and `inter`), sampled and sorted. */
function sorted(img: ArrayLike<number>, slope = 1, inter = 0): Float64Array {
  const step = Math.max(1, Math.floor(img.length / SAMPLE));
  const out = new Float64Array(Math.ceil(img.length / step));
  const k = slope || 1;
  let n = 0;
  for (let i = 0; i < img.length; i += step) {
    const x = img[i] * k + inter;
    if (Number.isFinite(x) && x !== 0) out[n++] = x;
  }
  // A typed array sorts numerically, and fast.
  return out.subarray(0, n).sort();
}

function at(v: Float64Array, p: number): number {
  return v[Math.min(v.length - 1, Math.max(0, Math.floor(v.length * p)))];
}

/** The window [min, max] for an image of kind `kind`; undefined: NiiVue's own (a mask, an empty image). */
export function paneWindow(kind: string | undefined, img: ArrayLike<number>, slope = 1, inter = 0): [number, number] | undefined {
  if (kind === "mask" || kind === "segmentation") return undefined;
  if (kind === "chi") return [-0.1, 0.1];
  const v = sorted(img, slope, inter);
  if (!v.length) return undefined;
  if (kind === "phase") return v[0] < v[v.length - 1] ? [v[0], v[v.length - 1]] : undefined;
  if (kind === "magnitude") {
    const hi = at(v, 0.995);
    return hi > 0 ? [0, hi] : undefined;
  }
  if (kind === "field") {
    const abs = v.map(Math.abs).sort();
    const hi = at(abs, 0.99);
    return hi > 0 ? [-hi, hi] : undefined;
  }
  const lo = at(v, 0.01);
  const hi = at(v, 0.995);
  return lo < hi ? [lo, hi] : undefined;
}

/** Columns for `n` panes: one row up to 3, then two rows (4: 2 × 2, 5 and 6: 3 × 2). */
export function paneColumns(n: number): number {
  return n <= 3 ? Math.max(1, n) : Math.ceil(n / 2);
}
