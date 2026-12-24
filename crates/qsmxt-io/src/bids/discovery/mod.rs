use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use glob::glob;
use log::{debug, warn};

use crate::bids::entities::{self, AcquisitionKey, BidsEntities, Part};
use crate::bids::sidecar;
use crate::error::QsmxtError;

mod tree;
pub use tree::{scan_bids_tree, BidsRunLeaf, BidsSessionNode, BidsSubjectNode, BidsTree};

/// Files for a single echo in a BIDS acquisition.
#[derive(Debug, Clone)]
pub struct EchoFiles {
    pub echo_number: u32,
    /// The echo's phase, or its `part-real` file when the echo was exported as real/imaginary
    /// (see `imaginary_nifti`). Either way this file's header and sidecar describe the echo.
    pub phase_nifti: PathBuf,
    pub phase_json: PathBuf,
    pub magnitude_nifti: Option<PathBuf>,
    pub magnitude_json: Option<PathBuf>,
    /// `part-imag` file of a real/imaginary echo, whose real half is then `phase_nifti`. The
    /// pipeline converts the pair to magnitude and phase in its first stage.
    pub imaginary_nifti: Option<PathBuf>,
}

/// Per-echo files of one receive-coil channel in an uncombined (per-coil) acquisition.
#[derive(Debug, Clone)]
pub struct CoilFiles {
    pub coil_number: u32,
    pub echoes: Vec<EchoFiles>,
}

/// A complete QSM acquisition run with all echoes.
#[derive(Debug, Clone)]
pub struct QsmRun {
    pub key: AcquisitionKey,
    /// Per-echo files. For an uncombined multi-coil run these are the first coil's files:
    /// they define the grid and sidecar metadata, and the pipeline replaces them with the
    /// MCPC-3D-S combination of `coils` in its first stage.
    pub echoes: Vec<EchoFiles>,
    /// Uncombined receive-coil channels (`coil-NN` entity), when the acquisition was exported
    /// per coil. `None` for scanner-combined data.
    pub coils: Option<Vec<CoilFiles>>,
    pub magnetic_field_strength: f64,
    pub echo_times: Vec<f64>,
    /// B0 direction in voxel coordinates, when a sidecar declares `B0_dir`. `None` means the
    /// pipeline derives it from the NIfTI affine (or gets `(0,0,1)` after axial resampling).
    pub b0_dir: Option<(f64, f64, f64)>,
    /// Volume dimensions (nx, ny, nz) from the first phase NIfTI header.
    pub dims: (usize, usize, usize),
    /// Whether magnitude is available for this run: magnitude files, or real/imaginary input.
    pub has_magnitude: bool,
    /// The reordering that puts the magnitude files' voxels on the phase's grid, when they store
    /// the same grid in another axis order or direction ([`reconcile_magnitude`]). Applied as each
    /// magnitude is read.
    pub magnitude_reorientation: Option<qsmxt_engine::magnitude_grid::Reorientation>,
    /// Why the magnitude files are not used, when they are on another grid than the phase
    /// ([`reconcile_magnitude`]): the run is then processed from the phase alone.
    pub magnitude_unused: Option<String>,
    /// Matching multi-echo spin-echo (`MESE`) acquisition, if present in the dataset
    /// (same subject/session). Used to compute R2 (EPG) → R2' for chi-separation.
    pub mese: Option<MeseRun>,
}

/// A multi-echo spin-echo (`MESE`) acquisition for T2/R2 mapping (BIDS suffix `MESE`).
#[derive(Debug, Clone)]
pub struct MeseRun {
    pub key: AcquisitionKey,
    /// Per-echo magnitude NIfTI paths, ordered by echo time.
    pub magnitude_niftis: Vec<PathBuf>,
    /// Echo times in seconds, in increasing order.
    pub echo_times: Vec<f64>,
    /// Volume dimensions of the echoes, from the first echo's header.
    pub dims: (usize, usize, usize),
    /// Affine of the echoes, from the first echo's header.
    ///
    /// A MESE is its own acquisition and routinely sits on its own grid — a 2D stack with
    /// thicker slices, a smaller matrix, a different FOV — so the pipeline has to reconcile the
    /// two geometries rather than hope they agree. Carrying the affine is what makes that
    /// possible: without it the only available comparison was voxel count, which both discarded
    /// a differently-gridded MESE and accepted a same-sized one that was mis-registered.
    pub affine: [f64; 16],
}

/// Filters for BIDS discovery.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryFilter {
    /// Glob patterns — include runs whose key matches at least one pattern
    pub include: Option<Vec<String>>,
    /// Glob patterns — exclude runs whose key matches any pattern
    pub exclude: Option<Vec<String>>,
    pub num_echoes: Option<usize>,
}

/// Convert a glob pattern to a case-insensitive regex string.
/// Supports `*` (any chars), `?` (single char). Anchored to full string.
pub fn glob_to_regex(pattern: &str) -> String {
    let mut re = String::from("(?i)^");
    for ch in pattern.chars() {
        match ch {
            '*' => re.push_str(".*"),
            '?' => re.push('.'),
            '.' => re.push_str("\\."),
            '(' | ')' | '[' | ']' | '{' | '}' | '+' | '^' | '$' | '|' | '\\' => {
                re.push('\\');
                re.push(ch);
            }
            _ => re.push(ch),
        }
    }
    re.push('$');
    re
}

/// Check if a key matches a glob pattern.
pub fn matches_glob(key: &str, pattern: &str) -> bool {
    let re_str = glob_to_regex(pattern);
    regex::Regex::new(&re_str).map(|re| re.is_match(key)).unwrap_or(false)
}

