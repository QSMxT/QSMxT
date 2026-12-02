//! What a front end shows about a mask while it is being designed: its size, how much of each
//! slice it covers, how many separate pieces and enclosed holes it has, and the image its
//! threshold reads, as a histogram and the values at its percentiles. Region statistics only:
//! nothing here changes a mask.

use serde::Serialize;

use crate::masking::{MaskOp, MaskThresholdMethod};

/// A mask's size and shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MaskStats {
    /// Voxels in the mask.
    pub voxels: usize,
    /// Its volume, in mL (cm³).
    pub volume_ml: f64,
    /// The fraction of the field of view it covers.
    pub fraction: f64,
    /// Separate pieces of the mask, 26-connected (as `largest-component` counts them).
    pub islands: usize,
    /// Voxels in the largest piece.
    pub largest_island: usize,
    /// Pieces of the background the mask encloses (6-connected, not reaching the edge of the
    /// field of view): what `imfill` would fill.
    pub holes: usize,
    /// Voxels in those holes.
    pub hole_voxels: usize,
    /// Mask voxels in each slice along the third axis.
    pub slices: Vec<usize>,
    /// Voxels in one such slice.
    pub slice_voxels: usize,
}

/// The size and shape of `mask` on a grid of `dims` voxels of `voxel_size` mm.
pub fn mask_stats(mask: &[u8], dims: (usize, usize, usize), voxel_size: (f64, f64, f64)) -> MaskStats {
    let (nx, ny, nz) = dims;
    let slice = nx * ny;
    let voxels = mask.iter().filter(|&&m| m != 0).count();
    let slices = (0..nz).map(|z| mask[z * slice..(z + 1) * slice].iter().filter(|&&m| m != 0).count()).collect();
    let islands = components(mask, dims, true, true);
    let holes: Vec<Piece> = components(mask, dims, false, false).into_iter().filter(|p| !p.touches_edge).collect();
    MaskStats {
        voxels,
        volume_ml: voxels as f64 * voxel_size.0 * voxel_size.1 * voxel_size.2 / 1000.0,
        fraction: voxels as f64 / mask.len().max(1) as f64,
        islands: islands.len(),
        largest_island: islands.iter().map(|p| p.voxels).max().unwrap_or(0),
        holes: holes.len(),
        hole_voxels: holes.iter().map(|p| p.voxels).sum(),
        slices,
        slice_voxels: slice,
    }
}

struct Piece {
    voxels: usize,
    touches_edge: bool,
}

