//! Synthetic NIfTI and BIDS data generators for integration tests.
//!
//! Creates tiny (8×8×8) volumes with deterministic data — just enough for
//! algorithms to run without crashing. We test orchestration, not accuracy.

use std::path::{Path, PathBuf};

const NX: usize = 8;
const NY: usize = 8;
const NZ: usize = 8;
const N: usize = NX * NY * NZ;

const IDENTITY_AFFINE: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
];

const VOXEL_SIZE: (f64, f64, f64) = (1.0, 1.0, 1.0);

/// Write a synthetic magnitude volume (positive values, brighter in centre).
pub fn write_magnitude(path: &Path) {
    write_magnitude_decayed(path, 1.0);
}

/// The same volume scaled by `attenuation`, so a multi-echo series decays like a real one.
///
/// Identical echoes would fit R2* = 0 exactly, which makes every R2*/T2* assertion pass on a map
/// of zeros. A monoexponential decay gives the fit something to find.
pub fn write_magnitude_decayed(path: &Path, attenuation: f64) {
    write_magnitude_decayed_on(path, attenuation, NX);
}

/// [`write_magnitude_decayed`] on an `n`³ grid.
fn write_magnitude_decayed_on(path: &Path, attenuation: f64, n: usize) {
    let data: Vec<f64> = magnitude_data_on(n).iter().map(|v| v * attenuation).collect();
    qsm_core::io::save_nifti_to_file(path, &data, (n, n, n), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write magnitude");
}

/// Write a synthetic phase volume (values in 0..4096 range, will be scaled to [-π, π]).
pub fn write_phase(path: &Path) {
    write_phase_on(path, NX);
}

/// [`write_phase`] on an `n`³ grid.
fn write_phase_on(path: &Path, n: usize) {
    let data = phase_data_on(n);
    qsm_core::io::save_nifti_to_file(path, &data, (n, n, n), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write phase");
}

/// Write a synthetic binary mask (1 inside, 0 at single-voxel border).
pub fn write_mask(path: &Path) {
    let data: Vec<f64> = mask_data().iter().map(|&m| m as f64).collect();
    qsm_core::io::save_nifti_to_file(path, &data, (NX, NY, NZ), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write mask");
}

/// Write a binary mask that is 1 exactly where `keep(index)` says so, on the test grid.
/// For tests that need two masks whose overlap they control (e.g. `mask and` / `mask or`).
pub fn write_mask_where(path: &Path, keep: impl Fn(usize) -> bool) {
    let data: Vec<f64> = (0..N).map(|i| keep(i) as u8 as f64).collect();
    qsm_core::io::save_nifti_to_file(path, &data, (NX, NY, NZ), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write mask");
}

/// Write a volume of `value` on a grid one slice shorter than the test grid — for checking that
/// operations reject inputs that are not on the same grid.
pub fn write_mismatched_volume(path: &Path, value: f64) {
    let data = vec![value; NX * NY * (NZ - 1)];
    qsm_core::io::save_nifti_to_file(path, &data, (NX, NY, NZ - 1), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write volume");
}

/// Voxel count of the synthetic test grid.
pub const N_VOXELS: usize = N;

/// Write a synthetic field map (small f64 values simulating local field in ppm).
pub fn write_field(path: &Path) {
    let mut data = vec![0.0f64; N];
    let mask = mask_data();
    for i in 0..N {
        if mask[i] == 1 {
            data[i] = ((i as f64) * 0.001).sin() * 0.1;
        }
    }
    qsm_core::io::save_nifti_to_file(path, &data, (NX, NY, NZ), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write field");
}

/// Write a synthetic discrete segmentation on the test grid: a handful of real FreeSurfer ids,
/// each covering a slab of slices, with a background rim so label 0 is exercised too.
pub fn write_dseg(path: &Path) {
    write_dseg_on(path, NX);
}

/// [`write_dseg`] on an `n`³ grid.
pub fn write_dseg_on(path: &Path, n: usize) {
    // Left/right thalamus, caudate and putamen — ids SynthSeg's label table carries.
    const IDS: [f64; 6] = [10.0, 11.0, 12.0, 49.0, 50.0, 51.0];
    let mut data = vec![0.0f64; n * n * n];
    for z in 1..n - 1 {
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                data[z * n * n + y * n + x] = IDS[z % IDS.len()];
            }
        }
    }
    if let Some(parent) = path.parent() {
        fs_err::create_dir_all(parent).unwrap();
    }
    qsm_core::io::save_nifti_to_file(path, &data, (n, n, n), VOXEL_SIZE, &IDENTITY_AFFINE)
        .expect("write dseg");
}

/// The grid of the fixtures a run reconstructs inside a structure on: large enough that the
/// structures survive the mask erosion of background removal (V-SHARP's smallest kernel).
pub const STRUCTURES_N: usize = 12;

/// Write a JSON sidecar with echo time and field strength.
pub fn write_sidecar(path: &Path, echo_time: f64, field_strength: f64) {
    let json = serde_json::json!({
        "EchoTime": echo_time,
        "MagneticFieldStrength": field_strength,
    });
    fs_err::write(path, serde_json::to_string_pretty(&json).unwrap())
        .expect("write sidecar");
}

/// A sidecar that may declare `B0_dir` — the field that makes an orientation set
/// reconstructable when every affine is identical.
pub fn write_sidecar_with_b0(
    path: &Path, echo_time: f64, field_strength: f64, b0_dir: Option<(f64, f64, f64)>,
) {
    let mut json = serde_json::json!({
        "EchoTime": echo_time,
        "MagneticFieldStrength": field_strength,
    });
    if let Some((x, y, z)) = b0_dir {
        json["B0_dir"] = serde_json::json!([x, y, z]);
    }
    fs_err::write(path, serde_json::to_string_pretty(&json).unwrap()).expect("write sidecar");
}

// --- BIDS directory builders ---

/// Minimal single-echo BIDS dataset (T2starw suffix, like the minimal example).
pub fn create_single_echo_bids(root: &Path) -> PathBuf {
    let anat = root.join("sub-1/anat");
    fs_err::create_dir_all(&anat).unwrap();

    write_phase(&anat.join("sub-1_part-phase_T2starw.nii"));
    write_sidecar(&anat.join("sub-1_part-phase_T2starw.json"), 0.02, 3.0);
    write_magnitude(&anat.join("sub-1_part-mag_T2starw.nii"));
    write_sidecar(&anat.join("sub-1_part-mag_T2starw.json"), 0.02, 3.0);

    root.to_path_buf()
}

/// Multi-echo BIDS dataset (MEGRE suffix, 3 echoes, like the multi-echo example).
pub fn create_multi_echo_bids(root: &Path) -> PathBuf {
    create_multi_echo_bids_on(root, NX)
}

/// [`create_multi_echo_bids`] on an `n`³ grid.
pub fn create_multi_echo_bids_on(root: &Path, n: usize) -> PathBuf {
    let anat = root.join("sub-1/anat");
    fs_err::create_dir_all(&anat).unwrap();

    let echo_times = [0.004, 0.008, 0.012];
    // A plausible grey-matter R2* at 3 T, so the echoes decay instead of repeating.
    const R2STAR_HZ: f64 = 30.0;
    for (i, &te) in echo_times.iter().enumerate() {
        let echo_num = i + 1;
        write_phase_on(&anat.join(format!("sub-1_echo-{}_part-phase_MEGRE.nii", echo_num)), n);
        write_sidecar(&anat.join(format!("sub-1_echo-{}_part-phase_MEGRE.json", echo_num)), te, 3.0);
        write_magnitude_decayed_on(
            &anat.join(format!("sub-1_echo-{}_part-mag_MEGRE.nii", echo_num)),
            (-R2STAR_HZ * te).exp(), n);
        write_sidecar(&anat.join(format!("sub-1_echo-{}_part-mag_MEGRE.json", echo_num)), te, 3.0);
    }

    root.to_path_buf()
}

/// [`create_multi_echo_bids`] with its echoes numbered out of time order, as two interleaved
/// acquisitions are (QSMxT#631): echoes 1, 2 and 3 at 4, 12 and 8 ms. `readout_polarity`, when
/// given, goes into every sidecar (`ReadoutPolarity`).
pub fn create_interleaved_echo_bids(root: &Path, readout_polarity: Option<&str>) -> PathBuf {
    create_multi_echo_bids(root);
    for (echo, te) in [(1, 0.004), (2, 0.012), (3, 0.008)] {
        for part in ["phase", "mag"] {
            let path = root.join(format!("sub-1/anat/sub-1_echo-{echo}_part-{part}_MEGRE.json"));
            let mut json = serde_json::json!({ "EchoTime": te, "MagneticFieldStrength": 3.0 });
            if let Some(p) = readout_polarity {
                json["ReadoutPolarity"] = p.into();
            }
            fs_err::write(path, json.to_string()).expect("write sidecar");
        }
    }
    root.to_path_buf()
}

/// Three-orientation BIDS dataset in the shape real COSMOS data ships in: `acq-dir1/2/3`
/// on one shared grid with a declared `B0_dir`, plus an unrelated `acq-highres` in the same
/// session that a grouping pattern must not sweep in.
pub fn create_multi_orientation_bids(root: &Path) -> PathBuf {
    create_multi_orientation_bids_on(root, NX)
}

/// [`create_multi_orientation_bids`] on an `n`³ grid.
pub fn create_multi_orientation_bids_on(root: &Path, n: usize) -> PathBuf {
    let anat = root.join("sub-1/ses-1/anat");
    fs_err::create_dir_all(&anat).unwrap();

    let dirs = [(0.0, 0.0, 1.0), (0.0, 0.5, 0.866), (0.5, 0.0, 0.866)];
    for (i, &b0) in dirs.iter().enumerate() {
        let acq = format!("acq-dir{}", i + 1);
        write_phase_on(&anat.join(format!("sub-1_ses-1_{acq}_echo-1_part-phase_MEGRE.nii")), n);
        write_sidecar_with_b0(
            &anat.join(format!("sub-1_ses-1_{acq}_echo-1_part-phase_MEGRE.json")), 0.012, 3.0, Some(b0),
        );
        write_magnitude_decayed_on(&anat.join(format!("sub-1_ses-1_{acq}_echo-1_part-mag_MEGRE.nii")), 1.0, n);
        write_sidecar_with_b0(
            &anat.join(format!("sub-1_ses-1_{acq}_echo-1_part-mag_MEGRE.json")), 0.012, 3.0, Some(b0),
        );
    }

    write_phase_on(&anat.join("sub-1_ses-1_acq-highres_echo-1_part-phase_MEGRE.nii"), n);
    write_sidecar(&anat.join("sub-1_ses-1_acq-highres_echo-1_part-phase_MEGRE.json"), 0.012, 3.0);
    write_magnitude_decayed_on(&anat.join("sub-1_ses-1_acq-highres_echo-1_part-mag_MEGRE.nii"), 1.0, n);
    write_sidecar(&anat.join("sub-1_ses-1_acq-highres_echo-1_part-mag_MEGRE.json"), 0.012, 3.0);

    root.to_path_buf()
}

/// Uncombined multi-coil BIDS dataset (MEGRE, 2 echoes, `n_coils` channels with the
/// `rec-uncombined_coil-NN` entities) plus the scanner-combined echoes of the same acquisition —
/// the layout `qsmxt dicom-convert` produces for a Siemens "save uncombined" SWI export.
pub fn create_multi_coil_bids(root: &Path, n_coils: u32) -> PathBuf {
    let anat = root.join("sub-1/ses-1/anat");
    fs_err::create_dir_all(&anat).unwrap();
    let echo_times = [0.009, 0.020];
    for (i, &te) in echo_times.iter().enumerate() {
        let echo = i + 1;
        for part in ["phase", "mag"] {
            let base = format!("sub-1_ses-1_acq-swi_echo-{}_part-{}_MEGRE", echo, part);
            if part == "phase" { write_phase(&anat.join(format!("{}.nii", base))); } else { write_magnitude(&anat.join(format!("{}.nii", base))); }
            write_sidecar(&anat.join(format!("{}.json", base)), te, 3.0);
            for coil in 1..=n_coils {
                let base = format!("sub-1_ses-1_acq-swi_rec-uncombined_coil-{:02}_echo-{}_part-{}_MEGRE", coil, echo, part);
                if part == "phase" { write_phase(&anat.join(format!("{}.nii", base))); } else { write_magnitude(&anat.join(format!("{}.nii", base))); }
                write_sidecar(&anat.join(format!("{}.json", base)), te, 3.0);
            }
        }
    }
    root.to_path_buf()
}

/// Per-coil BIDS dataset as `qsmxt dicom-convert` names a coils-only export: MEGRE, 2 echoes,
/// `n_coils` channels with a `coil-NN` entity and no `rec-` label, and no scanner-combined
/// echoes. Tilted `tilt_deg` degrees about x (0 for an axial acquisition).
pub fn create_coil_only_bids(root: &Path, n_coils: u32, tilt_deg: f64) -> PathBuf {
    let anat = root.join("sub-1/ses-1/anat");
    fs_err::create_dir_all(&anat).unwrap();
    let (c, s) = (tilt_deg.to_radians().cos(), tilt_deg.to_radians().sin());
    let affine = [
        1.0, 0.0, 0.0, 0.0,
        0.0, c, -s, 0.0,
        0.0, s, c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ];
    for (i, &te) in [0.009, 0.020].iter().enumerate() {
        for coil in 1..=n_coils {
            for (part, data) in [("phase", phase_data()), ("mag", magnitude_data())] {
                let base = format!("sub-1_ses-1_acq-swi_coil-{coil:02}_echo-{}_part-{part}_MEGRE", i + 1);
                qsm_core::io::save_nifti_to_file(&anat.join(format!("{base}.nii")), &data, (NX, NY, NZ), VOXEL_SIZE, &affine)
                    .expect("write coil echo");
                write_sidecar(&anat.join(format!("{base}.json")), te, 3.0);
            }
        }
    }
    root.to_path_buf()
}

/// Echo times of the [`create_real_imag_bids`] / [`create_mag_phase_twin_bids`] fixtures.
const COMPLEX_ECHO_TIMES: [f64; 3] = [0.004, 0.008, 0.012];

/// Echo `e` (0-based) of the complex fixtures: decaying magnitude and phase in radians.
fn complex_echo(e: usize) -> (Vec<f64>, Vec<f64>) {
    const R2STAR_HZ: f64 = 30.0;
    let mag: Vec<f64> = magnitude_data().iter().map(|v| v * (-R2STAR_HZ * COMPLEX_ECHO_TIMES[e]).exp()).collect();
    // The ramp of `phase_data`, as radians spanning exactly [-π, π] so `scale_phase_to_pi` leaves
    // the magnitude/phase twin as it is.
    let raw = phase_data();
    let max = raw.iter().cloned().fold(0.0, f64::max);
    let phase: Vec<f64> = raw.iter().map(|v| v / max * 2.0 * std::f64::consts::PI - std::f64::consts::PI).collect();
    (mag, phase)
}

/// Multi-echo BIDS dataset exported as real/imaginary (`part-real` / `part-imag`, no
/// `part-mag`), as GE writes it. With `chop_z`, every odd slice is negated, the
/// alternate-slice π chopping some GE reconstructions leave in.
pub fn create_real_imag_bids(root: &Path, chop_z: bool) -> PathBuf {
    let anat = root.join("sub-1/anat");
    fs_err::create_dir_all(&anat).unwrap();
    for (e, &te) in COMPLEX_ECHO_TIMES.iter().enumerate() {
        let (mag, phase) = complex_echo(e);
        let sign = |i: usize| if chop_z && (i / (NX * NY)) % 2 == 1 { -1.0 } else { 1.0 };
        let real: Vec<f64> = (0..N).map(|i| sign(i) * mag[i] * phase[i].cos()).collect();
        let imag: Vec<f64> = (0..N).map(|i| sign(i) * mag[i] * phase[i].sin()).collect();
        for (part, data) in [("real", &real), ("imag", &imag)] {
            let base = format!("sub-1_echo-{}_part-{}_MEGRE", e + 1, part);
            qsm_core::io::save_nifti_to_file(&anat.join(format!("{}.nii", base)), data, (NX, NY, NZ), VOXEL_SIZE, &IDENTITY_AFFINE)
                .expect("write real/imag");
            write_sidecar(&anat.join(format!("{}.json", base)), te, 3.0);
        }
    }
    root.to_path_buf()
}

/// The [`create_real_imag_bids`] echoes as magnitude and phase (`part-mag` / `part-phase`).
pub fn create_mag_phase_twin_bids(root: &Path) -> PathBuf {
    let anat = root.join("sub-1/anat");
    fs_err::create_dir_all(&anat).unwrap();
    for (e, &te) in COMPLEX_ECHO_TIMES.iter().enumerate() {
        let (mag, phase) = complex_echo(e);
        for (part, data) in [("mag", &mag), ("phase", &phase)] {
            let base = format!("sub-1_echo-{}_part-{}_MEGRE", e + 1, part);
            qsm_core::io::save_nifti_to_file(&anat.join(format!("{}.nii", base)), data, (NX, NY, NZ), VOXEL_SIZE, &IDENTITY_AFFINE)
                .expect("write mag/phase");
            write_sidecar(&anat.join(format!("{}.json", base)), te, 3.0);
        }
    }
    root.to_path_buf()
}

/// Multi-session BIDS dataset.
pub fn create_multi_session_bids(root: &Path) -> PathBuf {
    let ses1 = root.join("sub-1/ses-pre/anat");
    let ses2 = root.join("sub-1/ses-post/anat");
    fs_err::create_dir_all(&ses1).unwrap();
    fs_err::create_dir_all(&ses2).unwrap();

    for (anat, ses) in [(&ses1, "ses-pre"), (&ses2, "ses-post")] {
        write_phase(&anat.join(format!("sub-1_{}_part-phase_T2starw.nii", ses)));
        write_sidecar(&anat.join(format!("sub-1_{}_part-phase_T2starw.json", ses)), 0.02, 3.0);
        write_magnitude(&anat.join(format!("sub-1_{}_part-mag_T2starw.nii", ses)));
        write_sidecar(&anat.join(format!("sub-1_{}_part-mag_T2starw.json", ses)), 0.02, 3.0);
    }

    root.to_path_buf()
}

// --- Data generators ---

fn magnitude_data() -> Vec<f64> {
    magnitude_data_on(NX)
}

fn magnitude_data_on(n: usize) -> Vec<f64> {
    let mut data = vec![0.0f64; n * n * n];
    let c = n as f64 / 2.0;
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let dx = x as f64 - c;
                let dy = y as f64 - c;
                let dz = z as f64 - c;
                let r = (dx * dx + dy * dy + dz * dz).sqrt();
                data[x + y * n + z * n * n] = (1000.0 * (1.0 - r / c).max(0.0)) + 100.0;
            }
        }
    }
    data
}

fn phase_data() -> Vec<f64> {
    phase_data_on(NX)
}

fn phase_data_on(n: usize) -> Vec<f64> {
    (0..n * n * n)
        .map(|i| ((i as f64 * 7.3) % 4096.0).abs())
        .collect()
}

fn mask_data() -> Vec<u8> {
    let mut mask = vec![0u8; N];
    // 1 everywhere except single-voxel border
    for z in 1..NZ - 1 {
        for y in 1..NY - 1 {
            for x in 1..NX - 1 {
                mask[x + y * NX + z * NX * NY] = 1;
            }
        }
    }
    mask
}

/// Synthetic multi-orientation data: a susceptibility phantom forward-projected through the
/// dipole kernel at several B0 directions.
///
/// Bigger than the 8³ fixtures above, with a mask well inside the volume, so that a
/// multi-orientation reconstruction of it has structure to compare.
pub mod multiorient {
    use std::path::Path;

    pub const MO_N: usize = 24;
    pub const MO_DIMS: (usize, usize, usize) = (MO_N, MO_N, MO_N);
    pub const MO_VOXEL: (f64, f64, f64) = (1.0, 1.0, 1.0);
    pub const MO_AFFINE: [f64; 16] = super::IDENTITY_AFFINE;

    pub fn grid() -> qsm_core::Grid {
        qsm_core::Grid::new(MO_N, MO_N, MO_N, MO_VOXEL.0, MO_VOXEL.1, MO_VOXEL.2)
    }

    /// Three spheres of different susceptibility inside a spherical "brain".
    pub fn chi_phantom() -> Vec<f64> {
        let c = MO_N as f64 / 2.0;
        let mut chi = vec![0.0; MO_N * MO_N * MO_N];
        let blobs = [
            ((c - 4.0, c, c), 3.0, 0.15),
            ((c + 4.0, c + 2.0, c), 2.5, -0.10),
            ((c, c - 4.0, c + 3.0), 2.0, 0.20),
        ];
        for z in 0..MO_N {
            for y in 0..MO_N {
                for x in 0..MO_N {
                    let p = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
                    for &((bx, by, bz), r, value) in &blobs {
                        let d = ((p.0 - bx).powi(2) + (p.1 - by).powi(2) + (p.2 - bz).powi(2)).sqrt();
                        if d < r {
                            chi[x + y * MO_N + z * MO_N * MO_N] = value;
                        }
                    }
                }
            }
        }
        chi
    }

    /// A spherical mask well inside the volume, so the reconstruction is scored away from the
    /// FFT wrap-around at the edges.
    pub fn mask() -> Vec<u8> {
        let c = MO_N as f64 / 2.0;
        let mut m = vec![0u8; MO_N * MO_N * MO_N];
        for z in 0..MO_N {
            for y in 0..MO_N {
                for x in 0..MO_N {
                    let d = ((x as f64 + 0.5 - c).powi(2)
                        + (y as f64 + 0.5 - c).powi(2)
                        + (z as f64 + 0.5 - c).powi(2))
                    .sqrt();
                    if d < c - 4.0 {
                        m[x + y * MO_N + z * MO_N * MO_N] = 1;
                    }
                }
            }
        }
        m
    }

    /// Forward-project `chi` through the dipole kernel for one B0 direction.
    pub fn forward_field(chi: &[f64], bdir: (f64, f64, f64)) -> Vec<f64> {
        let kernel = qsm_core::kernels::dipole::dipole_kernel(&grid(), bdir);
        qsm_core::fft::apply_real_kernel(chi, &kernel, MO_N, MO_N, MO_N)
    }

    pub fn write(path: &Path, data: &[f64]) {
        qsm_core::io::save_nifti_to_file(path, data, MO_DIMS, MO_VOXEL, &MO_AFFINE)
            .expect("write multi-orientation volume");
    }

    pub fn write_mask(path: &Path) {
        let data: Vec<f64> = mask().iter().map(|&m| m as f64).collect();
        write(path, &data);
    }
}

/// A loopback HTTP server for the example-download tests.
pub mod http {
    use std::io::Write;
    use std::sync::atomic::Ordering;

    /// An HTTP server on loopback that serves `body` to every request until
    /// dropped. Lets the example download path — streaming, progress, retry classification,
    /// checksum verification — be exercised without reaching the internet.
    pub struct Server {
        pub base: String,
        shutdown: std::sync::Arc<std::sync::atomic::AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl Server {
        pub fn serve(body: Vec<u8>, status: &'static str) -> Self {
            use std::io::{BufRead, BufReader};
            use std::net::TcpListener;
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let shutdown = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop = std::sync::Arc::clone(&shutdown);

            let handle = std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut sock, _)) => {
                            sock.set_nonblocking(false).ok();
                            // Drain the request head so the client is not left writing.
                            let mut reader = BufReader::new(sock.try_clone().unwrap());
                            let mut line = String::new();
                            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                                if line == "\r\n" || line == "\n" {
                                    break;
                                }
                                line.clear();
                            }
                            let head = format!(
                                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(head.as_bytes());
                            let _ = sock.write_all(&body);
                            let _ = sock.flush();
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self { base, shutdown, handle: Some(handle) }
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }
}

/// A run and the options for the SLURM job-script tests.
pub mod slurm {
    use std::path::PathBuf;

    use crate::bids::discovery::{EchoFiles, QsmRun};
    use crate::bids::entities::AcquisitionKey;
    use crate::executor::slurm::SlurmOptions;

    pub fn dummy_run_with_key(subject: &str, session: Option<&str>) -> QsmRun {
        QsmRun {
            key: AcquisitionKey {
                subject: subject.to_string(),
                session: session.map(|s| s.to_string()),
                acquisition: None,
                reconstruction: None,
                inversion: None,
                run: None,
                suffix: "MEGRE".to_string(),
            },
            echoes: vec![EchoFiles {
                echo_number: 1,
                phase_nifti: PathBuf::from("fake.nii"),
                phase_json: PathBuf::from("fake.json"),
                magnitude_nifti: None,
                magnitude_json: None,
                imaginary_nifti: None,
            }],
            coils: None,
            magnetic_field_strength: 3.0,
            echo_times: vec![0.02],
            b0_dir: None,
            dims: (64, 64, 64),
            has_magnitude: false,
            magnitude_reorientation: None, magnitude_unused: None,
            mese: None,
        }
    }

    pub fn opts(account: &str, partition: Option<&'static str>, mem_gb: Option<usize>) -> SlurmOptions<'static> {
        SlurmOptions {
            account: Box::leak(account.to_string().into_boxed_str()),
            partition,
            time: "02:00:00",
            mem_gb,
            cpus: 4,
            num_echoes: None,
            force: false,
            clean_intermediates: false,
            debug: false,
            source_dicom: None,
            dicom_outputs: None,
            command_line: "qsmxt slurm /bids --account acct".to_string(),
            variant: None,
        }
    }
}
