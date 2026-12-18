//! The deep-learning networks' memory: their own need on the grid they run on.

use super::*;

/// What a deep-learning network needs besides its activations, and its activations measured
/// where qsm-core has no figure.
pub(super) struct Net {
    /// Registry id (`qsm_core::models`), for qsm-core's per-tile cost.
    pub(super) id: &'static str,
    /// Bytes per voxel of the volume (input, output, the tiles' blending), whole-volume and native.
    pub(super) per_voxel: u64,
    /// Bytes held once (the parsed model, for the networks that parse it once).
    pub(super) fixed: u64,
    /// Activation bytes per voxel of the volume, whole-volume.
    pub(super) whole: u64,
    /// Bytes per patch voxel of one tile natively, counted by allocation (qsm-core's per-tile
    /// figure is the WASM heap's, fragmentation included, and over-counts a native run).
    pub(super) native_tile: u64,
    /// Bytes per voxel of the volume of a tiled run in a browser, and bytes it holds once
    /// whatever the number of tiles (its plan and full-volume buffers), besides qsm-core's
    /// per-tile figure, which leaves them out. Fitted to the WASM harness's tiled runs.
    pub(super) browser_per_voxel: u64,
    pub(super) once: u64,
    /// Bytes each pool thread not running a tile of its own adds in a browser: a network whose
    /// per-patch work is itself parallel lends it to the idle threads, and each holds its own
    /// buffers. NeXtQSM (its whole VarNet unroll runs inside every patch), measured on the example
    /// with its 2 tiles in flight: 0.96 GB of heap with a 1-thread pool, 1.50 GB with 3 and
    /// 2.38 GB with 5, so about 0.44 GB for each thread beyond the tiles. The others: none seen.
    pub(super) browser_per_helper: u64,
}

/// A deep-learning network's own need.
///
/// - Whole volume: `per_voxel` and `whole` bytes per voxel of the volume, plus `fixed`.
/// - Tiled (`inversion.tile_size`) in a browser: qsm-core's figure for one tile of this network
///   (`ModelSpec::tile_cost`, `inversion::tile_bytes`) times qsm-core's count of tiles in flight
///   (`inversion::wasm_tiles_in_flight`: the pool, up to what fits its tile budget), plus
///   `browser_per_voxel` over the volume, `fixed` and `once`, plus `browser_per_helper` for each
///   pool thread beyond the tiles in flight.
/// - Tiled natively: one tile per thread at `native_tile` bytes per patch voxel, plus
///   `per_voxel` and `fixed`.
///
/// Never more tiles in flight than there are tiles. The weights themselves are counted by the
/// host: read in the step natively, held for the whole run in a browser.
pub(super) fn dl_need(s: &Scan, config: &PipelineConfig, net: Net) -> u64 {
    // On anisotropic voxels the networks `inversion.dl_isotropic` applies to run on QSM.rs's
    // isotropic grid (twice the voxels at 1x1x2 mm): their need on that grid, plus the input and
    // the output on the acquired grid.
    match isotropic_scan(s, config, net.id) {
        Some(iso) => dl_need_on_grid(&iso, config, net) + 2 * F64 * s.n,
        None => dl_need_on_grid(s, config, net),
    }
}

/// The scan on the isotropic grid network `id` runs on, when it takes `inversion.dl_isotropic`,
/// that is on and the voxels are anisotropic (QSM.rs's `IsotropicPlan`). `None` when the voxel
/// size is not known.
fn isotropic_scan(s: &Scan, config: &PipelineConfig, id: &str) -> Option<Scan> {
    let takes = QsmAlgorithm::ALL.iter().any(|a| a.takes_dl_isotropic() && a.as_str() == id)
        || BfAlgorithm::ALL.iter().any(|a| a.takes_dl_isotropic() && a.as_str() == id);
    let (a, b, c) = s.voxel.filter(|_| takes)?;
    let grid = qsm_core::grid::Grid::new(s.dims[0], s.dims[1], s.dims[2], a, b, c);
    let (x, y, z) = qsm_core::utils::IsotropicPlan::new(&grid, config.dl_isotropic())?.grid().dims;
    Some(Scan { dims: [x, y, z], n: x as u64 * y as u64 * z as u64, ..*s })
}

/// A network's need on the grid of `s` (see [`dl_need`]).
fn dl_need_on_grid(s: &Scan, config: &PipelineConfig, net: Net) -> u64 {
    use qsm_core::inversion::{tile_bytes, wasm_tiles_in_flight, TileConfig};
    let cost = qsm_core::models::find_model(net.id).and_then(|m| m.tile_cost());
    match (config.dl_tile(), cost) {
        (Some((core, halo)), Some(cost)) => {
            let cfg = TileConfig { core, halo };
            let tiles: u64 = s.dims.iter().map(|&d| d.div_ceil(core.max(1)) as u64).product();
            match s.host {
                Host::Browser => {
                    // A browser's rayon pool has one worker more than the threads it is given
                    // (measured: xQSM and LPCNN on 4 threads hold five tiles), and qsm-core caps
                    // the tiles in flight at the pool.
                    let pool = s.threads as usize + usize::from(s.threads > 1);
                    let in_flight = (wasm_tiles_in_flight(&cfg, &cost, pool) as u64).min(tiles).max(1);
                    let helpers = (pool as u64).saturating_sub(in_flight);
                    s.v(net.browser_per_voxel) + net.fixed + net.once + in_flight * tile_bytes(&cfg, &cost)
                        + helpers * net.browser_per_helper
                }
                Host::Native => {
                    let patch = ((core + 2 * halo) as u64).saturating_pow(3).min(s.n);
                    s.v(net.per_voxel) + net.fixed + s.threads.min(tiles).max(1) * patch * net.native_tile
                }
            }
        }
        _ => s.v(net.per_voxel) + net.fixed + s.n * net.whole,
    }
}
