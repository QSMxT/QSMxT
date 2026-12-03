//! `qsmxt web`'s slices: one 2D slice of a volume for the page's tiles (the results and dataset
//! grids), cut here so the page never downloads or holds whole volumes for them. Volumes read
//! here are kept a few at a time (RAS-ordered, as the page orders them), with their mask's box.
//!
//! `GET /api/slice?path=…&plane=axial|coronal|sagittal&fraction=0.5[&mask=…][&outline=1]`: the
//! slice through the mask's centre (else the middle), moved by `fraction` through the volume, as
//! JSON: `width`, `height`, `aspect`, `index`, `crop` (the mask's box with a 5% margin, else the
//! whole slice), `values` (float32, little-endian, base64) and, with `outline`, `mask` (the mask's
//! slice, one byte a pixel, base64). The page's `sliceAt` orientation: rows top to bottom
//! (superior or anterior up), the subject's right on the right.

use std::io::Read;
use std::path::Path;
use std::sync::Mutex;

use super::*;

/// A volume as the page reads it (nifti.ts `readNifti`): RAS-ordered voxels, scaled.
struct Vol {
    dims: [usize; 3],
    pixdim: [f32; 3],
    data: Vec<f32>,
}

/// Volumes kept read (the most recently used), with their non-zero box and centre.
const KEEP: usize = 6;

/// Reads one voxel (its bytes, little-endian or not).
type Reader = fn(&[u8], bool) -> f32;
/// A volume's non-zero box (min, max) and centre, RAS voxel indices.
type Extent = ([usize; 3], [usize; 3], [f64; 3]);
/// A slice: its values, width, height, aspect, and where a voxel lands in it.
type Slice = (Vec<f32>, usize, usize, f32, Box<dyn Fn([usize; 3]) -> (usize, usize)>);

struct Cached {
    path: std::path::PathBuf,
    mtime: u64,
    vol: std::sync::Arc<Vol>,
    extent: Option<Extent>,
}

static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

fn read_vol(path: &Path) -> Result<Vol, String> {
    let mut raw = Vec::new();
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if path.extension().is_some_and(|x| x == "gz") {
        flate2::read::GzDecoder::new(f).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    } else {
        std::io::BufReader::new(f).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    }
    let i32_at = |o: usize, le: bool| raw.get(o..o + 4).map(|b| { let a = [b[0], b[1], b[2], b[3]]; if le { i32::from_le_bytes(a) } else { i32::from_be_bytes(a) } });
    let le = matches!(i32_at(0, true), Some(348 | 540));
    if !le && !matches!(i32_at(0, false), Some(348 | 540)) {
        return Err("not a NIfTI file".into());
    }
    let two = i32_at(0, le) == Some(540);
    let rd = |o: usize, n: usize| -> &[u8] { raw.get(o..o + n).unwrap_or(&[0; 8][..n]) };
    let i16v = |o: usize| { let b = rd(o, 2); if le { i16::from_le_bytes([b[0], b[1]]) } else { i16::from_be_bytes([b[0], b[1]]) } };
    let i64v = |o: usize| { let b: [u8; 8] = rd(o, 8).try_into().unwrap_or([0; 8]); if le { i64::from_le_bytes(b) } else { i64::from_be_bytes(b) } };
    let f32v = |o: usize| { let b = rd(o, 4); let a = [b[0], b[1], b[2], b[3]]; if le { f32::from_le_bytes(a) } else { f32::from_be_bytes(a) } };
    let f64v = |o: usize| { let b: [u8; 8] = rd(o, 8).try_into().unwrap_or([0; 8]); if le { f64::from_le_bytes(b) } else { f64::from_be_bytes(b) } };
    let dim = |i: usize| -> usize { (if two { i64v(16 + 8 * i) } else { i64::from(i16v(40 + 2 * i)) }).max(1) as usize };
    let n = [dim(1), dim(2), dim(3)];
    let datatype = if two { i16v(12) } else { i16v(70) };
    let pix = |i: usize| -> f32 { let p = if two { f64v(104 + 8 * i) as f32 } else { f32v(76 + 4 * i) }; if p.abs() > 0.0 { p.abs() } else { 1.0 } };
    let vox_offset = if two { i64v(168) as usize } else { f32v(108) as usize };
    let mut slope = if two { f64v(176) as f32 } else { f32v(112) };
    let inter = if two { f64v(184) as f32 } else { f32v(116) };
    if slope == 0.0 || !slope.is_finite() {
        slope = 1.0;
    }
    let sform = if two { i64::from(i32_at(348, le).unwrap_or(0)) } else { i64::from(i16v(254)) };
    let srow = |r: usize, c: usize| -> f64 { if two { f64v(400 + 32 * r + 8 * c) } else { f64::from(f32v(280 + 16 * r + 4 * c)) } };
    let mut perm = [0usize, 1, 2];
    let mut flip = [false; 3];
    if sform > 0 {
        let mut used = [false; 3];
        for i in 0..3 {
            let mut best = 0;
            let mut best_v = -1.0;
            for (a, u) in used.iter().enumerate() {
                if !u && srow(a, i).abs() > best_v {
                    best = a;
                    best_v = srow(a, i).abs();
                }
            }
            used[best] = true;
            perm[i] = best;
            flip[i] = srow(best, i) < 0.0;
        }
    }
    let (bytes, get): (usize, Reader) = match datatype {
        2 => (1, |b, _| f32::from(b[0])),
        256 => (1, |b, _| f32::from(b[0] as i8)),
        4 => (2, |b, le| f32::from(if le { i16::from_le_bytes([b[0], b[1]]) } else { i16::from_be_bytes([b[0], b[1]]) })),
        512 => (2, |b, le| f32::from(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })),
        8 => (4, |b, le| (if le { i32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { i32::from_be_bytes([b[0], b[1], b[2], b[3]]) }) as f32),
        768 => (4, |b, le| (if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }) as f32),
        16 => (4, |b, le| if le { f32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { f32::from_be_bytes([b[0], b[1], b[2], b[3]]) }),
        64 => (8, |b, le| { let a: [u8; 8] = b[..8].try_into().unwrap_or([0; 8]); (if le { f64::from_le_bytes(a) } else { f64::from_be_bytes(a) }) as f32 }),
        other => return Err(format!("NIfTI datatype {other} is not read here")),
    };
    let mut dims = [0usize; 3];
    let mut pixdim = [1.0f32; 3];
    for i in 0..3 {
        dims[perm[i]] = n[i];
        pixdim[perm[i]] = pix(i + 1);
    }
    let start = if vox_offset > 0 { vox_offset } else if two { 544 } else { 352 };
    let stride = [1, dims[0], dims[0] * dims[1]];
    let mut data = vec![0f32; dims[0] * dims[1] * dims[2]];
    let mut o = start;
    for k in 0..n[2] {
        for j in 0..n[1] {
            for i in 0..n[0] {
                let place = |ax: usize, c: usize| (if flip[ax] { n[ax] - 1 - c } else { c }) * stride[perm[ax]];
                let v = raw.get(o..o + bytes).map_or(0.0, |b| get(b, le) * slope + inter);
                data[place(0, i) + place(1, j) + place(2, k)] = v;
                o += bytes;
            }
        }
    }
    Ok(Vol { dims, pixdim, data })
}

