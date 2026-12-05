/**
 * Just enough NIfTI for drawing slices without WebGL (the QC grid): the header's grid, scaling and
 * orientation, and the voxels as numbers, reoriented to RAS by the nearest axes (no resampling).
 * NIfTI-1 and NIfTI-2, gzipped or not.
 */
import { gunzipSync } from "fflate";

export interface Volume {
  /** RAS-ordered size. */
  dims: [number, number, number];
  /** The voxels, scaled, in RAS order (x fastest). */
  data: Float32Array;
  /** Voxel size in mm, RAS-ordered. */
  pixdim: [number, number, number];
}

const READERS: Record<number, [number, (v: DataView, o: number, le: boolean) => number]> = {
  2: [1, (v, o) => v.getUint8(o)],
  4: [2, (v, o, le) => v.getInt16(o, le)],
  8: [4, (v, o, le) => v.getInt32(o, le)],
  16: [4, (v, o, le) => v.getFloat32(o, le)],
  64: [8, (v, o, le) => v.getFloat64(o, le)],
  256: [1, (v, o) => v.getInt8(o)],
  512: [2, (v, o, le) => v.getUint16(o, le)],
  768: [4, (v, o, le) => v.getUint32(o, le)],
};

/** A NIfTI's header, read: the grid (native and RAS), scaling, where the voxels start. */
export interface NiftiHeader {
  raw: Uint8Array;
  view: DataView;
  le: boolean;
  /** Native size. */
  n: number[];
  /** RAS-ordered size and voxel size. */
  dims: [number, number, number];
  pixdim: [number, number, number];
  /** Native axis a is RAS axis perm[a], flipped where flip[a]. */
  perm: number[];
  flip: boolean[];
  bytesPer: number;
  get: (v: DataView, o: number, le: boolean) => number;
  start: number;
  slope: number;
  inter: number;
}

/** The header of `bytes` (gzipped bytes are inflated first). */
export function niftiHeader(bytes: Uint8Array): NiftiHeader {
  const raw = bytes[0] === 0x1f && bytes[1] === 0x8b ? gunzipSync(bytes) : bytes;
  const view = new DataView(raw.buffer, raw.byteOffset, raw.byteLength);
  let le = view.getInt32(0, true) === 348 || view.getInt32(0, true) === 540;
  const size = view.getInt32(0, le);
  if (size !== 348 && size !== 540) {
    le = !le;
    if (view.getInt32(0, le) !== 348 && view.getInt32(0, le) !== 540) throw new Error("not a NIfTI file");
  }
  const two = view.getInt32(0, le) === 540;
  const dim = (i: number) => (two ? Number(view.getBigInt64(16 + 8 * i, le)) : view.getInt16(40 + 2 * i, le));
  const n = [dim(1), dim(2), Math.max(1, dim(3))];
  const datatype = two ? view.getInt16(12, le) : view.getInt16(70, le);
  const pix = (i: number) => Math.abs(two ? view.getFloat64(104 + 8 * i, le) : view.getFloat32(76 + 4 * i, le)) || 1;
  const voxOffset = two ? Number(view.getBigInt64(168, le)) : view.getFloat32(108, le);
  let slope = two ? view.getFloat64(176, le) : view.getFloat32(112, le);
  const inter = two ? view.getFloat64(184, le) : view.getFloat32(116, le);
  if (!slope || !Number.isFinite(slope)) slope = 1;
  const sformCode = two ? view.getInt32(348, le) : view.getInt16(254, le);
  // The voxel axes' directions: the sform's columns (else the voxel axes as they are).
  const srow = (r: number, c: number) => (two ? view.getFloat64(400 + 32 * r + 8 * c, le) : view.getFloat32(280 + 16 * r + 4 * c, le));
  const perm = [0, 1, 2];
  const flip = [false, false, false];
  if (sformCode > 0) {
    const used = new Set<number>();
    for (let i = 0; i < 3; i++) {
      let best = -1;
      let bestValue = -1;
      for (let a = 0; a < 3; a++) {
        if (used.has(a)) continue;
        const v = Math.abs(srow(a, i));
        if (v > bestValue) [best, bestValue] = [a, v];
      }
      used.add(best);
      perm[i] = best;
      flip[i] = srow(best, i) < 0;
    }
  }
  const reader = READERS[datatype];
  if (!reader) throw new Error(`NIfTI datatype ${datatype} is not read here`);
  const [bytesPer, get] = reader;
  const dims: [number, number, number] = [0, 0, 0];
  const pixdim: [number, number, number] = [1, 1, 1];
  for (let i = 0; i < 3; i++) {
    dims[perm[i]] = n[i];
    pixdim[perm[i]] = pix(i + 1);
  }
  const start = Math.round(voxOffset) || (two ? 544 : 352);
  return { raw, view, le, n, dims, pixdim, perm, flip, bytesPer, get, start, slope, inter };
}