/// The connected pieces of the voxels where `(mask != 0) == inside`, with 26 neighbours when
/// `full`, else the 6 face neighbours.
fn components(mask: &[u8], dims: (usize, usize, usize), inside: bool, full: bool) -> Vec<Piece> {
    let (nx, ny, nz) = dims;
    let nxy = nx * ny;
    let wanted = |i: usize| (mask[i] != 0) == inside;
    let mut seen = vec![false; mask.len()];
    let mut stack = Vec::new();
    let mut pieces = Vec::new();
    for seed in 0..mask.len() {
        if seen[seed] || !wanted(seed) {
            continue;
        }
        seen[seed] = true;
        stack.push(seed);
        let mut piece = Piece { voxels: 0, touches_edge: false };
        while let Some(i) = stack.pop() {
            piece.voxels += 1;
            let (x, y, z) = (i % nx, (i / nx) % ny, i / nxy);
            piece.touches_edge |= x == 0 || y == 0 || z == 0 || x + 1 == nx || y + 1 == ny || z + 1 == nz;
            let mut visit = |j: usize| {
                if !seen[j] && wanted(j) {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if full {
                for zz in z.saturating_sub(1)..(z + 2).min(nz) {
                    for yy in y.saturating_sub(1)..(y + 2).min(ny) {
                        for xx in x.saturating_sub(1)..(x + 2).min(nx) {
                            visit(xx + yy * nx + zz * nxy);
                        }
                    }
                }
            } else {
                if x > 0 { visit(i - 1); }
                if x + 1 < nx { visit(i + 1); }
                if y > 0 { visit(i - nx); }
                if y + 1 < ny { visit(i + nx); }
                if z > 0 { visit(i - nxy); }
                if z + 1 < nz { visit(i + nxy); }
            }
        }
        pieces.push(piece);
    }
    pieces
}

/// An image a mask section thresholds, summarised for a threshold control.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImageSummary {
    /// Its smallest and largest finite values.
    pub min: f64,
    pub max: f64,
    /// The histogram's range: the smallest value to the 99.9th percentile, so a few bright
    /// voxels do not squeeze the rest into the first bins. Values above it count in the last bin.
    pub low: f64,
    pub high: f64,
    /// Voxels in each of [`HISTOGRAM_BINS`] equal bins over `low..high`.
    pub counts: Vec<u64>,
    /// The threshold a `threshold:percentile` step uses at 0, 0.1, …, 100 (every tenth of a
    /// percent): the value at that rank among the positive values.
    pub percentiles: Vec<f64>,
    /// Otsu's threshold, as a `threshold:otsu` step computes it.
    pub otsu: f64,
}

/// Bins in [`ImageSummary::counts`].
pub const HISTOGRAM_BINS: usize = 256;

/// `image` summarised for a threshold control.
pub fn image_summary(image: &[f64]) -> ImageSummary {
    let mut finite: Vec<f64> = image.iter().copied().filter(|v| v.is_finite()).collect();
    finite.sort_by(f64::total_cmp);
    let (min, max) = (finite.first().copied().unwrap_or(0.0), finite.last().copied().unwrap_or(0.0));
    let at = |sorted: &[f64], fraction: f64| {
        sorted.get(((sorted.len() as f64 * fraction) as usize).min(sorted.len().saturating_sub(1))).copied().unwrap_or(0.0)
    };
    let low = min;
    let high = Some(at(&finite, 0.999)).filter(|&h| h > low).unwrap_or(max);
    let mut counts = vec![0u64; HISTOGRAM_BINS];
    let width = (high - low).max(f64::MIN_POSITIVE);
    for &v in &finite {
        let bin = (((v - low) / width) * HISTOGRAM_BINS as f64) as usize;
        counts[bin.min(HISTOGRAM_BINS - 1)] += 1;
    }
    // qsm-core's percentile threshold (`pipeline::apply_mask_ops`): the positive finite values,
    // sorted, at index ⌊n · p⌋.
    let positive = &finite[finite.partition_point(|&v| v <= 0.0)..];
    let percentiles = (0..=1000).map(|i| at(positive, i as f64 / 1000.0)).collect();
    ImageSummary { min, max, low, high, counts, percentiles, otsu: qsm_core::utils::otsu_threshold(image, 256) }
}

impl ImageSummary {
    /// The value a threshold step keeps voxels above, when it is one whose value does not depend
    /// on the slice (Otsu, fixed, percentile); `None` for anything else.
    pub fn threshold(&self, op: &MaskOp) -> Option<f64> {
        match op {
            MaskOp::Threshold { method: MaskThresholdMethod::Otsu, .. } => Some(self.otsu),
            MaskOp::Threshold { method: m @ MaskThresholdMethod::Fixed, value } => value.or(m.default_value()),
            MaskOp::Threshold { method: m @ MaskThresholdMethod::Percentile, value } => {
                let p = value.or(m.default_value())?.clamp(0.0, 100.0);
                self.percentiles.get((p * 10.0).round() as usize).copied()
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_with_two_pieces_and_a_hole_is_counted_as_such() {
        // A 5×5×5 cube with its centre out, and one voxel apart in a corner.
        let dims = (9, 9, 9);
        let mut mask = vec![0u8; 729];
        let at = |x: usize, y: usize, z: usize| x + 9 * y + 81 * z;
        for z in 1..6 { for y in 1..6 { for x in 1..6 { mask[at(x, y, z)] = 1; } } }
        mask[at(3, 3, 3)] = 0;
        mask[at(8, 8, 8)] = 1;
        let s = mask_stats(&mask, dims, (2.0, 2.0, 2.0));
        assert_eq!((s.voxels, s.islands, s.largest_island, s.holes, s.hole_voxels), (125, 2, 124, 1, 1));
        assert_eq!(s.volume_ml, 1.0);
        assert_eq!(s.slices.len(), 9);
        assert_eq!(s.slices[3], 24);
    }

    #[test]
    fn the_summary_gives_the_threshold_each_method_would_use() {
        let image: Vec<f64> = (0..1000).map(f64::from).collect();
        let s = image_summary(&image);
        assert_eq!((s.min, s.max, s.counts.len(), s.counts.iter().sum::<u64>()), (0.0, 999.0, HISTOGRAM_BINS, 1000));
        let percentile = MaskOp::Threshold { method: MaskThresholdMethod::Percentile, value: Some(50.0) };
        // The 999 positive values, at index ⌊999 · 0.5⌋.
        assert_eq!(s.threshold(&percentile), Some(500.0));
        let fixed = MaskOp::Threshold { method: MaskThresholdMethod::Fixed, value: Some(12.5) };
        assert_eq!(s.threshold(&fixed), Some(12.5));
        assert_eq!(s.threshold(&MaskOp::Erode { iterations: 1 }), None);
    }
}