fn extent(v: &Vol) -> Option<Extent> {
    let [nx, ny, nz] = v.dims;
    let (mut min, mut max, mut sum, mut n) = ([nx, ny, nz], [0usize; 3], [0f64; 3], 0u64);
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                if v.data[x + nx * (y + ny * z)] > 0.0 {
                    let c = [x, y, z];
                    for a in 0..3 {
                        min[a] = min[a].min(c[a]);
                        max[a] = max[a].max(c[a]);
                        sum[a] += c[a] as f64;
                    }
                    n += 1;
                }
            }
        }
    }
    (n > 0).then(|| (min, max, sum.map(|s| s / n as f64)))
}

/// A volume (and its non-zero box), from the cache or read now.
fn volume(path: &Path) -> Result<(std::sync::Arc<Vol>, Option<Extent>), String> {
    let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
    {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = cache.iter().position(|c| c.path == path && c.mtime == mtime) {
            let c = cache.remove(i);
            let out = (c.vol.clone(), c.extent);
            cache.push(c);
            return Ok(out);
        }
    }
    let vol = std::sync::Arc::new(read_vol(path)?);
    let ext = extent(&vol);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.push(Cached { path: path.to_path_buf(), mtime, vol: vol.clone(), extent: ext });
    while cache.len() > KEEP {
        cache.remove(0);
    }
    Ok((vol, ext))
}

/// The page's `sliceAt`: values, width, height, aspect, and where a voxel lands.
fn slice_at(v: &Vol, plane: &str, index: usize) -> Slice {
    let [nx, ny, nz] = v.dims;
    let at = |x: usize, y: usize, z: usize| v.data[x + nx * (y + ny * z)];
    match plane {
        "coronal" => {
            let y = index.min(ny - 1);
            let mut out = vec![0f32; nx * nz];
            for r in 0..nz {
                for c in 0..nx {
                    out[r * nx + c] = at(c, y, nz - 1 - r);
                }
            }
            (out, nx, nz, v.pixdim[2] / v.pixdim[0], Box::new(move |p| (p[0], nz - 1 - p[2])))
        }
        "sagittal" => {
            let x = index.min(nx - 1);
            let mut out = vec![0f32; ny * nz];
            for r in 0..nz {
                for c in 0..ny {
                    out[r * ny + c] = at(x, c, nz - 1 - r);
                }
            }
            (out, ny, nz, v.pixdim[2] / v.pixdim[1], Box::new(move |p| (p[1], nz - 1 - p[2])))
        }
        _ => {
            let z = index.min(nz - 1);
            let mut out = vec![0f32; nx * ny];
            for r in 0..ny {
                for c in 0..nx {
                    out[r * nx + c] = at(c, ny - 1 - r, z);
                }
            }
            (out, nx, ny, v.pixdim[1] / v.pixdim[0], Box::new(move |p| (p[0], ny - 1 - p[1])))
        }
    }
}

