//! Uncombined coils stored in one file: ParaVision's Enhanced MR export of a reconstruction that
//! keeps each receive coil's image puts every coil in one file, its frames one coil after another.
//! dcm2niix writes each echo of such a file as one 4D image, a volume per coil; QSMxT reads one
//! 3D image per coil, echo and part, so each volume becomes its own `coil-` image.

use fs_err as fs;
use std::path::{Path, PathBuf};

use super::convert::{dcm2niix_once, is_nifti, split_extension, Dcm2niix};

/// Convert `files`, which hold the coils `coils` one after another in their frames, with dcm2niix
/// in `work`: each 4D image dcm2niix writes with one volume per coil is taken apart into one image
/// per coil, beside a copy of its sidecar, in the order of `coils`. An image dcm2niix already
/// wrote as 3D keeps its name, and no coil. Each output comes with the coil it holds.
pub(super) fn dcm2niix_coils(
    d: &Dcm2niix, files: &[PathBuf], coils: &[Option<u32>], work: &Path, base: &str, log: &mut Vec<String>,
) -> Result<Vec<(PathBuf, Option<u32>)>, String> {
    let outputs = dcm2niix_once(d, files, &work.join("all"), base, log)?;
    let mut split: Vec<(PathBuf, Option<u32>)> = Vec::new();
    let mut whole: Vec<PathBuf> = Vec::new();
    for image in outputs.iter().filter(|p| is_nifti(p)) {
        let name = image.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let Some((stem, _)) = split_extension(name) else { continue };
        let sidecar = image.with_file_name(format!("{stem}.json"));
        let bytes = fs::read(image).map_err(|e| e.to_string())?;
        let (data, (nx, ny, nz, nt), voxel, affine) =
            qsm_core::io::load_nifti_4d(&bytes).map_err(|e| format!("{name}: {e}"))?;
        drop(bytes);
        if nt == 1 {
            whole.push(image.clone());
            whole.extend(sidecar.exists().then_some(sidecar));
            continue;
        }
        if nt != coils.len() {
            return Err(format!(
                "{name} holds {nt} volumes, but the series' frames come from {} coils",
                coils.len()
            ));
        }
        let n = nx * ny * nz;
        for (k, &coil) in coils.iter().enumerate() {
            let dir = work.join(format!("coil{}", k + 1));
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let dest = dir.join(name);
            crate::nifti::write::write_volume(&dest, &data[k * n..(k + 1) * n], (nx, ny, nz), voxel, &affine)
                .map_err(|e| e.to_string())?;
            split.push((dest, coil));
            if sidecar.exists() {
                let json = dir.join(format!("{stem}.json"));
                fs::copy(&sidecar, &json).map_err(|e| e.to_string())?;
                split.push((json, coil));
            }
        }
    }
    if !split.is_empty() {
        log.push(format!("  Took the {} coils apart: one image per coil and echo", coils.len()));
    }
    split.extend(whole.into_iter().map(|p| (p, None)));
    Ok(split)
}