/// Check if a key passes include/exclude filters.
pub fn passes_include_exclude(key: &str, include: &Option<Vec<String>>, exclude: &Option<Vec<String>>) -> bool {
    // Include: must match at least one pattern (if specified)
    if let Some(ref patterns) = include {
        if !patterns.iter().any(|p| matches_glob(key, p)) {
            return false;
        }
    }
    // Exclude: must not match any pattern
    if let Some(ref patterns) = exclude {
        if patterns.iter().any(|p| matches_glob(key, p)) {
            return false;
        }
    }
    true
}

/// Glob patterns for the files that carry an acquisition's phase: `part-phase`, or `part-real`
/// for an acquisition exported as real/imaginary (the `part-imag` half is found from it).
fn signal_patterns(bids_dir: &Path) -> [String; 4] {
    [
        format!("{}/sub-*/anat/*_part-phase_*.nii*", bids_dir.display()),
        format!("{}/sub-*/ses-*/anat/*_part-phase_*.nii*", bids_dir.display()),
        format!("{}/sub-*/anat/*_part-real_*.nii*", bids_dir.display()),
        format!("{}/sub-*/ses-*/anat/*_part-real_*.nii*", bids_dir.display()),
    ]
}

/// Keep one representation of an acquisition: its phase files when it has any, otherwise its
/// real-part files. Real/imaginary is only used when there is no phase to use instead.
fn prefer_phase(key: &AcquisitionKey, mut files: Vec<(PathBuf, BidsEntities)>) -> Vec<(PathBuf, BidsEntities)> {
    if files.iter().any(|(_, e)| e.part == Some(Part::Phase)) {
        let before = files.len();
        files.retain(|(_, e)| e.part == Some(Part::Phase));
        if files.len() < before {
            debug!("{}: has both part-phase and part-real files; using part-phase", key);
        }
    }
    files
}

/// Refuse an input BIDS directory that does not exist or is not a directory: a mistyped path is
/// an error, not an empty dataset.
pub fn require_bids_dir(bids_dir: &Path) -> crate::Result<()> {
    if !bids_dir.exists() {
        return Err(QsmxtError::BidsDiscovery(format!("{} does not exist", bids_dir.display())));
    }
    if !bids_dir.is_dir() {
        return Err(QsmxtError::BidsDiscovery(format!("{} is not a directory", bids_dir.display())));
    }
    Ok(())
}

/// The error for a BIDS directory in which `filter` leaves no run to process: commands that need
/// runs fail with it, so a script does not take an empty dataset (or a filter that matches
/// nothing) for success.
pub fn no_runs(bids_dir: &Path, filter: &DiscoveryFilter) -> QsmxtError {
    let filtered = filter.include.is_some() || filter.exclude.is_some() || filter.num_echoes.is_some();
    QsmxtError::BidsDiscovery(format!(
        "no QSM-compatible runs found in {}{}",
        bids_dir.display(),
        if filtered { " that match --include, --exclude and --num-echoes" } else { "" },
    ))
}

/// Discover all QSM runs in a BIDS directory, which must exist ([`require_bids_dir`]).
pub fn discover_runs(bids_dir: &Path, filter: &DiscoveryFilter) -> crate::Result<Vec<QsmRun>> {
    require_bids_dir(bids_dir)?;
    let phase_files = find_signal_files(bids_dir)?;

    // Group by AcquisitionKey
    let mut groups: HashMap<AcquisitionKey, Vec<(PathBuf, BidsEntities)>> = HashMap::new();
    for (path, ent) in phase_files {
        let key = ent.acquisition_key();
        groups.entry(key).or_default().push((path, ent));
    }
    for (key, files) in groups.iter_mut() {
        *files = prefer_phase(key, std::mem::take(files));
    }

    // Apply include/exclude filters on grouped run keys
    if filter.include.is_some() || filter.exclude.is_some() {
        groups.retain(|key, _| {
            passes_include_exclude(&key.to_string(), &filter.include, &filter.exclude)
        });
    }

    // Build QsmRun for each group
    let mut runs: Vec<QsmRun> = Vec::new();

    for (key, files) in groups {
        // Split per-coil (uncombined) channels from combined files.
        let mut by_coil: BTreeMap<Option<u32>, Vec<(PathBuf, BidsEntities)>> = BTreeMap::new();
        for f in files {
            by_coil.entry(f.1.coil).or_default().push(f);
        }
        let combined = by_coil.remove(&None);

        let (echoes, echo_times, b0_tesla, b0_dir, coils) = if by_coil.len() >= 2 {
            match per_coil_echoes(&key, by_coil, combined.is_some(), filter.num_echoes)? {
                Some(((e, t, b, d), coils)) => (e, t, b, d, Some(coils)),
                None => continue,
            }
        } else {
            // Combined data, or a single coil (treated as combined).
            let files = match combined {
                Some(c) => c,
                None => match by_coil.into_values().next() {
                    Some(c) => c,
                    None => continue,
                },
            };
            let (e, t, b, d) = build_echoes(files, filter.num_echoes)?;
            (e, t, b, d, None)
        };

        if echoes.is_empty() {
            continue;
        }
        let mut echoes = echoes;
        drop_partial_magnitude(&key, &mut echoes);
        if echoes_reordered(&echoes) {
            let numbers: Vec<String> = echoes.iter().map(|e| e.echo_number.to_string()).collect();
            log::info!("{key}: echoes are processed in order of echo time: echo {}", numbers.join(", "));
        }

        // Read volume dimensions from the first phase NIfTI header (fast, header-only)
        let dims = qsm_core::io::read_nifti_dims(&echoes[0].phase_nifti)
            .map_err(QsmxtError::NiftiIo)?;
        let has_magnitude = echoes[0].magnitude_nifti.is_some() || echoes[0].imaginary_nifti.is_some();

        runs.push(QsmRun {
            key,
            echoes,
            coils,
            magnetic_field_strength: b0_tesla,
            echo_times,
            b0_dir,
            dims,
            has_magnitude,
            magnitude_reorientation: None,
            magnitude_unused: None,
            mese: None,
        });
        if let Some(run) = runs.last_mut() {
            reconcile_magnitude(run);
        }
    }

    drop_shadowed_combined(&mut runs);

    // Attach matching MESE (multi-echo spin-echo) acquisitions for R2/R2' computation.
    attach_mese(&mut runs, bids_dir);

    disambiguate_suffixes(&mut runs);

    // Sort by key for deterministic ordering
    runs.sort_by_key(|a| a.key.to_string());

    Ok(runs)
}

