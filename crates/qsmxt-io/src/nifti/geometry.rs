//! A NIfTI file's grid (matrix size and affine) from its header alone.

use std::io::Read;
use std::path::Path;

use qsmxt_engine::magnitude_grid::Grid;

/// The size of a NIfTI-1 header, and where its voxels start in the file made from it.
const HEADER: usize = 348;
const VOX_OFFSET: usize = 352;

/// `path`'s matrix size and affine, read from its header without its voxels.
///
/// The affine is the one `qsm_core::io` gives when it loads the whole file (the sform, else the
/// qform, else the voxel size), so it agrees with every step of a run: the header is loaded as a
/// one-voxel image by that same reader.
pub fn read_grid(path: &Path) -> Result<Grid, String> {
    let mut header = [0u8; HEADER];
    let file = fs_err::File::open(path).map_err(|e| e.to_string())?;
    let gz = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    let read = if gz {
        flate2::read::MultiGzDecoder::new(file).read_exact(&mut header)
    } else {
        std::io::BufReader::new(file).read_exact(&mut header)
    };
    read.map_err(|e| format!("{}: the NIfTI header could not be read: {e}", path.display()))?;
    let dims = qsm_core::io::read_nifti_dims(path)?;
    let little = i32::from_le_bytes([header[0], header[1], header[2], header[3]]) == HEADER as i32;
    let i16_bytes = |v: i16| if little { v.to_le_bytes() } else { v.to_be_bytes() };
    let bitpix = {
        let b = [header[72], header[73]];
        if little { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) }
    };
    // One voxel: dim = [3, 1, 1, 1, 1, ...], its data right after the header.
    for (k, v) in [3i16, 1, 1, 1, 1, 1, 1, 1].into_iter().enumerate() {
        header[40 + 2 * k..42 + 2 * k].copy_from_slice(&i16_bytes(v));
    }
    let offset = VOX_OFFSET as f32;
    header[108..112].copy_from_slice(&if little { offset.to_le_bytes() } else { offset.to_be_bytes() });
    let mut one = header.to_vec();
    one.extend([0u8; VOX_OFFSET - HEADER]);
    one.extend(vec![0u8; (bitpix.max(8) / 8) as usize]);
    let nifti = qsm_core::io::load_nifti(&one).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Grid { dims, affine: nifti.affine })
}

/// How many volumes `path` holds: the product of its header's dimensions past the third (1 for a
/// 3D image), read from the header alone.
pub fn volume_count(path: &Path) -> Result<usize, String> {
    let mut header = [0u8; HEADER];
    let file = fs_err::File::open(path).map_err(|e| e.to_string())?;
    let gz = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gz"));
    let read = if gz {
        flate2::read::MultiGzDecoder::new(file).read_exact(&mut header)
    } else {
        std::io::BufReader::new(file).read_exact(&mut header)
    };
    read.map_err(|e| format!("{}: the NIfTI header could not be read: {e}", path.display()))?;
    let little = i32::from_le_bytes([header[0], header[1], header[2], header[3]]) == HEADER as i32;
    let dim = |k: usize| {
        let b = [header[40 + 2 * k], header[41 + 2 * k]];
        if little { i16::from_le_bytes(b) } else { i16::from_be_bytes(b) }
    };
    let ndim = dim(0).clamp(0, 7) as usize;
    Ok((4..=ndim).map(|k| dim(k).max(1) as usize).product())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_gives_the_affine_the_whole_file_does() {
        let dir = tempfile::tempdir().unwrap();
        let affine = [
            0.0, 0.0, 3.0, -90.0,
            0.8, 0.0, 0.0, -110.0,
            0.0, 0.8, 0.0, 70.0,
            0.0, 0.0, 0.0, 1.0,
        ];
        for name in ["a.nii", "a.nii.gz"] {
            let path = dir.path().join(name);
            let data: Vec<f64> = (0..60).map(f64::from).collect();
            qsm_core::io::save_nifti_to_file(&path, &data, (3, 4, 5), (0.8, 0.8, 3.0), &affine).unwrap();
            let grid = read_grid(&path).unwrap();
            let whole = qsm_core::io::read_nifti_file(&path).unwrap();
            assert_eq!((grid.dims, grid.affine), ((3, 4, 5), whole.affine), "{name}");
        }
    }
}