/** The volume in `bytes` (its first 3D frame). */
export function readNifti(bytes: Uint8Array): Volume {
  const h = niftiHeader(bytes);
  const { raw, view, le, n, dims, perm, flip, bytesPer, get, start, slope, inter } = h;
  const data = new Float32Array(dims[0] * dims[1] * dims[2]);
  const strideRas = [1, dims[0], dims[0] * dims[1]];
  // Each native index's place along its RAS axis, once per axis.
  const offsets = [0, 1, 2].map((ax) => Int32Array.from({ length: n[ax] }, (_, c) => (flip[ax] ? n[ax] - 1 - c : c) * strideRas[perm[ax]]));
  const [ox, oy, oz] = offsets;
  const whole = start + bytesPer * n[0] * n[1] * n[2] <= raw.byteLength;
  let o = start;
  for (let k = 0; k < n[2]; k++) {
    for (let j = 0; j < n[1]; j++) {
      const base = oy[j] + oz[k];
      for (let i = 0; i < n[0]; i++, o += bytesPer) {
        data[base + ox[i]] = whole || o + bytesPer <= raw.byteLength ? get(view, o, le) * slope + inter : 0;
      }
    }
  }
  return { dims, data, pixdim: h.pixdim };
}

/**
 * One slice of the volume `h` describes, read straight from its bytes (no whole volume): as
 * `sliceAt` gives it, by RAS plane and index.
 */