/// Every phase (and real-part) file under `bids_dir`'s `anat/` folders.
fn find_signal_files(bids_dir: &Path) -> crate::Result<Vec<(PathBuf, BidsEntities)>> {
    // Collect all phase (and real-part) files
    let mut phase_files: Vec<(PathBuf, BidsEntities)> = Vec::new();

    for pattern in &signal_patterns(bids_dir) {
        for entry in glob(pattern).map_err(|e| QsmxtError::BidsDiscovery(e.to_string()))? {
            let path = entry.map_err(|e| QsmxtError::BidsDiscovery(e.to_string()))?;
            let filename = path
                .file_name()
                .and_then(|f| f.to_str())
                .ok_or_else(|| QsmxtError::BidsDiscovery("Invalid filename".to_string()))?;

            if let Some(ent) = entities::parse_entities(filename) {
                if !matches!(ent.part, Some(Part::Phase | Part::Real)) {
                    continue;
                }

                debug!("Found phase file: {}", path.display());
                phase_files.push((path, ent));
            }
        }
    }

    Ok(phase_files)
}

/// The echoes of a run's per-coil (uncombined) channels, `by_coil`, and the coils; `None` when no
/// coil has an echo. `combined_present`: the run also has combined files, which are not used.
fn per_coil_echoes(
    key: &AcquisitionKey, by_coil: BTreeMap<Option<u32>, Vec<(PathBuf, BidsEntities)>>, combined_present: bool,
    num_echoes: Option<usize>,
) -> crate::Result<Option<(EchoSet, Vec<CoilFiles>)>> {
    if combined_present {
        warn!(
            "{}: both per-coil and combined files present in one run; using the {} per-coil channels",
            key, by_coil.len()
        );
    }
    let mut coils: Vec<CoilFiles> = Vec::with_capacity(by_coil.len());
    let mut tes: Option<Vec<f64>> = None;
    let mut b0 = 0.0;
    let mut dir: Option<(f64, f64, f64)> = None;
    for (coil_number, cfiles) in by_coil {
        let (e, t, b, d) = build_echoes(cfiles, num_echoes)?;
        if e.is_empty() {
            continue;
        }
        if e.iter().any(|x| x.imaginary_nifti.is_some()) {
            return Err(QsmxtError::BidsDiscovery(format!(
                "{}: per-coil real/imaginary input is not supported — export the coils as \
                 magnitude and phase",
                key
            )));
        }
        if e.iter().any(|x| x.magnitude_nifti.is_none()) {
            return Err(QsmxtError::BidsDiscovery(format!(
                "{}: coil {} is missing a magnitude file — MCPC-3D-S coil combination needs \
                 magnitude and phase for every coil and echo",
                key, coil_number.unwrap_or(0)
            )));
        }
        match &tes {
            None => { tes = Some(t); b0 = b; dir = d; }
            Some(t0) => {
                if t0.len() != t.len() || t0.iter().zip(&t).any(|(a, b)| (a - b).abs() > 1e-9) {
                    return Err(QsmxtError::BidsDiscovery(format!(
                        "{}: coil {} has echo times {:?} but coil {} has {:?} — all coils of a run must share the same echoes",
                        key, coil_number.unwrap_or(0), t, coils[0].coil_number, t0
                    )));
                }
            }
        }
        coils.push(CoilFiles { coil_number: coil_number.unwrap_or(0), echoes: e });
    }
    if coils.is_empty() {
        return Ok(None);
    }
    Ok(Some(((coils[0].echoes.clone(), tes.unwrap_or_default(), b0, dir), coils)))
}

/// Drop each scanner-combined run whose acquisition was also exported per coil.
/// Reconcile `run`'s magnitude files with its phase, from the first echo's headers
/// ([`qsmxt_engine::magnitude_grid::magnitude_grid`]):
/// - the same grid stored in another voxel order or direction: reordered onto the phase's as each
///   magnitude is read ([`QsmRun::magnitude_reorientation`]), which changes no value;
/// - another grid: not used ([`QsmRun::magnitude_unused`]), and the run is processed from the
///   phase alone, as a run without magnitude files. Uncombined coils keep theirs: coil
///   combination needs them, so the run's own check refuses the run, naming both sizes.
///
/// A header that cannot be read is left to the run, which reads it again and says why.
pub(crate) fn reconcile_magnitude(run: &mut QsmRun) {
    use qsmxt_engine::magnitude_grid::{magnitude_grid, MagnitudeGrid};
    let first = &run.echoes[0];
    let Some(magnitude) = first.magnitude_nifti.as_deref() else { return };
    let read = crate::nifti::geometry::read_grid;
    let (Ok(phase), Ok(magnitude)) = (read(&first.phase_nifti), read(magnitude)) else { return };
    match magnitude_grid(phase, magnitude) {
        MagnitudeGrid::Same => {}
        MagnitudeGrid::Reoriented(r) => {
            log::info!(
                "{}: the magnitude images store the phase images' grid in another voxel order; they \
                 are reordered onto it as they are read (the phase's axes are {}), which changes no value",
                run.key, r.describe()
            );
            run.magnitude_reorientation = Some(r);
        }
        MagnitudeGrid::Different(_) if run.coils.is_some() => {}
        MagnitudeGrid::Different(why) => {
            // The plan's check says so, as a warning ([`qsmxt_engine::requirements::magnitude_unused_note`]).
            log::debug!("{}: magnitude images not on the phase images' grid ({why}); not used", run.key);
            for echo in &mut run.echoes {
                echo.magnitude_nifti = None;
                echo.magnitude_json = None;
            }
            run.has_magnitude = false;
            run.magnitude_unused = Some(why);
        }
    }
}

