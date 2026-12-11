use std::path::Path;

use serde::Serialize;

use qsmxt_io::bids::discovery::{self, DiscoveryFilter, QsmRun};
use crate::cli::ValidateArgs;

mod segmentation;

/// Tool (derivatives subdirectory) names that provide a matching file for this run.
fn deriv_tools_with(bids_dir: &Path, run: &QsmRun, suffix_glob: &str, skip_desc: bool) -> Vec<String> {
    let deriv = bids_dir.join("derivatives");
    let mut tools = Vec::new();
    let entries = match fs_err::read_dir(&deriv) {
        Ok(e) => e,
        Err(_) => return tools,
    };
    let sub = format!("sub-{}", run.key.subject);
    let ses = run.key.session.as_ref().map(|s| format!("ses-{}", s));
    for e in entries.flatten() {
        let td = e.path();
        if !td.is_dir() {
            continue;
        }
        let anat = match &ses {
            Some(s) => td.join(&sub).join(s).join("anat"),
            None => td.join(&sub).join("anat"),
        };
        let pattern = format!("{}/{}", anat.display(), suffix_glob);
        if let Ok(paths) = glob::glob(&pattern) {
            let hit = paths
                .filter_map(|r| r.ok())
                .any(|p| !skip_desc || !p.to_string_lossy().contains("desc-"));
            if hit {
                if let Some(name) = td.file_name().and_then(|n| n.to_str()) {
                    tools.push(name.to_string());
                }
            }
        }
    }
    tools.sort();
    tools.dedup();
    tools
}

fn yes_no(ok: bool, reason_if_no: &str) -> String {
    if ok {
        "yes".to_string()
    } else {
        format!("no  — {}", reason_if_no)
    }
}

fn fmt_list(tools: &[String]) -> String {
    if tools.is_empty() {
        "none".to_string()
    } else {
        tools.join(", ")
    }
}

pub fn execute(args: ValidateArgs) -> qsmxt_io::Result<()> {
    let filter = DiscoveryFilter {
        include: args.filter.include,
        exclude: args.filter.exclude,
        ..Default::default()
    };

    let runs = match discovery::discover_runs(&args.bids_dir, &filter) {
        Err(e) if args.json => {
            print_json(&DatasetReport::failed(&args.bids_dir, e.to_string()));
            return Err(e);
        }
        r => r?,
    };

    if runs.is_empty() {
        let e = discovery::no_runs(&args.bids_dir, &filter);
        if args.json {
            print_json(&DatasetReport::failed(&args.bids_dir, e.to_string()));
            return Err(e);
        }
        println!("Expected BIDS structure:");
        println!("  sub-*/[ses-*/]anat/*_part-phase_*.nii[.gz]");
        println!("  with matching JSON sidecars containing EchoTime and MagneticFieldStrength");
        println!();
        println!("Optional, for source separation (chi-separation) and relaxometry:");
        println!("  sub-*/[ses-*/]anat/*_part-mag_*.nii[.gz]   (magnitude — R2*/T2*, SWI, GRE-only separation)");
        println!("  sub-*/[ses-*/]anat/*_echo-*_MESE.nii[.gz]  (multi-echo spin-echo — R2, hence R2' for separation)");
        println!("  derivatives/<tool>/.../anat/*_Chimap|_R2map|_R2primemap|_mask.nii  (bring-your-own inputs)");
        println!();
        return Err(e);
    }

    let reports: Vec<RunReport> = runs.iter().map(|run| RunReport::of(&args.bids_dir, run)).collect();
    if args.json {
        print_json(&DatasetReport::of(&args.bids_dir, reports));
        return Ok(());
    }

    let mut subjects: Vec<&str> = runs.iter().map(|r| r.key.subject.as_str()).collect();
    subjects.sort();
    subjects.dedup();

    println!("BIDS directory: {}", args.bids_dir.display());
    println!("Subjects: {}", subjects.len());
    println!("Total runs: {}", runs.len());
    println!();

    for (run, report) in runs.iter().zip(&reports) {
        print_run(run, report);
    }

    Ok(())
}