export function headerSlice(h: NiftiHeader, plane: Plane, index: number): ReturnType<typeof sliceAt> {
  const [nx, ny, nz] = h.dims;
  const { view, le, n, perm, flip, bytesPer, get, start, slope, inter } = h;
  const limit = h.raw.byteLength;
  // RAS (x, y, z) → the voxel's byte offset.
  const at = (r: number[]) => {
    let off = 0;
    let stride = 1;
    for (let a = 0; a < 3; a++) {
      const c = flip[a] ? n[a] - 1 - r[perm[a]] : r[perm[a]];
      off += c * stride;
      stride *= n[a];
    }
    const o = start + off * bytesPer;
    return o + bytesPer <= limit ? get(view, o, le) * slope + inter : 0;
  };
  const vol = { dims: h.dims, pixdim: h.pixdim, data: new Float32Array(0) };
  if (plane === "axial") {
    const z = Math.min(nz - 1, Math.max(0, index));
    const values = new Float32Array(nx * ny);
    for (let r = 0; r < ny; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = at([c, ny - 1 - r, z]);
    return { width: nx, height: ny, values, aspect: vol.pixdim[1] / vol.pixdim[0], place: (p) => [p[0], ny - 1 - p[1]] };
  }
  if (plane === "coronal") {
    const y = Math.min(ny - 1, Math.max(0, index));
    const values = new Float32Array(nx * nz);
    for (let r = 0; r < nz; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = at([c, y, nz - 1 - r]);
    return { width: nx, height: nz, values, aspect: vol.pixdim[2] / vol.pixdim[0], place: (p) => [p[0], nz - 1 - p[2]] };
  }
  const x = Math.min(nx - 1, Math.max(0, index));
  const values = new Float32Array(ny * nz);
  for (let r = 0; r < nz; r++) for (let c = 0; c < ny; c++) values[r * ny + c] = at([x, c, nz - 1 - r]);
  return { width: ny, height: nz, values, aspect: vol.pixdim[2] / vol.pixdim[1], place: (p) => [p[1], nz - 1 - p[2]] };
}

export type Plane = "axial" | "coronal" | "sagittal";

/** The axis a plane cuts across (x for sagittal, y for coronal, z for axial). */
export function axisOf(plane: Plane): 0 | 1 | 2 {
  return plane === "sagittal" ? 0 : plane === "coronal" ? 1 : 2;
}

/** The voxels of `mask` (non-zero): their bounding box and centre, RAS-ordered; undefined when empty. */
export function maskExtent(mask: Volume): { min: number[]; max: number[]; centre: number[] } | undefined {
  const [nx, ny, nz] = mask.dims;
  const min = [nx, ny, nz];
  const max = [-1, -1, -1];
  const sum = [0, 0, 0];
  let n = 0;
  for (let z = 0; z < nz; z++) for (let y = 0; y < ny; y++) for (let x = 0; x < nx; x++) {
    if (!(mask.data[x + nx * (y + ny * z)] > 0)) continue;
    const c = [x, y, z];
    for (let a = 0; a < 3; a++) {
      min[a] = Math.min(min[a], c[a]);
      max[a] = Math.max(max[a], c[a]);
      sum[a] += c[a];
    }
    n++;
  }
  return n ? { min, max, centre: sum.map((v) => v / n) } : undefined;
}

/**
 * Slice `index` of `v` across `plane`, as rows top to bottom (superior or anterior up, the
 * subject's right on the right), and how to map a voxel's (x, y, z) to its column and row.
 */
export function sliceAt(v: Volume, plane: Plane, index: number): { width: number; height: number; values: Float32Array; aspect: number; place: (c: number[]) => [number, number] } {
  const [nx, ny, nz] = v.dims;
  const value = (x: number, y: number, z: number) => v.data[x + nx * (y + ny * z)];
  if (plane === "axial") {
    const z = Math.min(nz - 1, Math.max(0, index));
    const values = new Float32Array(nx * ny);
    for (let r = 0; r < ny; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = value(c, ny - 1 - r, z);
    return { width: nx, height: ny, values, aspect: v.pixdim[1] / v.pixdim[0], place: (p) => [p[0], ny - 1 - p[1]] };
  }
  if (plane === "coronal") {
    const y = Math.min(ny - 1, Math.max(0, index));
    const values = new Float32Array(nx * nz);
    for (let r = 0; r < nz; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = value(c, y, nz - 1 - r);
    return { width: nx, height: nz, values, aspect: v.pixdim[2] / v.pixdim[0], place: (p) => [p[0], nz - 1 - p[2]] };
  }
  const x = Math.min(nx - 1, Math.max(0, index));
  const values = new Float32Array(ny * nz);
  for (let r = 0; r < nz; r++) for (let c = 0; c < ny; c++) values[r * ny + c] = value(x, c, nz - 1 - r);
  return { width: ny, height: nz, values, aspect: v.pixdim[2] / v.pixdim[1], place: (p) => [p[1], nz - 1 - p[2]] };
}

/**
 * The outer edge of a mask slice (`values` non-zero, `width` wide): the mask's pixels next to the
 * background that reaches the slice's border, ignoring pieces smaller than `minFraction` of the
 * mask. 1 marks an edge pixel.
 */
export function outerEdge(values: Float32Array, width: number, height: number, minFraction = 0.02): Uint8Array {
  const n = width * height;
  const label = new Int32Array(n);
  const sizes: number[] = [0];
  const stack: number[] = [];
  let total = 0;
  for (let i = 0; i < n; i++) {
    if (!(values[i] > 0) || label[i]) continue;
    const id = sizes.length;
    let size = 0;
    label[i] = id;
    stack.push(i);
    while (stack.length) {
      const p = stack.pop()!;
      size++;
      const x = p % width;
      for (const q of [x > 0 ? p - 1 : -1, x < width - 1 ? p + 1 : -1, p - width, p + width]) {
        if (q >= 0 && q < n && !label[q] && values[q] > 0) {
          label[q] = id;
          stack.push(q);
        }
      }
    }
    sizes.push(size);
    total += size;
  }
  const kept = (i: number) => label[i] > 0 && sizes[label[i]] >= minFraction * total;
  // The background that reaches the border, through anything not kept.
  const outside = new Uint8Array(n);
  for (let i = 0; i < n; i++) {
    const x = i % width;
    const y = (i / width) | 0;
    if ((x === 0 || y === 0 || x === width - 1 || y === height - 1) && !kept(i) && !outside[i]) {
      outside[i] = 1;
      stack.push(i);
    }
  }
  while (stack.length) {
    const p = stack.pop()!;
    const x = p % width;
    for (const q of [x > 0 ? p - 1 : -1, x < width - 1 ? p + 1 : -1, p - width, p + width]) {
      if (q >= 0 && q < n && !outside[q] && !kept(q)) {
        outside[q] = 1;
        stack.push(q);
      }
    }
  }
  const edge = new Uint8Array(n);
  for (let i = 0; i < n; i++) {
    if (!kept(i)) continue;
    const x = i % width;
    const near = [x > 0 ? i - 1 : -1, x < width - 1 ? i + 1 : -1, i - width, i + width];
    if (near.some((q) => q < 0 || q >= n || outside[q])) edge[i] = 1;
  }
  return edge;
}

/**
 * One slice of `v` at `fraction` (0–1) through it, as rows top to bottom: superior or anterior
 * up, the subject's right on the right.
 */
export function slice(v: Volume, plane: Plane, fraction: number): { width: number; height: number; values: Float32Array; aspect: number } {
  const [nx, ny, nz] = v.dims;
  const at = (n: number) => Math.min(n - 1, Math.max(0, Math.round(fraction * (n - 1))));
  const value = (x: number, y: number, z: number) => v.data[x + nx * (y + ny * z)];
  if (plane === "axial") {
    const z = at(nz);
    const values = new Float32Array(nx * ny);
    for (let r = 0; r < ny; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = value(c, ny - 1 - r, z);
    return { width: nx, height: ny, values, aspect: v.pixdim[1] / v.pixdim[0] };
  }
  if (plane === "coronal") {
    const y = at(ny);
    const values = new Float32Array(nx * nz);
    for (let r = 0; r < nz; r++) for (let c = 0; c < nx; c++) values[r * nx + c] = value(c, y, nz - 1 - r);
    return { width: nx, height: nz, values, aspect: v.pixdim[2] / v.pixdim[0] };
  }
  const x = at(nx);
  const values = new Float32Array(ny * nz);
  for (let r = 0; r < nz; r++) for (let c = 0; c < ny; c++) values[r * ny + c] = value(x, c, nz - 1 - r);
  return { width: ny, height: nz, values, aspect: v.pixdim[2] / v.pixdim[1] };
}

/**
 * A − B as a NIfTI (float32, A's header): two images on the same grid (a reconstruction's χ and
 * another's of the same run). Undefined when their grids differ or a type cannot be read.
 */
export function differenceNifti(a: Uint8Array, b: Uint8Array): Uint8Array | undefined {
  const raw = (x: Uint8Array) => (x[0] === 0x1f && x[1] === 0x8b ? gunzipSync(x) : x);
  const ra = raw(a);
  const rb = raw(b);
  const read = (r: Uint8Array) => {
    const v = new DataView(r.buffer, r.byteOffset, r.byteLength);
    const le = v.getInt32(0, true) === 348;
    const dims = [1, 2, 3].map((i) => v.getInt16(40 + 2 * i, le));
    const type = v.getInt16(70, le);
    const offset = Math.round(v.getFloat32(108, le));
    let slope = v.getFloat32(112, le);
    const inter = v.getFloat32(116, le) || 0;
    if (!slope) slope = 1;
    const n = dims[0] * dims[1] * dims[2];
    const reader = READERS[type];
    if (!reader || offset + reader[0] * n > r.byteLength) return undefined;
    const [size, get] = reader;
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = get(v, offset + i * size, le) * slope + inter;
    return { v, le, dims, offset, out };
  };
  const A = read(ra);
  const B = read(rb);
  if (!A || !B || A.dims.join() !== B.dims.join()) return undefined;
  const n = A.out.length;
  const bytes = new Uint8Array(A.offset + 4 * n);
  bytes.set(ra.subarray(0, A.offset));
  const h = new DataView(bytes.buffer);
  h.setInt16(70, 16, A.le);
  h.setInt16(72, 32, A.le);
  h.setFloat32(112, 1, A.le);
  h.setFloat32(116, 0, A.le);
  for (let i = 0; i < n; i++) {
    const d = A.out[i] - B.out[i];
    h.setFloat32(A.offset + 4 * i, Number.isFinite(d) ? d : 0, A.le);
  }
  return bytes;
}