fn drop_shadowed_combined(runs: &mut Vec<QsmRun>) {
    // When an acquisition was exported both scanner-combined and per coil (Siemens SWI with
    // "save uncombined"), prefer the per-coil channels: the scanner's phase combination is not
    // suitable for QSM, and MCPC-3D-S on the raw coils is. `--exclude "*rec-uncombined*"` keeps
    // the scanner-combined run instead.
    let coil_keys: Vec<AcquisitionKey> = runs.iter()
        .filter(|r| r.coils.is_some())
        .map(|r| r.key.clone())
        .collect();
    runs.retain(|r| {
        if r.coils.is_some() || r.key.reconstruction.is_some() {
            return true;
        }
        let shadowed = coil_keys.iter().any(|k| {
            k.reconstruction.as_deref() == Some("uncombined")
                && k.subject == r.key.subject && k.session == r.key.session
                && k.acquisition == r.key.acquisition && k.run == r.key.run
                && k.suffix == r.key.suffix
        });
        if shadowed {
            log::info!(
                "{}: skipping the scanner-combined run in favour of its uncombined coils \
                 (MCPC-3D-S); pass --exclude \"*rec-uncombined*\" to process the combined data instead",
                r.key
            );
        }
        !shadowed
    });
}

/// Give runs that differ only by their suffix (a `MEGRE` and a `GRE` in one session) distinct
/// output names (#275).
///
/// The derivatives are named by the run's entities without its suffix (`sub-01_Chimap`), so two
/// such runs would write the same files. Each is told apart by its suffix folded into its `acq-`
/// label (`acq-MEGRE`, `acq-greGRE`): BIDS defines `acq` as the label that distinguishes different
/// sets of acquisition parameters for the same modality, which is exactly what the two runs are,
/// and it is a raw-data entity, so the names stay valid BIDS. Runs without such a twin keep their
/// names unchanged.
fn disambiguate_suffixes(runs: &mut [QsmRun]) {
    let identity = |k: &AcquisitionKey| AcquisitionKey { suffix: String::new(), ..k.clone() };
    let mut suffixes: HashMap<AcquisitionKey, Vec<String>> = HashMap::new();
    for r in runs.iter() {
        suffixes.entry(identity(&r.key)).or_default().push(r.key.suffix.clone());
    }
    for r in runs.iter_mut() {
        if suffixes.get(&identity(&r.key)).is_some_and(|s| s.len() > 1) {
            let acq = format!("{}{}", r.key.acquisition.as_deref().unwrap_or(""), r.key.suffix);
            log::info!(
                "{}: another run differs from it only by its suffix; its outputs are named with \
                 acq-{acq} to keep them apart", r.key
            );
            r.key.acquisition = Some(acq);
        }
    }
}

/// Echo files, echo times, field strength and B0 direction for one set of phase files
/// (one coil, or the combined data), sorted by echo time.
type EchoSet = (Vec<EchoFiles>, Vec<f64>, f64, Option<(f64, f64, f64)>);

/// The echoes of `files`, sorted by echo time, each keeping its file's echo number
/// ([`EchoFiles::echo_number`]); `num_echoes` keeps that many of the earliest. Two acquisitions
/// with shifted first echoes, exported as one run, number their echoes pass by pass (QSMxT#631),
/// and every step after this one takes the echoes in time order.
fn build_echoes(mut files: Vec<(PathBuf, BidsEntities)>, num_echoes: Option<usize>) -> crate::Result<EchoSet> {
    files.sort_by_key(|(_, ent)| ent.echo.unwrap_or(1));
    if let Some(why) = repeated_echo(&files) {
        return Err(QsmxtError::BidsDiscovery(format!("{why}: remove or rename one of them")));
    }

    let mut echoes = Vec::new();
    let mut echo_times = Vec::new();
    let mut b0_tesla = 0.0f64;
    let mut b0_dir: Option<(f64, f64, f64)> = None;

    for (phase_path, ent) in &files {
        let echo_num = ent.echo.unwrap_or(1);

        // Find corresponding files
        let json_path = entities::sidecar_path(phase_path).ok_or_else(|| {
            QsmxtError::BidsDiscovery(format!(
                "Cannot determine sidecar path for non-NIfTI file: {}",
                phase_path.display()
            ))
        })?;
        let is_complex = ent.part == Some(Part::Real);
        let (mag_path, imaginary_nifti) = if is_complex {
            let imag = entities::real_to_imaginary_path(phase_path);
            if !imag.exists() {
                return Err(QsmxtError::BidsDiscovery(format!(
                    "{} has no matching part-imag file ({})",
                    phase_path.display(), imag.display()
                )));
            }
            (entities::real_to_magnitude_path(phase_path), Some(imag))
        } else {
            (entities::phase_to_magnitude_path(phase_path), None)
        };

        // Read sidecar
        if !json_path.exists() {
            return Err(QsmxtError::BidsDiscovery(format!(
                "JSON sidecar not found: {}",
                json_path.display()
            )));
        }
        let sc = sidecar::read_sidecar(&json_path)?;
        echo_times.push(sc.echo_time);
        b0_tesla = sc.magnetic_field_strength;

        if let Some(ref dir) = sc.b0_dir {
            if dir.len() == 3 {
                b0_dir = Some((dir[0], dir[1], dir[2]));
            } else {
                warn!(
                    "B0 direction has {} components (expected 3), defaulting to (0,0,1): {}",
                    dir.len(), json_path.display()
                );
            }
        }

        let mag_nifti = if mag_path.exists() {
            Some(mag_path.clone())
        } else if is_complex {
            // Real/imaginary input carries its own magnitude.
            None
        } else {
            warn!(
                "Magnitude file not found (will proceed without): {}",
                mag_path.display()
            );
            None
        };

        let mag_json = mag_nifti.as_ref().and_then(|p| entities::sidecar_path(p));

        echoes.push(EchoFiles {
            echo_number: echo_num,
            phase_nifti: phase_path.clone(),
            phase_json: json_path,
            magnitude_nifti: mag_nifti,
            magnitude_json: mag_json,
            imaginary_nifti,
        });
    }

    let mut by_time: Vec<(EchoFiles, f64)> = echoes.into_iter().zip(echo_times).collect();
    by_time.sort_by(|a, b| a.1.total_cmp(&b.1));
    by_time.truncate(num_echoes.unwrap_or(by_time.len()));
    let (echoes, echo_times) = by_time.into_iter().unzip();
    Ok((echoes, echo_times, b0_tesla, b0_dir))
}