#[derive(serde::Deserialize)]
pub(super) struct SliceQuery {
    path: String,
    #[serde(default)]
    plane: String,
    #[serde(default)]
    fraction: Option<f64>,
    #[serde(default)]
    mask: Option<String>,
    #[serde(default)]
    outline: Option<u8>,
}

pub(super) async fn slice(State(s): State<Shared>, Query(q): Query<SliceQuery>) -> Response {
    let check = |page: &str| -> Result<std::path::PathBuf, (StatusCode, String)> {
        let p = s.native(page).map_err(|e| (StatusCode::FORBIDDEN, e))?;
        s.policy.readable(page, false).map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))?;
        Ok(p)
    };
    let (image, mask) = match (check(&q.path), q.mask.as_deref().map(check).transpose()) {
        (Ok(i), Ok(m)) => (i, m),
        (Err(e), _) | (_, Err(e)) => return e.into_response(),
    };
    s.policy.record("page", "slice", &q.path, "");
    let plane = if q.plane.is_empty() { "axial".to_string() } else { q.plane.clone() };
    let fraction = q.fraction.unwrap_or(0.5);
    let outline = q.outline == Some(1);
    let result = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let (vol, own_extent) = volume(&image)?;
        let masked = match &mask {
            Some(m) => volume(m).ok().filter(|(mv, _)| mv.dims == vol.dims),
            None => None,
        };
        let ext = masked.as_ref().and_then(|(_, e)| *e);
        let axis = match plane.as_str() { "sagittal" => 0, "coronal" => 1, _ => 2 };
        let n = vol.dims[axis] as f64;
        let centre = ext.map_or((n - 1.0) / 2.0, |e| e.2[axis]);
        let index = (centre + (fraction - 0.5) * n).round().clamp(0.0, n - 1.0) as usize;
        let (values, width, height, aspect, place) = slice_at(&vol, &plane, index);
        let mut crop = [0, 0, width - 1, height - 1];
        if let Some((min, max, _)) = ext {
            let (a, b) = (place(min), place(max));
            let (mut c0, mut c1, mut r0, mut r1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
            let mc = ((c1 - c0 + 1) as f64 * 0.05).round() as usize;
            let mr = ((r1 - r0 + 1) as f64 * 0.05).round() as usize;
            c0 = c0.saturating_sub(mc);
            r0 = r0.saturating_sub(mr);
            c1 = (c1 + mc).min(width - 1);
            r1 = (r1 + mr).min(height - 1);
            crop = [c0, r0, c1, r1];
        }
        let _ = own_extent;
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut out = json!({
            "width": width, "height": height, "aspect": aspect, "index": index, "crop": crop,
            "values": base64::engine::general_purpose::STANDARD.encode(bytes),
        });
        if outline {
            if let Some((mv, _)) = &masked {
                let (mvals, ..) = slice_at(mv, &plane, index);
                let m: Vec<u8> = mvals.iter().map(|v| u8::from(*v > 0.0)).collect();
                out["mask"] = base64::engine::general_purpose::STANDARD.encode(m).into();
            }
        }
        Ok(out)
    }).await;
    match result {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub(super) struct MeanQuery {
    path: String,
    mask: String,
}

/// `GET /api/mean?path=…&mask=…`: an image's mean within a mask (its voxels above zero, finite
/// values only), as JSON `{ "mean": …, "n": … }` (the results table's mean χ within the brain
/// mask). Both volumes are read once and kept, as slices' are.
pub(super) async fn mean(State(s): State<Shared>, Query(q): Query<MeanQuery>) -> Response {
    let check = |page: &str| -> Result<std::path::PathBuf, (StatusCode, String)> {
        let p = s.native(page).map_err(|e| (StatusCode::FORBIDDEN, e))?;
        s.policy.readable(page, false).map_err(|e| (StatusCode::FORBIDDEN, e.to_string()))?;
        Ok(p)
    };
    let (image, mask) = match (check(&q.path), check(&q.mask)) {
        (Ok(i), Ok(m)) => (i, m),
        (Err(e), _) | (_, Err(e)) => return e.into_response(),
    };
    s.policy.record("page", "mean", &q.path, "");
    let result = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let (vol, _) = volume(&image)?;
        let (m, _) = volume(&mask)?;
        if m.dims != vol.dims {
            return Err("the mask's grid differs from the image's".into());
        }
        let (sum, n) = vol.data.iter().zip(&m.data).filter(|(v, w)| **w > 0.0 && v.is_finite()).fold((0f64, 0usize), |(s, n), (v, _)| (s + f64::from(*v), n + 1));
        Ok(json!({ "mean": if n > 0 { sum / n as f64 } else { f64::NAN }, "n": n }))
    }).await;
    match result {
        Ok(Ok(v)) => axum::Json(v).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}
