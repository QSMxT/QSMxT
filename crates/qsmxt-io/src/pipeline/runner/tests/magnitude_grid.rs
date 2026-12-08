//! Magnitude images stored on the phase's grid in another voxel order, and on another grid.
//!
//! Some exports (Bruker reconstructions of one scan) store the magnitude with its axes in another
//! order or direction than the phase, with affines that place each voxel where the phase's is: the
//! run reorders it onto the phase's grid as it reads it. A magnitude on another grid altogether is
//! not used, and the run is processed from the phase alone.

use crate::bids::discovery::{discover_runs, DiscoveryFilter};
use crate::pipeline::runner::*;
use crate::testutils;
use qsmxt_engine::magnitude_grid::Reorientation;
use qsmxt_engine::record::{Choice, Topic};

/// TKD, Laplacian unwrapping and an Otsu threshold of the magnitude: the magnitude decides the
/// mask, so a magnitude read in the wrong voxel order would change χ.
fn config() -> PipelineConfig {
    use qsmxt_engine::masking::{MaskOp, MaskSection, MaskThresholdMethod, MaskingInput};
    let mut config = PipelineConfig::default();
    config.inversion.algorithm = QsmAlgorithm::Tkd;
    config.field_mapping.unwrapping_algorithm = qsmxt_engine::UnwrappingAlgorithm::Laplacian;
    config.masking.sections = vec![MaskSection {
        input: MaskingInput::Magnitude,
        generator: MaskOp::Threshold { method: MaskThresholdMethod::Otsu, value: None },
        refinements: vec![],
    }];
    config.bg_removal.vsharp.max_radius = 3.0;
    config
}

/// The magnitude files of the dataset at `bids`.
fn magnitudes(bids: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = glob::glob(&format!("{}/sub-1/anat/*part-mag*.nii", bids.display()))
        .unwrap().flatten().collect();
    files.sort();
    files
}

/// Rewrite the volume at `path` with its voxels stored so that `r` puts them back: the same grid
/// in another voxel order, its affine placing every voxel where it was.
fn store_reordered(path: &Path, r: Reorientation) {
    let nd = qsm_core::io::read_nifti_file(path).unwrap();
    let (inv_perm, inv_flip) = qsm_core::geometry::invert_alignment(r.perm, r.flip);
    let (data, dims) = qsm_core::geometry::reorient(&nd.data, nd.dims, inv_perm, inv_flip);
    let d = [nd.dims.0, nd.dims.1, nd.dims.2];
    let mut affine = nd.affine;
    for j in 0..3 {
        let i = inv_perm[j];
        let sign = if r.flip[i] { -1.0 } else { 1.0 };
        for k in 0..3 {
            affine[4 * k + j] = sign * nd.affine[4 * k + i];
        }
    }
    // The first stored voxel is the far end of each reversed axis.
    let mut origin = [nd.affine[3], nd.affine[7], nd.affine[11]];
    for i in (0..3).filter(|&i| r.flip[i]) {
        for k in 0..3 {
            origin[k] += (d[i] - 1) as f64 * nd.affine[4 * k + i];
        }
    }
    for k in 0..3 {
        affine[4 * k + 3] = origin[k];
    }
    let voxel = qsm_core::geometry::voxel_sizes_from_affine(&affine);
    qsm_core::io::save_nifti_to_file(path, &data, dims, voxel, &affine).unwrap();
}

fn run_on(bids: &Path, out: &Path, config: &PipelineConfig) -> (QsmRun, DerivativeOutputs) {
    let run = discover_runs(bids, &DiscoveryFilter::default()).unwrap().remove(0);
    let output = DerivativeOutputs::new(out);
    run_pipeline_cached(&run, config, &output, true, &|_| {}).unwrap();
    (run, output)
}

/// A magnitude stored with its axes swapped and reversed is reordered onto the phase's grid as it
/// is read: the run gives the same χ, bit for bit, as from the magnitude as it was.
#[test]
fn a_magnitude_in_another_voxel_order_gives_the_same_chi() {
    let dir = tempfile::tempdir().unwrap();
    let plain = testutils::create_multi_echo_bids(&dir.path().join("plain"));
    let reordered = testutils::create_multi_echo_bids(&dir.path().join("reordered"));
    let r = Reorientation { perm: [0, 2, 1], flip: [true, false, true] };
    for f in magnitudes(&reordered) {
        store_reordered(&f, r);
    }
    let (plain_run, plain_out) = run_on(&plain, &dir.path().join("plain-out"), &config());
    let (run, out) = run_on(&reordered, &dir.path().join("reordered-out"), &config());
    assert_eq!((run.magnitude_reorientation, run.has_magnitude), (Some(r), true));
    assert!(plain_run.magnitude_reorientation.is_none());
    let chi = |o: &DerivativeOutputs, run: &QsmRun| load_volume(&o.qsm_path(&run.key)).unwrap();
    assert_eq!(chi(&out, &run), chi(&plain_out, &plain_run));
}

