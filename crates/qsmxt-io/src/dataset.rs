//! The dataset-level files of a run: the BIDS derivative description, README and `.bidsignore`,
//! the dataset's methods text and pipeline graph, the reference summary and cohort figures, and
//! cleaning a run's intermediates.

use log::{info, warn};

use crate::bids::derivatives::DerivativeOutputs;
use crate::bids::discovery;
use qsmxt_engine::PipelineConfig;

/// The dataset-level files written whatever happens to the runs: the BIDS derivative
/// description (required for a valid derivative dataset), `.bidsignore` and README, the resolved
/// configuration, and the methods text and pipeline graph as planned for `runs`. Once the runs
/// are done, [`write_dataset_summary`] replaces the last two with what the runs did.
pub fn write_dataset_files(
    derivatives_dir: &std::path::Path, bids_dir: &std::path::Path, config: &PipelineConfig,
    runs: &[discovery::QsmRun],
) -> crate::Result<()> {
    crate::bids::dataset_description::write(derivatives_dir, bids_dir)?;
    crate::bids::dataset_description::write_bidsignore(derivatives_dir)?;
    crate::bids::dataset_description::write_readme(derivatives_dir)?;
    write_pipeline_config(derivatives_dir, config)?;
    write_planned(derivatives_dir, config, runs)
}

/// The first line of a methods text written before its runs are done: the text as planned, or
/// from the runs finished so far. A methods text without it is final. An HTML comment, so it does
/// not show where the Markdown is rendered.
pub const PROVISIONAL: &str = "<!-- qsmxt: provisional -->";

/// Write a methods text to `path` (atomically), marked [`PROVISIONAL`] when it is.
pub fn write_methods(path: &std::path::Path, text: &str, provisional: bool) -> std::io::Result<()> {
    if provisional {
        crate::write_atomic(path, format!("{PROVISIONAL}\n{text}"))
    } else {
        crate::write_atomic(path, text)
    }
}

/// Whether the methods text at `path` is provisional ([`PROVISIONAL`]).
pub fn is_provisional(path: &std::path::Path) -> bool {
    fs_err::read_to_string(path).is_ok_and(|t| t.lines().next() == Some(PROVISIONAL))
}

/// The dataset's methods text (provisional) and pipeline graph as planned for `runs`, written
/// before any step runs; the runs' records replace them as runs finish ([`update_methods_so_far`])
/// and once all are done ([`write_dataset_summary`]).
pub fn write_planned(derivatives_dir: &std::path::Path, config: &PipelineConfig, runs: &[discovery::QsmRun]) -> crate::Result<()> {
    fs_err::create_dir_all(derivatives_dir)?;
    write_methods(&derivatives_dir.join("methods.md"), &qsmxt_engine::methods::generate_methods(config), true)?;
    if let Some(graph) = dataset_graph(config, runs) {
        crate::bids::derivatives::write_graph(&DerivativeOutputs::new(derivatives_dir).dataset_graph_path(), &graph)?;
    }
    Ok(())
}

/// After a run finishes: the dataset's methods text from the runs finished so far (their current
/// records), still provisional. Runs finishing at once take turns; nothing is written while no
/// run has a record.
pub fn update_methods_so_far(derivatives_dir: &std::path::Path, config: &PipelineConfig) -> crate::Result<()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let records = current_run_records(derivatives_dir, config);
    let config = &as_completed(config, &records);
    let done: Vec<_> = records.into_iter()
        .map(|(_, file)| (planned_on(config, &file.scan), file.scan, file.record))
        .collect();
    let inputs: Vec<_> = done.iter().map(|(p, f, r)| (p, f, r)).collect();
    if let Some(summary) = qsmxt_engine::dataset::summarise(config, &inputs, "qsmxt") {
        write_methods(&derivatives_dir.join("methods.md"), &summary.methods.to_markdown(), true)?;
    }
    Ok(())
}

/// Writes the resolved configuration to `pipeline_config.toml` in `derivatives_dir` and returns
/// its path: the settings the pipeline uses ([`PipelineConfig::to_settings_file`]), which read
/// back as the config the run took. A configuration that cannot be serialised is an error, not an
/// empty file that would silently run every job on the defaults.
pub fn write_pipeline_config(derivatives_dir: &std::path::Path, config: &PipelineConfig) -> crate::Result<std::path::PathBuf> {
    let toml = config.to_settings_file(crate::version::describe_version()).map_err(|e| crate::error::QsmxtError::Config(format!("pipeline_config.toml: {e}")))?;
    let path = derivatives_dir.join("pipeline_config.toml");
    fs_err::write(&path, toml)?;
    Ok(path)
}

