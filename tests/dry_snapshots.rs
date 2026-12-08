//! Snapshots of `qsmxt run --dry` (under `tests/snapshots/dry/`) on a tiny 3-echo dataset, for
//! the snapshot fixture configurations: two released config files (v1 defaults, v9.22.0),
//! QSMxT's defaults, every `--pipeline`, and a maximal config with every output on.
//!
//! The dry run shows the plan, memory estimates, the pipeline graph and the methods text a run
//! would write; it must not change in a refactor. Regenerate with
//! `QSMXT_UPDATE_SNAPSHOTS=1 cargo test --test dry_snapshots` only for an intended change, and say
//! why in the PR.

#[path = "support/snapshot.rs"]
mod snapshot;

use std::path::Path;
use std::process::Command;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots/dry");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/crates/qsmxt-engine/tests/fixtures");

const N: usize = 8;

/// A 3-echo 3 T MEGRE scan on an 8³ grid, magnitude and phase.
fn dataset(root: &Path) {
    let anat = root.join("sub-1/anat");
    std::fs::create_dir_all(&anat).unwrap();
    let mut affine = [0.0; 16];
    for i in 0..4 {
        affine[5 * i] = 1.0;
    }
    for (echo, te) in [0.004, 0.008, 0.012].into_iter().enumerate() {
        for (part, value) in [("phase", 0.5), ("mag", 100.0)] {
            let stem = anat.join(format!("sub-1_echo-{}_part-{part}_MEGRE", echo + 1));
            qsmxt_engine::qsm_core::io::save_nifti_to_file(
                &stem.with_extension("nii"), &vec![value; N * N * N], (N, N, N), (1.0, 1.0, 1.0), &affine,
            ).unwrap();
            let sidecar = serde_json::json!({ "EchoTime": te, "MagneticFieldStrength": 3.0 });
            std::fs::write(stem.with_extension("json"), sidecar.to_string()).unwrap();
        }
    }
}

/// What `qsmxt run <dataset> <out> --dry <flags>` prints, with the temporary paths as `<tmp>`.
fn dry(flags: &[&str]) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let bids = tmp.path().join("bids");
    dataset(&bids);
    let out = Command::new(env!("CARGO_BIN_EXE_qsmxt"))
        .arg("run").arg(&bids).arg(tmp.path().join("out"))
        .args(["--dry", "--n-procs", "1", "--mem-limit-gb", "4"])
        .args(flags)
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&format!("\nexit {:?}\n{}", out.status.code(), String::from_utf8_lossy(&out.stderr)));
    }
    let text = text.replace(&tmp.path().display().to_string(), "<tmp>");
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n") + "\n"
}

#[test]
fn qsmxt_defaults() {
    snapshot::check(DIR, "defaults.txt", &dry(&[]));
}

#[test]
fn released_and_maximal_config_files() {
    for name in ["config_v1_defaults", "config_v9_22_0", "config_maximal"] {
        let path = format!("{FIXTURES}/{name}.toml");
        snapshot::check(DIR, &format!("{name}.txt"), &dry(&["--config", &path]));
    }
}

#[test]
fn every_pipeline() {
    for id in qsmxt_engine::pipelines::ids() {
        snapshot::check(DIR, &format!("pipeline_{id}.txt"), &dry(&["--pipeline", id]));
    }
}

/// Every building block on a dataset with no results yet: each need is computed in the set
/// (`--from need=compute` taken by default), so SMWI, χ-separation and the analysis reconstruct
/// χ (and the analysis segments) themselves.
#[test]
fn every_building_block_on_inputs_alone() {
    for block in qsmxt_engine::compose::Block::ALL {
        let id = block.id();
        snapshot::check(DIR, &format!("block_{id}.txt"), &dry(&["--pipeline", id]));
    }
}

/// The magnitude of [`dataset`]'s scan: as the phase, stored in another voxel order, or on
/// another grid.
#[derive(Clone, Copy)]
enum Magnitude {
    Reordered,
    OtherGrid,
}

/// A 3-echo scan whose phase is 8x6x4 (1 mm, identity affine) and whose magnitude is stored as
/// `magnitude` says: with its second and third axes swapped and the first reversed (8x4x6, its
/// affine placing each voxel where the phase's is), or 8x6x3 (a slice short).
fn dataset_with(root: &Path, magnitude: Magnitude) {
    let anat = root.join("sub-1/anat");
    std::fs::create_dir_all(&anat).unwrap();
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let (dims, affine) = match magnitude {
        // Axis 0 reversed (from x = 7), axis 1 along z, axis 2 along y.
        Magnitude::Reordered => ((8, 4, 6), [-1.0, 0.0, 0.0, 7.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
        Magnitude::OtherGrid => ((8, 6, 3), identity),
    };
    for (echo, te) in [0.004, 0.008, 0.012].into_iter().enumerate() {
        for (part, value, dims, affine) in [("phase", 0.5, (8, 6, 4), identity), ("mag", 100.0, dims, affine)] {
            let stem = anat.join(format!("sub-1_echo-{}_part-{part}_MEGRE", echo + 1));
            qsmxt_engine::qsm_core::io::save_nifti_to_file(
                &stem.with_extension("nii"), &vec![value; dims.0 * dims.1 * dims.2], dims, (1.0, 1.0, 1.0), &affine,
            ).unwrap();
            let sidecar = serde_json::json!({ "EchoTime": te, "MagneticFieldStrength": 3.0 });
            std::fs::write(stem.with_extension("json"), sidecar.to_string()).unwrap();
        }
    }
}

/// What `qsmxt run --dry` prints on [`dataset_with`]'s scan, its log (what it says about the
/// magnitude) first.
fn dry_with(magnitude: Magnitude) -> String {
    let tmp = tempfile::tempdir().unwrap();
    let bids = tmp.path().join("bids");
    dataset_with(&bids, magnitude);
    let out = Command::new(env!("CARGO_BIN_EXE_qsmxt"))
        .arg("run").arg(&bids).arg(tmp.path().join("out"))
        .args(["--dry", "--n-procs", "1", "--mem-limit-gb", "4"])
        .env_remove("RUST_LOG")
        .output()
        .unwrap();
    let log: String = String::from_utf8_lossy(&out.stderr).lines()
        .filter(|l| l.contains("magnitude")).map(|l| format!("{l}\n")).collect();
    let text = format!("exit {:?}\n{log}\n{}", out.status.code(), String::from_utf8_lossy(&out.stdout));
    let text = text.replace(&tmp.path().display().to_string(), "<tmp>");
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n") + "\n"
}

/// A magnitude stored in another voxel order is reordered onto the phase's grid: the plan is
/// the one for a magnitude stored as the phase, and the log says what was reordered.
#[test]
fn a_magnitude_in_another_voxel_order() {
    snapshot::check(DIR, "magnitude_reordered.txt", &dry_with(Magnitude::Reordered));
}

/// A magnitude on another grid is not used: the run is planned from the phase alone, with a
/// warning that says why.
#[test]
fn a_magnitude_on_another_grid() {
    snapshot::check(DIR, "magnitude_other_grid.txt", &dry_with(Magnitude::OtherGrid));
}