/// `qsmxt validate --json`'s report of `bids_dir`, in-process (`qsmxt web`, `qsmxt serve`).
pub(crate) fn report_json(bids_dir: &Path) -> serde_json::Value {
    let report = match discovery::discover_runs(bids_dir, &DiscoveryFilter::default()) {
        Err(e) => DatasetReport::failed(bids_dir, e.to_string()),
        Ok(runs) if runs.is_empty() => DatasetReport::failed(bids_dir, discovery::no_runs(bids_dir, &DiscoveryFilter::default()).to_string()),
        Ok(runs) => DatasetReport::of(bids_dir, runs.iter().map(|run| RunReport::of(bids_dir, run)).collect()),
    };
    serde_json::to_value(report).unwrap_or_default()
}

fn print_json(report: &DatasetReport) {
    // Serialising plain data cannot fail.
    println!("{}", serde_json::to_string_pretty(report).unwrap_or_default());
}

/// What `qsmxt validate --json` prints: the dataset, each run's report, and whether QSM can run.
#[derive(Debug, Serialize)]
struct DatasetReport {
    bids_dir: String,
    /// At least one run QSMxT can reconstruct.
    qsm_ready: bool,
    subjects: Vec<String>,
    sessions: Vec<String>,
    runs: Vec<RunReport>,
    /// What stops or limits processing, in words, per run (each prefixed with its run's key).
    problems: Vec<String>,
}

impl DatasetReport {
    fn of(bids_dir: &Path, runs: Vec<RunReport>) -> Self {
        let mut subjects: Vec<String> = runs.iter().map(|r| r.subject.clone()).collect();
        subjects.sort();
        subjects.dedup();
        let mut sessions: Vec<String> = runs.iter().filter_map(|r| r.session.clone()).collect();
        sessions.sort();
        sessions.dedup();
        let problems = runs.iter().flat_map(|r| r.problems.iter().map(move |p| format!("{}: {p}", r.key))).collect();
        // Ready when some run can reconstruct QSM, not merely when runs were found.
        let qsm_ready = runs.iter().any(|r| r.capabilities.qsm.ok);
        DatasetReport { bids_dir: bids_dir.display().to_string(), qsm_ready, subjects, sessions, runs, problems }
    }

    fn failed(bids_dir: &Path, why: String) -> Self {
        DatasetReport {
            bids_dir: bids_dir.display().to_string(), qsm_ready: false, subjects: Vec::new(),
            sessions: Vec::new(), runs: Vec::new(), problems: vec![why],
        }
    }
}

/// Whether a run can make one output, and how, or why not.
#[derive(Debug, Clone, Serialize)]
struct Capability {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    how: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl Capability {
    fn yes() -> Self {
        Capability { ok: true, how: None, reason: None }
    }

    fn unless(problem: Option<String>) -> Self {
        Capability { ok: problem.is_none(), how: None, reason: problem }
    }

    fn when(ok: bool, reason: &str) -> Self {
        Capability { ok, how: None, reason: (!ok).then(|| reason.to_string()) }
    }