/// The dataset's methods text and pipeline graph from what its runs did
/// ([`qsmxt_engine::dataset::summarise`]), over every current run record in the output
/// directory ([`current_run_records`]), whichever invocation processed it. `methods.md` and
/// `pipeline.mmd`/`.svg` are replaced, and `changes/` is rebuilt to hold the runs that are
/// exceptions among them: each one's methods text and its graph as it ran. With no current
/// record, the planned files stay.
pub fn write_dataset_summary(derivatives_dir: &std::path::Path, config: &PipelineConfig) -> crate::Result<()> {
    use crate::bids::derivatives::write_graph;
    let output = DerivativeOutputs::new(derivatives_dir);
    let records = current_run_records(derivatives_dir, config);
    let config = &as_completed(config, &records);
    let done: Vec<(String, qsmxt_engine::plan::Plan, qsmxt_engine::scan::ScanFacts, qsmxt_engine::record::RunRecord)> =
        records.into_iter()
            .map(|(name, file)| (name, planned_on(config, &file.scan), file.scan, file.record))
            .collect();
    let inputs: Vec<_> = done.iter().map(|(_, p, f, r)| (p, f, r)).collect();
    let Some(summary) = qsmxt_engine::dataset::summarise(config, &inputs, "qsmxt") else { return Ok(()) };
    write_methods(&derivatives_dir.join("methods.md"), &summary.methods.to_markdown(), false)?;
    write_graph(&output.dataset_graph_path(), &summary.graph)?;
    let changes = output.changes_dir();
    if changes.exists() {
        fs_err::remove_dir_all(&changes)?;
    }
    for &i in &summary.changed {
        let name = &done[i].0;
        fs_err::create_dir_all(&changes)?;
        fs_err::write(output.change_path(name, false), summary.runs[i].methods.to_markdown())?;
        write_graph(&output.change_path(name, true), &summary.runs[i].after)?;
    }
    info!("Methods and pipeline graph from {} run(s)", done.len());
    if !summary.changed.is_empty() {
        info!("{} run(s) processed differently from the rest -> {}", summary.changed.len(), changes.display());
    }
    Ok(())
}

/// The configuration the runs in `records` took, for the text about them all: `config` as their
/// scans completed it ([`crate::pipeline::requirements::completed_on`]) when it completed alike on
/// all of them, else `config` as given.
fn as_completed(config: &PipelineConfig, records: &[(String, crate::pipeline::runner::RunRecordFile)]) -> PipelineConfig {
    let completed: Vec<PipelineConfig> = records.iter()
        .map(|(_, file)| crate::pipeline::requirements::completed_on(config, &file.scan)).collect();
    let same = |a: &PipelineConfig, b: &PipelineConfig| serde_json::to_value(a).ok() == serde_json::to_value(b).ok();
    match completed.first() {
        Some(first) if completed.iter().all(|c| same(c, first)) => first.clone(),
        _ => config.clone(),
    }
}

/// A done run's plan: `config` as its scan completed it, on that scan.
fn planned_on(config: &PipelineConfig, facts: &qsmxt_engine::scan::ScanFacts) -> qsmxt_engine::plan::Plan {
    qsmxt_engine::plan::plan(&crate::pipeline::requirements::completed_on(config, facts), facts)
}

/// Every current run record under `workflow/` (`*_runrecord.json`), by the run's name (its BIDS
/// basename), in path order. A record is current when the pipeline state beside it
/// (`.pipeline_state.json`) says its run completed under `config`: a run since processed with
/// other settings, or one whose latest attempt did not finish, is left out, so a record can
/// only describe outputs that are there now. Unreadable records, and records written before
/// they carried the run's scan facts, are left out with a warning.
pub fn current_run_records(
    derivatives_dir: &std::path::Path, config: &PipelineConfig,
) -> Vec<(String, crate::pipeline::runner::RunRecordFile)> {
    const SUFFIX: &str = "_runrecord.json";
    let pattern = derivatives_dir.join("workflow").join("**").join(format!("*{SUFFIX}"));
    let mut paths: Vec<std::path::PathBuf> = glob::glob(&pattern.to_string_lossy())
        .map(|g| g.flatten().collect()).unwrap_or_default();
    paths.sort();
    let mut out = Vec::new();
    for path in paths {
        let Some(name) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(SUFFIX)) else { continue };
        let state = path.with_file_name(".pipeline_state.json");
        if let Err(why) = crate::pipeline::graph::state_completed_under(&state, config) {
            log::debug!("{name}: its run record is not current: the run {why}");
            continue;
        }
        match fs_err::read_to_string(&path).map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<crate::pipeline::runner::RunRecordFile>(&t).map_err(|e| e.to_string())) {
            Ok(mut file) => {
                // A record from before findings carried their kind: the kind follows the strength.
                for r in &mut file.record.recommendations {
                    r.finding.kind = r.finding.strength.kind();
                }
                out.push((name.to_string(), file))
            }
            Err(e) => warn!("{name}: its run record cannot be read ({}: {e}); re-run it to include it", path.display()),
        }
    }
    out
}