/// Whether discovery put `run`'s echoes in another order than their echo numbers', because their
/// times are not in that order ([`build_echoes`]).
pub fn echoes_reordered(echoes: &[EchoFiles]) -> bool {
    echoes.windows(2).any(|w| w[0].echo_number > w[1].echo_number)
}

/// Two files, sorted by echo, with one echo number (`.nii` beside `.nii.gz`, say): which two.
fn repeated_echo(files: &[(PathBuf, BidsEntities)]) -> Option<String> {
    files.windows(2).find(|w| w[0].1.echo.unwrap_or(1) == w[1].1.echo.unwrap_or(1)).map(|w| format!(
        "echo {} is both {} and {}", w[0].1.echo.unwrap_or(1), w[0].0.display(), w[1].0.display()))
}

/// A magnitude for some echoes and not others is left out, with a warning: the run goes ahead
/// on the phase alone, as one with no magnitude does. The steps that take a magnitude take one
/// for every echo.
fn drop_partial_magnitude(key: &AcquisitionKey, echoes: &mut [EchoFiles]) {
    let missing: Vec<String> = echoes.iter().filter(|e| e.imaginary_nifti.is_none() && e.magnitude_nifti.is_none())
        .map(|e| e.echo_number.to_string()).collect();
    if missing.is_empty() || missing.len() == echoes.len() {
        return;
    }
    warn!("{key}: no magnitude for echo {}; the run goes ahead without magnitude", missing.join(", "));
    for e in echoes.iter_mut() {
        e.magnitude_nifti = None;
        e.magnitude_json = None;
    }
}