/// A magnitude on another grid is not used: the plan's check says why, the run goes ahead from
/// the phase alone (masked from the phase quality), and its record and methods text say so.
#[test]
fn a_magnitude_on_another_grid_is_not_used_and_the_run_uses_the_phase() {
    let dir = tempfile::tempdir().unwrap();
    let bids = testutils::create_multi_echo_bids(&dir.path().join("cropped"));
    for f in magnitudes(&bids) {
        let nd = qsm_core::io::read_nifti_file(&f).unwrap();
        let (x, y, z) = nd.dims;
        let cropped: Vec<f64> = nd.data[..x * y * (z - 1)].to_vec();
        qsm_core::io::save_nifti_to_file(&f, &cropped, (x, y, z - 1), nd.voxel_size, &nd.affine).unwrap();
    }
    let run = discover_runs(&bids, &DiscoveryFilter::default()).unwrap().remove(0);
    assert!(!run.has_magnitude && run.echoes.iter().all(|e| e.magnitude_nifti.is_none()));
    let why = run.magnitude_unused.clone().expect("a reason");
    assert!(why.contains("8x8x7") && why.contains("8x8x8"), "{why}");

    let config = PipelineConfig::default();
    let facts = requirements::scan_facts(&run, &config);
    let check = qsmxt_engine::requirements::scan_check(&facts, &config);
    assert!(check.errors.is_empty(), "{:?}", check.errors);
    assert!(check.warnings.iter().any(|w| w.starts_with("The magnitude images are not used") && w.contains(&why)),
            "{:?}", check.warnings);

    let output = DerivativeOutputs::new(&dir.path().join("out"));
    run_pipeline_cached(&run, &config, &output, true, &|_| {}).unwrap();
    assert!(output.qsm_path(&run.key).exists());
    let record: serde_json::Value =
        serde_json::from_str(&fs_err::read_to_string(output.run_record_path(&run.key)).unwrap()).unwrap();
    let load = record["steps"].as_array().unwrap().iter().find(|s| s["id"] == "load").unwrap();
    let decision = load["decisions"].as_array().unwrap().iter()
        .find(|d| d["topic"] == serde_json::to_value(Topic::Magnitude).unwrap()).expect("a magnitude decision");
    assert_eq!(decision["choice"], serde_json::to_value(Choice::NotApplied).unwrap());
    let methods = fs_err::read_to_string(output.run_methods_path(&run.key)).unwrap();
    assert!(methods.contains("Magnitude images were not used, as they were not on the phase images' voxel grid"), "{methods}");
    assert!(methods.contains("phase quality map (computed from phase data alone)"), "{methods}");
    assert!(!methods.contains("Inhomogeneity correction"), "{methods}");
}

/// The run's check takes a reordered magnitude at the size it is reordered to.
#[test]
fn the_dimension_check_takes_a_reordered_magnitude_at_its_reordered_size() {
    let dir = tempfile::tempdir().unwrap();
    let phase = dir.path().join("phase.nii");
    let mag = dir.path().join("mag.nii");
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    qsm_core::io::save_nifti_to_file(&phase, &[1.0; 60], (3, 4, 5), (1.0, 1.0, 1.0), &identity).unwrap();
    qsm_core::io::save_nifti_to_file(&mag, &[1.0; 60], (3, 4, 5), (1.0, 1.0, 1.0), &identity).unwrap();
    let r = Reorientation { perm: [0, 2, 1], flip: [false; 3] };
    store_reordered(&mag, r);
    assert_eq!(qsm_core::io::read_nifti_dims(&mag).unwrap(), (3, 5, 4));
    let mut run = super::run_with_echoes(vec![(phase.clone(), Some(mag.clone()))]);
    crate::bids::discovery::reconcile_magnitude(&mut run);
    assert_eq!(run.magnitude_reorientation, Some(r));
    let reference = qsm_core::io::read_nifti_file(&phase).unwrap();
    super::super::validate_run_dims(&run, &reference).unwrap();
    // Without the reordering, the same magnitude is refused, naming both sizes and what to do.
    run.magnitude_reorientation = None;
    let msg = super::super::validate_run_dims(&run, &reference).unwrap_err().to_string();
    assert!(msg.contains("echo 1 magnitude") && msg.contains("3x5x4") && msg.contains("3x4x5"), "{msg}");
    assert!(msg.contains("remove the magnitude files to process the run from the phase alone"), "{msg}");
}

/// An echo whose magnitude is stored otherwise than the first echo's is refused, not misplaced.
#[test]
fn a_later_echo_stored_otherwise_than_the_first_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let (phase, mag) = (dir.path().join("phase.nii"), dir.path().join("mag.nii"));
    qsm_core::io::save_nifti_to_file(&phase, &[1.0; 27], (3, 3, 3), (1.0, 1.0, 1.0), &identity).unwrap();
    qsm_core::io::save_nifti_to_file(&mag, &[1.0; 27], (3, 3, 3), (1.0, 1.0, 1.0), &identity).unwrap();
    store_reordered(&mag, Reorientation { perm: [1, 0, 2], flip: [false; 3] });
    let other = Reorientation { perm: [0, 2, 1], flip: [false; 3] };
    let msg = super::super::grid::reoriented_magnitude(&mag, &phase, other).unwrap_err().to_string();
    assert!(msg.contains("is not stored in the voxel order of the first echo's magnitude"), "{msg}");
}