/// The pipeline the dataset's runs will take, as planned from each run's scan: the graph they
/// share, or, where their scans make them differ, all of them merged
/// ([`qsmxt_engine::pipeline_graph::PipelineGraph::merged`]).
pub fn dataset_graph(config: &PipelineConfig, runs: &[discovery::QsmRun]) -> Option<qsmxt_engine::pipeline_graph::PipelineGraph> {
    let graphs: Vec<_> = runs.iter().map(|run| {
        let facts = crate::pipeline::requirements::scan_facts(run, config);
        let plan = qsmxt_engine::plan::plan(config, &facts);
        qsmxt_engine::pipeline_graph::pipeline_graph(&plan, config, &facts, None)
    }).collect();
    qsmxt_engine::pipeline_graph::PipelineGraph::merged(&graphs)
}

/// The grid a run of `config` (completed on the scan, [`crate::pipeline::runner::planned`]) is
/// reconstructed on, as its load step decides it, without running it: from the first phase
/// image's header ([`qsmxt_engine::scan::resolve_geometry`]), and whether the phase is in radians
/// from the phase itself ([`qsmxt_engine::stages::phase::RadiansCheck`], each echo in turn until
/// one says it is not). With it, [`qsmxt_engine::pipeline_graph::pipeline_graph`] draws the
/// resampling and phase scaling as the run takes them rather than as conditional.
pub fn planned_grid(
    run: &discovery::QsmRun, config: &PipelineConfig, facts: &qsmxt_engine::scan::ScanFacts,
) -> crate::Result<qsmxt_engine::scan::RunMetadata> {
    let read = |path: &std::path::Path| qsm_core::io::read_nifti_file(path)
        .map_err(|e| crate::error::QsmxtError::NiftiIo(format!("{}: {e}", path.display())));
    let first = run.echoes.first()
        .ok_or_else(|| crate::error::QsmxtError::Config(format!("{} has no echoes", run.key)))?;
    let mut header = read(&first.phase_nifti)?;
    let mut meta = qsmxt_engine::scan::resolve_geometry(header.dims, header.voxel_size, header.affine, facts, config);
    // Real and imaginary parts make phase in radians: no check, as in the load step.
    if facts.real_imaginary && facts.n_coils <= 1 {
        return Ok(meta);
    }
    let phases: Vec<&std::path::Path> = match &run.coils {
        Some(coils) if coils.len() > 1 => coils.iter().flat_map(|c| c.echoes.iter().map(|e| e.phase_nifti.as_path())).collect(),
        _ => run.echoes.iter().map(|e| e.phase_nifti.as_path()).collect(),
    };
    let mut check = qsmxt_engine::stages::phase::RadiansCheck::default();
    let mut in_radians = true;
    for (i, path) in phases.iter().enumerate() {
        // The first is the image whose header was read: its data is already here.
        let data = if i == 0 { std::mem::take(&mut header.data) } else { read(path)?.data };
        if !check.add(&data) {
            in_radians = false;
            break;
        }
    }
    meta.phase_in_radians = in_radians && check.in_radians();
    Ok(meta)
}

