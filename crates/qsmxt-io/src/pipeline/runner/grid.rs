//! A run's input volumes on its one grid: every echo checked against the first phase echo's
//! matrix size before anything is computed, and magnitudes stored in another voxel order
//! reordered onto it as they are read ([`QsmRun::magnitude_reorientation`]).

use std::path::Path;

use qsm_core::io::{self, NiftiData};
use qsmxt_engine::magnitude_grid::{magnitude_grid, Grid, MagnitudeGrid, Reorientation};

use crate::bids::discovery::QsmRun;
use crate::error::QsmxtError;

fn size((x, y, z): (usize, usize, usize)) -> String {
    format!("{x}x{y}x{z}")
}

/// Check every input volume of a run against the reference matrix size.
///
/// The whole run is processed on one grid, taken from the first phase echo, and that grid is
/// used to index every other volume — so an echo or a magnitude with a different matrix size
/// only surfaces much later as an out-of-bounds panic inside qsm-core (issue #184). Reading the
/// 348-byte header of each file up front is free and lets us name the file that is at fault. A
/// magnitude the run reorders onto the phase's grid is checked at the size it is reordered to.
pub(super) fn validate_run_dims(run: &QsmRun, reference: &NiftiData) -> crate::Result<()> {
    let phase0 = run.echoes[0].phase_nifti.as_path();
    let reference_dims = io::read_nifti_dims(phase0).map_err(QsmxtError::NiftiIo)?;
    let (rx, ry, rz) = reference_dims;

    // The grid comes from the loaded volume, so the header has to agree with what was read.
    if reference.data.len() != rx * ry * rz {
        return Err(QsmxtError::DimensionMismatch(format!(
            "{} declares {}x{}x{} ({} voxels) in its header but {} voxels were read",
            phase0.display(), rx, ry, rz, rx * ry * rz, reference.data.len(),
        )));
    }

    let coil_echoes = run.coils.iter().flatten().flat_map(|c| c.echoes.iter().enumerate());
    for (i, echo) in run.echoes.iter().enumerate().chain(coil_echoes) {
        let mut inputs: Vec<(&str, &Path)> = vec![("phase", echo.phase_nifti.as_path())];
        if let Some(ref mag) = echo.magnitude_nifti {
            inputs.push(("magnitude", mag.as_path()));
        }
        for (kind, path) in inputs {
            let volumes = crate::nifti::geometry::volume_count(path).map_err(QsmxtError::NiftiIo)?;
            if volumes > 1 {
                return Err(QsmxtError::DimensionMismatch(format!(
                    "echo {} {kind} ({}) holds {volumes} volumes, but each echo's {kind} must be one 3D image. \
                     A 4D image is several echoes, or several coils, in one file: convert the data with \
                     qsmxt dicom-convert, which writes one image per echo (and per coil, as coil- files), or \
                     split it into one file per echo with qsmxt nifti-convert",
                    i + 1, path.display(),
                )));
            }
            let stored = io::read_nifti_dims(path).map_err(QsmxtError::NiftiIo)?;
            let dims = match (kind, run.magnitude_reorientation) {
                ("magnitude", Some(r)) => r.dims(stored),
                _ => stored,
            };
            if dims != reference_dims {
                return Err(QsmxtError::DimensionMismatch(format!(
                    "echo {} {kind} ({}) is {} but the run is processed on the {} grid of {}. {}",
                    i + 1, path.display(), size(stored), size(reference_dims), phase0.display(),
                    mismatch_advice(run, kind),
                )));
            }
        }
    }

    Ok(())
}

/// What to do about an echo whose `kind` image is not on the run's grid.
fn mismatch_advice(run: &QsmRun, kind: &str) -> &'static str {
    match (kind, run.coils.is_some()) {
        ("phase", _) => "Every echo's phase must have the same matrix size: check that the echoes come \
                         from one acquisition and were converted together",
        (_, true) => "Coil combination needs every coil's magnitude on the phase's grid: export the coils' \
                      magnitude and phase from the same reconstruction, or combine the coils first",
        _ => "Every echo's magnitude must be on the same grid as the first echo's: check that the \
              magnitude echoes come from one acquisition and were converted together, or remove the \
              magnitude files to process the run from the phase alone",
    }
}

/// The magnitude at `path` reordered onto the grid of the phase at `phase` by `r`, after checking
/// that `r` is what puts its voxels on the phase's: each echo's own headers are compared, so an
/// echo stored otherwise than the first is refused rather than misplaced.
pub(super) fn reoriented_magnitude(path: &Path, phase: &Path, r: Reorientation) -> crate::Result<Vec<f64>> {
    let failed = |p: &Path, e: String| QsmxtError::NiftiIo(format!("{}: {e}", p.display()));
    let magnitude = io::read_nifti_file(path).map_err(|e| failed(path, e))?;
    let phase_grid = crate::nifti::geometry::read_grid(phase).map_err(QsmxtError::NiftiIo)?;
    let found = magnitude_grid(phase_grid, Grid { dims: magnitude.dims, affine: magnitude.affine });
    if found != MagnitudeGrid::Reoriented(r) {
        return Err(QsmxtError::DimensionMismatch(format!(
            "{} is not stored in the voxel order of the first echo's magnitude, which the run reorders \
             onto the phase's grid (the phase's axes are {}). Every echo's magnitude must be stored the same way: convert the \
             magnitude echoes together, or remove the magnitude files to process the run from the phase alone",
            path.display(), r.describe(),
        )));
    }
    Ok(r.apply(&magnitude.data, magnitude.dims).0)
}