    /// The human report's column: "yes", or "no  — why".
    fn text(&self) -> String {
        yes_no(self.ok, self.reason.as_deref().unwrap_or(""))
    }
}

#[derive(Debug, Serialize)]
struct Capabilities {
    qsm: Capability,
    r2star: Capability,
    /// Only for a run with a MESE acquisition.
    #[serde(skip_serializing_if = "Option::is_none")]
    r2_mese: Option<Capability>,
    swi: Capability,
    chisep_r2star_qsm: Capability,
    chisep_decompose: Capability,
    /// The R2'-based separations (chi-sep-ilsqr/medi, wavesep, hc-chisep).
    chisep_r2prime: Capability,
    /// `--do-segmentation`: a supplied dseg, or SynthSeg on the magnitude ([`segmentation`]).
    segmentation: Capability,
}

#[derive(Debug, Serialize)]
struct BringYourOwn {
    masks: Vec<String>,
    qsm: Vec<String>,
    r2: Vec<String>,
    r2prime: Vec<String>,
    segmentation: Vec<String>,
}

/// A run's images, by echo; for uncombined coils, the first coil's, and every coil's in `coils`.
#[derive(Debug, Serialize)]
struct RunImages {
    phase: Vec<std::path::PathBuf>,
    magnitude: Vec<std::path::PathBuf>,
    coils: Vec<CoilImages>,
}

/// One uncombined receive coil's images, by echo.
#[derive(Debug, Serialize)]
struct CoilImages {
    coil: u32,
    phase: Vec<std::path::PathBuf>,
    magnitude: Vec<std::path::PathBuf>,
}

/// A run's protocol and scanner, from its first echo's sidecar (the magnitude's, else the phase's).
fn acquisition_text(run: &QsmRun) -> (Option<String>, Option<String>) {
    let Some(first) = run.echoes.first() else { return (None, None) };
    let read = |p: &std::path::Path| fs_err::read_to_string(p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    let Some(side) = first.magnitude_json.as_deref().and_then(read).or_else(|| read(&first.phase_json)) else { return (None, None) };
    let text = |k: &str| side.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let protocol = text("ProtocolName").or_else(|| text("SeriesDescription"));
    let scanner = [text("Manufacturer"), text("ManufacturersModelName")].into_iter().flatten().collect::<Vec<_>>().join(" ");
    (protocol, Some(scanner).filter(|s| !s.is_empty()))
}

#[derive(Debug, Serialize)]
struct MeseReport {
    echoes: usize,
    echo_times_s: Vec<f64>,
}

/// A pipeline of the TUI's Pipeline tab (`--pipeline`), and whether it runs on this scan.
#[derive(Debug, Serialize)]
struct PipelineReport {
    id: &'static str,
    name: &'static str,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// One run: its acquisition, what it can make, and the inputs found for it. The human report
/// ([`print_run`]) and `--json` are both made from it.
#[derive(Debug, Serialize)]
struct RunReport {
    key: String,
    subject: String,
    session: Option<String>,
    acquisition: Option<String>,
    run: Option<String>,
    echoes: usize,
    echo_times_s: Vec<f64>,
    dims: [usize; 3],
    voxel_size_mm: Option<[f64; 3]>,
    field_strength_t: f64,
    b0_direction: [f64; 3],
    /// "sidecar" or "affine".
    b0_direction_from: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    obliquity_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    b0_tilt_deg: Option<f64>,
    /// The sidecar's `ProtocolName`, else its `SeriesDescription`.
    protocol: Option<String>,
    /// The sidecar's `Manufacturer` and `ManufacturersModelName`.
    scanner: Option<String>,
    images: RunImages,
    phase: bool,
    magnitude: bool,
    mese: Option<MeseReport>,
    capabilities: Capabilities,
    bring_your_own: BringYourOwn,
    pipelines: Vec<PipelineReport>,
    problems: Vec<String>,
}

impl RunReport {
    fn of(bids_dir: &Path, run: &QsmRun) -> Self {
        let has_mag = run.has_magnitude;
        let mese = run.mese.as_ref();
        // One read of the first echo per run, shared by the grid line and the B0 block.
        // The volume itself is dropped immediately; only the geometry is kept.
        //
        // Voxel sizes are `pixdim`, via `NiftiData::voxel_size` — deliberately, because that is
        // the field the pipeline carries into `RunMetadata` and builds the dipole kernel from on
        // the acquired grid. Deriving them from the affine instead would read better but would
        // report a number the reconstruction does not use when a header has the two disagreeing.
        // (A run that gets resampled to axial reconstructs on `axial_grid_for`'s spacings, which
        // *are* affine-derived; this describes the data as acquired.)
        let gre_geometry = qsm_core::io::read_nifti_file(&run.echoes[0].phase_nifti)
            .map(|n| (n.voxel_size, n.affine))
            .ok();
        let (b0_direction, b0_direction_from, obliquity_deg, b0_tilt_deg) = match run.b0_dir {
            Some((x, y, z)) => ([x, y, z], "sidecar", None, None),
            None => {
                let affine = gre_geometry.map(|(_, a)| a)
                    .unwrap_or([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
                let (x, y, z) = qsm_core::geometry::b0_direction_from_affine(&affine);
                let obliquity = qsm_core::geometry::obliquity_from_affine(&affine);
                let tilt = qsm_core::geometry::b0_angle_from_affine(&affine);
                ([x, y, z], "affine", Some(obliquity), Some(tilt))
            }
        };

        // Bring-your-own inputs discoverable under derivatives/.
        let byo = BringYourOwn {
            masks: deriv_tools_with(bids_dir, run, "*_mask.nii*", false),
            qsm: deriv_tools_with(bids_dir, run, "*_Chimap.nii*", true),
            r2: deriv_tools_with(bids_dir, run, "*_R2map.nii*", false),
            r2prime: deriv_tools_with(bids_dir, run, "*_R2primemap.nii*", false),
            segmentation: deriv_tools_with(bids_dir, run, "*_dseg.nii*", false),
        };

        // Capability derivations: the same rules `qsmxt run` refuses requested outputs by.
        let config = qsmxt_engine::PipelineConfig::default();
        let facts = qsmxt_io::pipeline::requirements::scan_facts(run, &config);
        let arlo = qsmxt_engine::requirements::arlo_problem(&facts);
        let r2star_ok = arlo.is_none();
        let mese_problem = qsmxt_engine::requirements::mese_problem(&facts);
        let r2prime_reason = if r2star_ok {
            "no usable MESE acquisition and no custom R2'/R2 map"
        } else {
            "needs R2' (≥3-echo magnitude for R2*, plus MESE or a custom R2'/R2 map)"
        };
        let chisep_r2prime = if !byo.r2prime.is_empty() {
            Capability { ok: true, how: Some(format!("custom R2' map: {}", fmt_list(&byo.r2prime))), reason: None }
        } else if mese.is_some() && r2star_ok && mese_problem.is_none() {
            Capability { ok: true, how: Some("R2' computed from MESE".to_string()), reason: None }
        } else if r2star_ok && !byo.r2.is_empty() {
            Capability { ok: true, how: Some(format!("R2* + custom R2 map: {}", fmt_list(&byo.r2))), reason: None }
        } else {
            Capability::when(false, r2prime_reason)
        };
        let capabilities = Capabilities {
            qsm: Capability::yes(),
            r2star: Capability::unless(arlo.clone()),
            r2_mese: mese.map(|_| Capability::unless(mese_problem.clone())),
            swi: Capability::when(has_mag, "needs magnitude"),
            chisep_r2star_qsm: Capability::when(r2star_ok, &format!("R2* {}", arlo.as_deref().unwrap_or(""))),
            chisep_decompose: Capability::when(has_mag, "needs multi-echo magnitude"),
            chisep_r2prime,
            segmentation: {
                let seg = segmentation::segmentation(&facts, &config, &byo.segmentation, cfg!(feature = "dl"));
                Capability { ok: seg.ok, how: seg.how, reason: seg.reason }
            },
        };

        let (protocol, scanner) = acquisition_text(run);
        let mut problems = Vec::new();
        if !has_mag {
            problems.push("no magnitude images: some algorithms may not work".to_string());
        }
        RunReport {
            key: run.key.to_string(),
            subject: run.key.subject.clone(),
            session: run.key.session.clone(),
            acquisition: run.key.acquisition.clone(),
            run: run.key.run.clone(),
            echoes: run.echoes.len(),
            echo_times_s: run.echo_times.clone(),
            dims: [run.dims.0, run.dims.1, run.dims.2],
            voxel_size_mm: gre_geometry.map(|((x, y, z), _)| [x, y, z]),
            field_strength_t: run.magnetic_field_strength,
            b0_direction, b0_direction_from, obliquity_deg, b0_tilt_deg,
            protocol, scanner,
            images: RunImages {
                phase: run.echoes.iter().map(|e| e.phase_nifti.clone()).collect(),
                magnitude: run.echoes.iter().filter_map(|e| e.magnitude_nifti.clone()).collect(),
                coils: run.coils.iter().flatten().map(|c| CoilImages {
                    coil: c.coil_number,
                    phase: c.echoes.iter().map(|e| e.phase_nifti.clone()).collect(),
                    magnitude: c.echoes.iter().filter_map(|e| e.magnitude_nifti.clone()).collect(),
                }).collect(),
            },
            phase: true,
            magnitude: has_mag,
            mese: mese.map(|m| MeseReport { echoes: m.echo_times.len(), echo_times_s: m.echo_times.clone() }),
            capabilities,
            bring_your_own: byo,
            pipelines: pipelines_for(run, &config),
            problems,
        }
    }
}

/// Each pipeline of the Pipeline tab, completed on this run's scan and checked as `qsmxt run
/// --pipeline <id>` would check it before starting.
fn pipelines_for(run: &QsmRun, config: &qsmxt_engine::PipelineConfig) -> Vec<PipelineReport> {
    let view = qsmxt_engine::schema::ViewFacts::from(&qsmxt_io::pipeline::requirements::scan_facts(run, config));
    qsmxt_engine::pipelines::pipelines().into_iter().map(|p| {
        let reason = if let Some(why) = qsmxt_engine::pipelines::unavailable(config, p.id) {
            Some(why.to_string())
        } else {
            match qsmxt_engine::pipelines::target(config, p.id, &view) {
                Err(e) => Some(e),
                Ok(chosen) => {
                    let facts = qsmxt_io::pipeline::requirements::scan_facts(run, &chosen);
                    let check = qsmxt_engine::requirements::scan_check(&facts, &chosen);
                    (!check.errors.is_empty()).then(|| check.errors.join("; "))
                }
            }
        };
        PipelineReport { id: p.id, name: p.name, ok: reason.is_none(), reason }
    }).collect()
}

/// One run's human report, from its [`RunReport`].
fn print_run(run: &QsmRun, r: &RunReport) {
    let c = &r.capabilities;
    println!("  {}", run.key);
    println!("    Echoes: {}", r.echoes);
    println!("    Echo times: {:?} s", run.echo_times);
    println!("    {}", volume_line(run.dims, r.voxel_size_mm.map(|[x, y, z]| (x, y, z))));
    println!("    Field strength: {:.1} T", r.field_strength_t);
    let [x, y, z] = r.b0_direction;
    match (r.obliquity_deg, r.b0_tilt_deg) {
        (Some(obliquity), Some(tilt)) => {
            println!("    B0 direction: ({x:.2}, {y:.2}, {z:.2}) (from the affine)");
            println!("    Obliquity:    {obliquity:.1}° (B0 {tilt:.1}° off the slice normal)");
        }
        _ => println!("    B0 direction: ({x:.2}, {y:.2}, {z:.2}) (from sidecar)"),
    }
    println!("    Magnitude: {}", if r.magnitude { "present" } else { "MISSING (some algorithms may not work)" });
    match run.mese.as_ref() {
        Some(m) => println!("    MESE (spin-echo): present ({} echoes, {:?} s)", m.echo_times.len(), m.echo_times),
        None => println!("    MESE (spin-echo): not found"),
    }

    println!("    Capabilities:");
    println!("      QSM reconstruction:  yes");
    println!("      R2*/T2* mapping:     {}", c.r2star.text());
    if let Some(Capability { ok: false, reason: Some(why), .. }) = &c.r2_mese {
        println!("      R2 from the MESE:    no  — {why}");
    }
    println!("      SWI:                 {}", c.swi.text());
    match (&c.segmentation.how, &c.segmentation.reason) {
        (Some(how), _) => println!("      Segmentation:        yes ({how})"),
        (None, why) => println!("      Segmentation:        no  — {}", why.as_deref().unwrap_or("")),
    }
    println!("      Susceptibility source separation:");
    println!("        r2star-qsm (GRE):  {}", c.chisep_r2star_qsm.text());
    println!("        decompose  (GRE):  {}", c.chisep_decompose.text());
    let r2prime_how = match &c.chisep_r2prime {
        Capability { ok: true, how: Some(how), .. } => format!("yes ({how})"),
        other => other.text(),
    };
    println!("        R2'-based (chi-sep-ilsqr/medi, wavesep, hc-chisep):");
    println!("          {}", r2prime_how);

    let b = &r.bring_your_own;
    println!("    Bring-your-own inputs (derivatives/):");
    println!("      masks:   {}", fmt_list(&b.masks));
    println!("      QSM:     {}", fmt_list(&b.qsm));
    println!("      R2 map:  {}", fmt_list(&b.r2));
    println!("      R2' map: {}", fmt_list(&b.r2prime));
    println!("      segmentation: {}", fmt_list(&b.segmentation));
    println!();
}

/// The grid line for one run: dimensions always, voxel sizes when the first echo could be read.
///
/// Dimensions come from the header at discovery, so they stand even when the volume cannot be
/// read back here — the two are worth reporting independently rather than losing both.
fn volume_line(dims: (usize, usize, usize), voxel_size: Option<(f64, f64, f64)>) -> String {
    let (nx, ny, nz) = dims;
    match voxel_size {
        Some((vx, vy, vz)) => format!("Volume: {nx}x{ny}x{nz}, {vx:.2}x{vy:.2}x{vz:.2}mm"),
        None => format!("Volume: {nx}x{ny}x{nz} (voxel size unavailable: cannot read the first echo)"),
    }
}

#[cfg(test)]
mod tests {
    use super::volume_line;

    /// `--json` carries what the human report says, as data a front end can read: the subjects,
    /// each run's echoes and field strength, what it can make, and the pipelines that run on it.
    #[test]
    fn the_json_report_describes_the_dataset_as_data() {
        let dir = tempfile::tempdir().unwrap();
        let bids = qsmxt_io::testutils::create_multi_echo_bids(dir.path());
        let runs = qsmxt_io::bids::discovery::discover_runs(&bids, &Default::default()).unwrap();
        let reports = runs.iter().map(|r| super::RunReport::of(&bids, r)).collect();
        let json = serde_json::to_value(super::DatasetReport::of(&bids, reports)).unwrap();
        assert_eq!(json["qsm_ready"], true, "{json:#}");
        assert_eq!(json["subjects"], serde_json::json!(["1"]));
        let run = &json["runs"][0];
        assert_eq!(run["key"], "sub-1_MEGRE");
        assert_eq!(run["echoes"], 3);
        assert_eq!(run["field_strength_t"], 3.0);
        assert_eq!(run["magnitude"], true);
        assert_eq!(run["capabilities"]["qsm"]["ok"], true);
        assert_eq!(run["capabilities"]["swi"]["ok"], true);
        let defaults = run["pipelines"].as_array().unwrap().iter().find(|p| p["id"] == "qsmxt-defaults").unwrap();
        assert_eq!(defaults["ok"], true, "{defaults:#}");
    }

    /// A per-coil run's images: the first coil's echoes as its images, and every coil's in `coils`.
    #[test]
    fn the_json_report_lists_every_coils_images() {
        let dir = tempfile::tempdir().unwrap();
        let bids = qsmxt_io::testutils::create_multi_coil_bids(dir.path(), 2);
        let runs = qsmxt_io::bids::discovery::discover_runs(&bids, &Default::default()).unwrap();
        let run = runs.iter().find(|r| r.coils.is_some()).unwrap();
        let json = serde_json::to_value(super::RunReport::of(&bids, run)).unwrap();
        let images = &json["images"];
        assert_eq!(images["phase"].as_array().unwrap().len(), 2, "{images:#}");
        let coils = images["coils"].as_array().unwrap();
        assert_eq!(coils.iter().map(|c| c["coil"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
        for c in coils {
            assert_eq!((c["phase"].as_array().unwrap().len(), c["magnitude"].as_array().unwrap().len()), (2, 2));
            let coil = format!("_coil-{:02}_", c["coil"].as_u64().unwrap());
            assert!(c["phase"].as_array().unwrap().iter().all(|p| p.as_str().unwrap().contains(&coil)), "{c:#}");
        }
    }

    /// A directory with no runs still prints a report, saying why.
    #[test]
    fn the_json_report_of_an_empty_directory_says_why() {
        let json = serde_json::to_value(super::DatasetReport::failed(std::path::Path::new("/x"), "no runs".into())).unwrap();
        assert_eq!(json["qsm_ready"], false);
        assert_eq!(json["problems"], serde_json::json!(["no runs"]));
    }

    /// The same shape the runner logs its `Volume:` line in, so the two can be read against each
    /// other. Anisotropic on purpose: a thick-slice stack is where a wrong spacing would matter.
    #[test]
    fn the_volume_line_reports_dims_and_spacings() {
        assert_eq!(
            volume_line((184, 256, 128), Some((0.8, 0.8, 3.0))),
            "Volume: 184x256x128, 0.80x0.80x3.00mm",
        );
    }

    /// An unreadable first echo loses the spacings but not the dimensions, which came from the
    /// header at discovery.
    #[test]
    fn the_volume_line_keeps_the_dims_when_the_voxel_size_is_unknown() {
        let line = volume_line((64, 64, 20), None);
        assert!(line.starts_with("Volume: 64x64x20 "), "dims should survive: {line}");
        assert!(line.contains("voxel size unavailable"), "and say what is missing: {line}");
    }
}