/// One row per referenced susceptibility map of each run: what it was referenced to, and what
/// that removed.
///
/// The same facts are in each map's JSON sidecar, but reading forty sidecars to find the subject
/// whose reference region came out empty is not a thing anyone does. This is the file you scan.
pub fn write_reference_summary(
    derivatives_dir: &std::path::Path, output: &DerivativeOutputs,
    keys: &[crate::bids::entities::AcquisitionKey],
) {
    let mut body = String::new();
    for k in keys {
        // One row per referenced map — the two-pass single-pass map has its own offset — each
        // read from that map's own sidecar.
        for spec in crate::pipeline::stats::candidate_maps(&output.published(k), k) {
            if !crate::pipeline::stats::is_susceptibility(spec.name) {
                continue;
            }
            let Some(sidecar) = crate::bids::entities::sidecar_path(&spec.path) else { continue };
            let Ok(text) = fs_err::read_to_string(&sidecar) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            let Some(reference) = v.get("QsmReference").and_then(|r| r.as_str()) else { continue };
            let num = |k: &str| v.get(k).and_then(|x| x.as_f64())
                .map(|x| format!("{x:.6}")).unwrap_or_default();
            let row = [
                k.subject.as_str(),
                k.session.as_deref().unwrap_or(""),
                k.acquisition.as_deref().unwrap_or(""),
                k.reconstruction.as_deref().unwrap_or(""),
                k.inversion.as_deref().unwrap_or(""),
                k.run.as_deref().unwrap_or(""),
                spec.name,
                reference,
                &num("QsmReferenceOffsetPpm"),
                &v.get("QsmReferenceVoxels").and_then(|x| x.as_u64())
                    .map(|x| x.to_string()).unwrap_or_default(),
            ];
            body.push_str(&row.join("\t"));
            body.push('\n');
        }
    }
    if body.is_empty() {
        return;
    }
    let path = derivatives_dir.join("desc-reference_summary.tsv");
    let header = REFERENCE_SUMMARY_COLUMNS.join("\t");
    match fs_err::write(&path, format!("{header}\n{body}")) {
        Ok(()) => info!("QSM reference per run -> {}", path.display()),
        Err(e) => warn!("Could not write the reference summary: {}", e),
    }
}

/// Columns of `desc-reference_summary.tsv`: the run's entities, which map (its BIDS suffix with
/// any `desc-`, as in the statistics table), and what it was referenced to.
pub const REFERENCE_SUMMARY_COLUMNS: [&str; 10] = [
    "subject", "session", "acquisition", "reconstruction", "inversion", "run",
    "map", "reference", "offset_ppm", "n_voxels",
];

/// `--clean-intermediates` for one completed run: its workflow images, and the working-grid copies
/// of outputs returned to the acquired grid. Best-effort: a run whose outputs are all written must
/// not fail because a temporary file could not be removed.
pub fn clean_run(output: &DerivativeOutputs, run: &discovery::QsmRun) {
    if let Err(e) = crate::pipeline::graph::clean_intermediates(&output.output_dir, &run.key) {
        warn!("{}: could not clean the intermediates: {}", run.key, e);
    }
    let stash = output.working_grid_dir(&run.key);
    if stash.exists() {
        if let Err(e) = fs_err::remove_dir_all(&stash) {
            warn!("{}: could not remove {}: {}", run.key, stash.display(), e);
        }
    }
}

/// Draw the cohort figures from the dataset-level table.
///
/// Each bar is the mean of the runs' means and its whisker is the spread *across* runs — a
/// different quantity from the per-run figures, whose whiskers are the spread of voxels inside one
/// structure. The subtitle says which, because the two look identical and a reader would otherwise
/// take cohort variability for within-structure variability.
///
/// Best-effort throughout: the table is the deliverable and is already written.
pub fn write_group_figures(derivatives_dir: &std::path::Path, table_path: &std::path::Path) {
    let Ok(text) = fs_err::read_to_string(table_path) else { return };
    let (rows, n_runs) = crate::pipeline::figure::aggregate_runs(
        &crate::pipeline::stats::parse_tsv(&text));
    if rows.is_empty() || n_runs < 2 {
        // With a single run the cohort view would just restate that run's figure, with every
        // whisker at zero.
        return;
    }
    let subtitle = format!("Mean of {n_runs} run means; whiskers ±1 SD across runs");
    let vol_subtitle = format!("Mean volume over {n_runs} runs; ± is 1 SD across runs");
    match crate::pipeline::figure::render_all(
        &rows, &format!("All runs (n = {n_runs})"), &subtitle, &vol_subtitle) {
        Ok(figs) => for f in figs {
            match f.save_in(derivatives_dir, "") {
                Ok(p) => info!("Cohort figure -> {}", p.display()),
                Err(e) => warn!("Could not write {}: {}", f.stem, e),
            }
        },
        Err(e) => warn!("Could not draw the cohort figures: {}", e),
    }
}
