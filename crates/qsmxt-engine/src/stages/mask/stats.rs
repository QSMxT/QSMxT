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

/// The size and shape of `mask` on a grid of `dims` voxels of `voxel_size` mm; an error when the
/// mask is not that grid's size.
pub fn mask_stats(mask: &[u8], dims: (usize, usize, usize), voxel_size: (f64, f64, f64)) -> Result<MaskStats, String> {
    let (nx, ny, nz) = dims;
    let slice = nx * ny;
    let pieces = qsm_core::utils::connected::mask_components(mask, dims).map_err(|e| e.to_string())?;
    let voxels = mask.iter().filter(|&&m| m != 0).count();
    let slices = (0..nz).map(|z| mask[z * slice..(z + 1) * slice].iter().filter(|&&m| m != 0).count()).collect();
    Ok(MaskStats {
        voxels,
        volume_ml: voxels as f64 * voxel_size.0 * voxel_size.1 * voxel_size.2 / 1000.0,
        fraction: voxels as f64 / mask.len().max(1) as f64,
        islands: pieces.pieces.len(),
        largest_island: pieces.pieces.iter().copied().max().unwrap_or(0),
        holes: pieces.holes.len(),
        hole_voxels: pieces.holes.iter().sum(),
        slices,
        slice_voxels: slice,
    })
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
    // qsm-core's percentile thresholds, as a `threshold:percentile` step takes them.
    let pcts: Vec<f64> = (0..=1000).map(|i| i as f64 / 10.0).collect();
    let percentiles = qsm_core::utils::percentile_thresholds(image, &pcts);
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
    fn mask_stats_and_the_summary_are_wired_to_qsm_core() {
        let dims = (4, 4, 4);
        let mut mask = vec![0u8; 64];
        mask[21] = 1;
        let s = mask_stats(&mask, dims, (1.0, 1.0, 1.0)).unwrap();
        assert_eq!((s.voxels, s.islands, s.slices.len()), (1, 1, 4));
        assert!(mask_stats(&mask[..10], dims, (1.0, 1.0, 1.0)).is_err());
        let image: Vec<f64> = (0..100).map(f64::from).collect();
        let summary = image_summary(&image);
        assert_eq!((summary.counts.len(), summary.percentiles.len()), (HISTOGRAM_BINS, 1001));
        let fixed = MaskOp::Threshold { method: MaskThresholdMethod::Fixed, value: Some(12.5) };
        assert_eq!(summary.threshold(&fixed), Some(12.5));
        assert_eq!(summary.threshold(&MaskOp::Erode { iterations: 1 }), None);
    }
}