/// Discover `MESE` acquisitions and attach each to QSM runs of the same subject/session.
///
/// MESE files are magnitude-only (`sub-XX[_ses-][_acq-][_run-]_echo-N_MESE.nii(.gz)`) so they
/// are not picked up by the phase-based [`discover_runs`] glob. A run keeps `mese = None` when
/// no matching spin-echo acquisition exists.
fn attach_mese(runs: &mut [QsmRun], bids_dir: &Path) {
    let patterns = [
        format!("{}/sub-*/anat/*_MESE.nii*", bids_dir.display()),
        format!("{}/sub-*/ses-*/anat/*_MESE.nii*", bids_dir.display()),
    ];

    // Group MESE magnitude files by acquisition key.
    let mut groups: HashMap<AcquisitionKey, Vec<(PathBuf, BidsEntities)>> = HashMap::new();
    for pattern in &patterns {
        let entries = match glob(pattern) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Some(filename) = entry.file_name().and_then(|f| f.to_str()) else { continue };
            let Some(ent) = entities::parse_entities(filename) else { continue };
            // MESE magnitude images carry no phase part.
            if matches!(ent.part, Some(Part::Phase | Part::Real | Part::Imaginary)) {
                continue;
            }
            groups.entry(ent.acquisition_key()).or_default().push((entry.clone(), ent));
        }
    }

    // Build a MeseRun per acquisition key (sorted by echo time, echo times from sidecars).
    let mut mese_runs: Vec<MeseRun> = Vec::new();
    for (key, mut files) in groups {
        files.sort_by_key(|(_, ent)| ent.echo.unwrap_or(1));
        if let Some(why) = repeated_echo(&files) {
            warn!("Ignoring MESE acquisition {key}: {why}");
            continue;
        }
        let mut magnitude_niftis = Vec::new();
        let mut echo_times = Vec::new();
        for (path, _) in &files {
            let Some(json_path) = entities::sidecar_path(path) else { continue };
            match sidecar::read_sidecar(&json_path) {
                Ok(sc) => {
                    magnitude_niftis.push(path.clone());
                    echo_times.push(sc.echo_time);
                }
                Err(e) => warn!("Skipping MESE echo (bad sidecar {}): {}", json_path.display(), e),
            }
        }
        let mut by_time: Vec<(PathBuf, f64)> = magnitude_niftis.into_iter().zip(echo_times).collect();
        if by_time.windows(2).any(|w| w[0].1 > w[1].1) {
            by_time.sort_by(|a, b| a.1.total_cmp(&b.1));
            log::info!("{key}: spin-echo (MESE) echoes are processed in order of echo time");
        }
        let (magnitude_niftis, echo_times): (Vec<PathBuf>, Vec<f64>) = by_time.into_iter().unzip();
        if magnitude_niftis.len() < 3 {
            if !magnitude_niftis.is_empty() {
                warn!("Ignoring MESE acquisition with <3 usable echoes: {}", key);
            }
            continue;
        }
        // The grid comes from the first echo, read here rather than at processing time so that
        // the geometry travels with the acquisition and anything holding a `MeseRun` can compare
        // it against the GRE. One volume read per MESE acquisition; `read_nifti_dims` would be
        // cheaper but gives no affine, and re-deriving one here would duplicate the qform/sform
        // precedence that `qsm_core::io` already implements.
        let geometry = match qsm_core::io::read_nifti_file(&magnitude_niftis[0]) {
            Ok(nf) => (nf.dims, nf.affine),
            Err(e) => {
                warn!("Ignoring MESE acquisition {} (cannot read {}): {}",
                      key, magnitude_niftis[0].display(), e);
                continue;
            }
        };
        mese_runs.push(MeseRun {
            key, magnitude_niftis, echo_times,
            dims: geometry.0, affine: geometry.1,
        });
    }

    // Attach by subject/session (ignoring acq/run differences between GRE and MESE): the first
    // by name when a session has several, with a warning.
    mese_runs.sort_by_key(|m| m.key.to_string());
    for run in runs.iter_mut() {
        let matches: Vec<&MeseRun> = mese_runs.iter()
            .filter(|m| m.key.subject == run.key.subject && m.key.session == run.key.session)
            .collect();
        if let [first, rest @ ..] = matches.as_slice() {
            if !rest.is_empty() {
                let others: Vec<String> = rest.iter().map(|m| m.key.to_string()).collect();
                warn!("{}: several spin-echo (MESE) acquisitions; using {}, not {}", run.key, first.key, others.join(", "));
            }
            debug!("Attached MESE acquisition {} to run {}", first.key, run.key);
        }
        run.mese = matches.first().map(|m| (*m).clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutils;

    #[test]
    fn test_discover_single_echo() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_single_echo_bids(dir.path());
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].key.subject, "1");
        assert_eq!(runs[0].echoes.len(), 1);
        assert!(runs[0].has_magnitude);
        assert!((runs[0].echo_times[0] - 0.02).abs() < 1e-6);
    }

    #[test]
    fn test_discover_real_imag() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_real_imag_bids(dir.path(), false);
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!(run.key.to_string(), "sub-1_MEGRE");
        assert_eq!(run.echoes.len(), 3);
        // The magnitude comes from the real/imaginary pair, so the run has one without part-mag.
        assert!(run.has_magnitude);
        for (i, e) in run.echoes.iter().enumerate() {
            assert_eq!(e.echo_number, i as u32 + 1);
            assert!(e.phase_nifti.to_string_lossy().ends_with(&format!("echo-{}_part-real_MEGRE.nii", i + 1)));
            assert!(e.imaginary_nifti.as_ref().unwrap().to_string_lossy().ends_with(&format!("echo-{}_part-imag_MEGRE.nii", i + 1)));
            assert!(e.magnitude_nifti.is_none());
        }
        assert_eq!(run.echo_times, vec![0.004, 0.008, 0.012]);
        assert_eq!(scan_bids_tree(dir.path()).unwrap().total_runs(), 1);
    }

    #[test]
    fn test_discover_prefers_phase_over_real_imag() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_real_imag_bids(dir.path(), false);
        testutils::create_mag_phase_twin_bids(dir.path());
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 1);
        assert!(runs[0].echoes.iter().all(|e| e.imaginary_nifti.is_none()
            && e.phase_nifti.to_string_lossy().contains("_part-phase_")
            && e.magnitude_nifti.is_some()));
        assert_eq!(scan_bids_tree(dir.path()).unwrap().total_runs(), 1);
    }

    #[test]
    fn test_discover_real_without_imag_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_real_imag_bids(dir.path(), false);
        fs_err::remove_file(dir.path().join("sub-1/anat/sub-1_echo-2_part-imag_MEGRE.nii")).unwrap();
        let err = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap_err().to_string();
        assert!(err.contains("sub-1_echo-2_part-real_MEGRE.nii has no matching part-imag file"), "{err}");
    }

    #[test]
    fn test_discover_multi_coil_prefers_uncombined() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_coil_bids(dir.path(), 3);
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 1, "scanner-combined duplicate must be dropped: {:?}", runs.iter().map(|r| r.key.to_string()).collect::<Vec<_>>());
        let run = &runs[0];
        assert_eq!(run.key.reconstruction.as_deref(), Some("uncombined"));
        let coils = run.coils.as_ref().expect("coils");
        assert_eq!(coils.len(), 3);
        assert_eq!(coils.iter().map(|c| c.coil_number).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert!(coils.iter().all(|c| c.echoes.len() == 2));
        assert_eq!(run.echoes.len(), 2, "placeholder echoes come from the first coil");
        assert_eq!(run.echo_times.len(), 2);
        assert!(run.has_magnitude);
    }

    #[test]
    fn test_discover_multi_coil_exclude_keeps_combined() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_coil_bids(dir.path(), 2);
        let filter = DiscoveryFilter {
            exclude: Some(vec!["*rec-uncombined*".to_string()]),
            ..Default::default()
        };
        let runs = discover_runs(dir.path(), &filter).unwrap();
        assert_eq!(runs.len(), 1);
        assert!(runs[0].coils.is_none());
        assert_eq!(runs[0].key.reconstruction, None);
        assert_eq!(runs[0].echoes.len(), 2);
    }

    #[test]
    fn test_discover_multi_echo() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].echoes.len(), 3);
        assert_eq!(runs[0].echo_times.len(), 3);
    }

    /// A magnitude missing for a later echo: the run is phase-only, not one whose magnitudes
    /// stand in for each other's echoes.
    #[test]
    fn a_magnitude_missing_for_one_echo_leaves_the_run_without_magnitude() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        fs_err::remove_file(dir.path().join("sub-1/anat/sub-1_echo-2_part-mag_MEGRE.nii")).unwrap();
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs[0].echoes.len(), 3);
        assert!(!runs[0].has_magnitude);
        assert!(runs[0].echoes.iter().all(|e| e.magnitude_nifti.is_none() && e.magnitude_json.is_none()));
    }

    #[test]
    fn test_discover_with_include_filter() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_single_echo_bids(dir.path());
        let filter = DiscoveryFilter {
            include: Some(vec!["sub-99*".to_string()]),
            ..Default::default()
        };
        let runs = discover_runs(dir.path(), &filter).unwrap();
        assert_eq!(runs.len(), 0, "Filter should exclude sub-1");
    }

    #[test]
    fn test_discover_with_exclude_filter() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_single_echo_bids(dir.path());
        let filter = DiscoveryFilter {
            exclude: Some(vec!["*sub-1*".to_string()]),
            ..Default::default()
        };
        let runs = discover_runs(dir.path(), &filter).unwrap();
        assert_eq!(runs.len(), 0, "Exclude should remove sub-1");
    }

    #[test]
    fn test_discover_multi_session() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_session_bids(dir.path());
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert_eq!(runs.len(), 2);
        let sessions: Vec<_> = runs.iter().map(|r| r.key.session.as_deref().unwrap_or("")).collect();
        assert!(sessions.contains(&"pre"));
        assert!(sessions.contains(&"post"));
    }

    #[test]
    fn test_discover_with_session_include() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_session_bids(dir.path());
        let filter = DiscoveryFilter {
            include: Some(vec!["*ses-pre*".to_string()]),
            ..Default::default()
        };
        let runs = discover_runs(dir.path(), &filter).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].key.session.as_deref(), Some("pre"));
    }

    #[test]
    fn test_scan_bids_tree() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_session_bids(dir.path());
        let tree = scan_bids_tree(dir.path()).unwrap();
        assert_eq!(tree.subjects.len(), 1);
        assert_eq!(tree.subjects[0].name, "1");
        assert_eq!(tree.subjects[0].sessions.len(), 2);
        assert_eq!(tree.total_runs(), 2);
        assert_eq!(tree.selected_runs(), 2);
    }

    // --- attaching a MESE, and the grid it brings with it ---

    /// Write `n` MESE echoes with sidecars on the given grid, under an existing `anat` dir.
    fn write_mese_echoes(
        anat: &std::path::Path, n: usize, dims: (usize, usize, usize), affine: [f64; 16],
    ) {
        for echo in 1..=n {
            let path = anat.join(format!("sub-1_echo-{}_MESE.nii", echo));
            let data = vec![100.0f64; dims.0 * dims.1 * dims.2];
            qsm_core::io::save_nifti_to_file(
                &path, &data, dims,
                qsm_core::geometry::voxel_sizes_from_affine(&affine), &affine,
            ).unwrap();
            testutils::write_sidecar(
                &anat.join(format!("sub-1_echo-{}_MESE.json", echo)), 0.01 * echo as f64, 3.0);
        }
    }

    /// The MESE's own grid travels with it. Without this there is nothing to compare against the
    /// GRE, which is how a differently-gridded MESE came to be matched by voxel count alone.
    #[test]
    fn test_attach_mese_records_its_own_grid() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        // A 2D-style spin-echo stack: half the matrix, four times the slice thickness, and
        // nothing like the 8x8x8 1 mm grid the GRE is on.
        let affine = [
            2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        write_mese_echoes(&dir.path().join("sub-1/anat"), 3, (4, 4, 2), affine);

        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        let mese = runs[0].mese.as_ref().expect("the MESE should attach");
        assert_eq!(mese.dims, (4, 4, 2), "its own dims, not the GRE's");
        assert_ne!(mese.dims, runs[0].dims, "the point of the test is that they differ");
        for (i, (got, want)) in mese.affine.iter().zip(affine.iter()).enumerate() {
            assert!((got - want).abs() < 1e-6, "affine[{i}]: got {got}, want {want}");
        }
        assert_eq!(mese.echo_times.len(), 3);
    }

    /// An unreadable MESE is dropped at discovery rather than carrying a geometry nothing could
    /// be derived from into the pipeline.
    #[test]
    fn test_attach_mese_drops_an_unreadable_acquisition() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        let anat = dir.path().join("sub-1/anat");
        write_mese_echoes(&anat, 3, (4, 4, 2), [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        // The sidecars still parse, so the acquisition is found; the volume is not a NIfTI.
        fs_err::write(anat.join("sub-1_echo-1_MESE.nii"), b"not a nifti at all").unwrap();

        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert!(runs[0].mese.is_none(), "a MESE whose grid cannot be read must not attach");
    }

    /// A session with two spin-echo acquisitions uses the first by name, every time.
    #[test]
    fn of_several_mese_acquisitions_the_first_by_name_is_used() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        let anat = dir.path().join("sub-1/anat");
        write_mese_echoes(&anat, 3, (4, 4, 2), [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        for acq in ["c", "a", "b"] {
            for echo in 1..=3 {
                for ext in ["nii", "json"] {
                    fs_err::copy(anat.join(format!("sub-1_echo-{echo}_MESE.{ext}")),
                                 anat.join(format!("sub-1_acq-{acq}_echo-{echo}_MESE.{ext}"))).unwrap();
                }
            }
        }
        for echo in 1..=3 {
            for ext in ["nii", "json"] {
                fs_err::remove_file(anat.join(format!("sub-1_echo-{echo}_MESE.{ext}"))).unwrap();
            }
        }
        for _ in 0..10 {
            let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
            assert_eq!(runs[0].mese.as_ref().unwrap().key.to_string(), "sub-1_acq-a_MESE");
        }
    }

    /// An echo present twice (`.nii` beside `.nii.gz`) is refused, naming both files.
    #[test]
    fn an_echo_found_twice_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        let anat = dir.path().join("sub-1/anat");
        fs_err::copy(anat.join("sub-1_echo-2_part-phase_MEGRE.nii"), anat.join("sub-1_echo-2_part-phase_MEGRE.nii.gz")).unwrap();
        let err = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap_err().to_string();
        assert!(err.contains("echo 2 is both") && err.contains("MEGRE.nii.gz"), "{err}");
    }

    /// Fewer than three echoes cannot fit R2, and are ignored before the grid is ever read.
    #[test]
    fn test_attach_mese_ignores_fewer_than_three_echoes() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        write_mese_echoes(&dir.path().join("sub-1/anat"), 2, (4, 4, 2), [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ]);
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        assert!(runs[0].mese.is_none(), "two echoes are not enough to fit R2");
    }

    #[test]
    fn test_scan_bids_tree_annotates_mese() {
        let dir = tempfile::tempdir().unwrap();
        let anat = dir.path().join("sub-1/anat");
        fs_err::create_dir_all(&anat).unwrap();
        // A MEGRE (phase) run and a same-subject MESE magnitude acquisition.
        for echo in 1..=3 {
            testutils::write_phase(&anat.join(format!("sub-1_echo-{}_part-phase_MEGRE.nii", echo)));
            testutils::write_sidecar(&anat.join(format!("sub-1_echo-{}_part-phase_MEGRE.json", echo)), 0.004 * echo as f64, 3.0);
        }
        for echo in 1..=4 {
            testutils::write_magnitude(&anat.join(format!("sub-1_echo-{}_MESE.nii", echo)));
        }
        let tree = scan_bids_tree(dir.path()).unwrap();
        let display = &tree.subjects[0].runs[0].display;
        assert!(display.contains("MEGRE"), "display: {}", display);
        assert!(display.contains("(+MESE)"), "expected MESE annotation, got: {}", display);
        // The key_string (used for include/exclude filtering) must NOT carry the annotation.
        assert!(!tree.subjects[0].runs[0].key_string.contains("+MESE"));
    }

    /// Echoes numbered out of time order (two interleaved acquisitions, QSMxT#631) are taken in
    /// order of echo time, each with its own files and number; `--num-echoes` keeps the earliest.
    #[test]
    fn echoes_are_taken_in_order_of_echo_time() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_interleaved_echo_bids(dir.path(), None);
        let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
        let run = &runs[0];
        let numbers = |run: &QsmRun| run.echoes.iter().map(|e| e.echo_number).collect::<Vec<_>>();
        assert_eq!(numbers(run), [1, 3, 2]);
        assert_eq!(run.echo_times, [0.004, 0.008, 0.012]);
        for e in &run.echoes {
            let n = e.echo_number;
            assert!(e.phase_nifti.ends_with(format!("sub-1_echo-{n}_part-phase_MEGRE.nii")));
            assert!(e.phase_json.ends_with(format!("sub-1_echo-{n}_part-phase_MEGRE.json")));
            assert!(e.magnitude_nifti.as_ref().unwrap().ends_with(format!("sub-1_echo-{n}_part-mag_MEGRE.nii")));
        }
        let config = qsmxt_engine::PipelineConfig::default();
        assert_eq!(crate::pipeline::requirements::scan_facts(run, &config).echo_numbers, [1, 3, 2]);
        let filter = DiscoveryFilter { num_echoes: Some(2), ..Default::default() };
        assert_eq!(numbers(&discover_runs(dir.path(), &filter).unwrap()[0]), [1, 3]);

        let ordered = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(ordered.path());
        let runs = discover_runs(ordered.path(), &DiscoveryFilter::default()).unwrap();
        assert!(crate::pipeline::requirements::scan_facts(&runs[0], &config).echo_numbers.is_empty(),
                "echoes in order record no numbers, so their keys are unchanged");
    }

    /// A scan marked bipolar in its sidecar, with reordered echoes, is refused before it runs: the
    /// run would turn bipolar correction on itself.
    #[test]
    fn a_bipolar_scan_with_reordered_echoes_is_refused() {
        let config = qsmxt_engine::PipelineConfig::default();
        let refused = |polarity: Option<&str>| {
            let dir = tempfile::tempdir().unwrap();
            testutils::create_interleaved_echo_bids(dir.path(), polarity);
            let runs = discover_runs(dir.path(), &DiscoveryFilter::default()).unwrap();
            crate::pipeline::requirements::check_runs(&runs, &config).err()
                .is_some_and(|e| e.to_string().contains("Bipolar correction cannot run"))
        };
        assert!(refused(Some("bipolar")));
        assert!(!refused(Some("monopolar")));
        assert!(!refused(None));
    }

    #[test]
    fn test_discover_num_echoes_filter() {
        let dir = tempfile::tempdir().unwrap();
        testutils::create_multi_echo_bids(dir.path());
        let filter = DiscoveryFilter {
            num_echoes: Some(2),
            ..Default::default()
        };
        let runs = discover_runs(dir.path(), &filter).unwrap();
        assert_eq!(runs[0].echoes.len(), 2, "Should truncate to 2 echoes");
    }
}
