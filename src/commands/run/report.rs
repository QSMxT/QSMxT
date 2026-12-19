//! What `qsmxt run` reports: its events (`run_plan`, `run_started`, `run_finished`, for a front
//! end following it) and what a dry run prints.

use qsmxt_engine::PipelineConfig;
use qsmxt_io::bids::discovery::{self, QsmRun};
use qsmxt_io::executor;

use crate::cli::{AcceptArgs, DatasetArgs};

/// What [`run_plan_event`] describes.
pub(super) struct Plan<'a> {
    pub dataset: &'a DatasetArgs,
    pub derivatives_dir: &'a std::path::Path,
    pub runs: &'a [qsmxt_io::bids::discovery::QsmRun],
    pub config: &'a qsmxt_engine::PipelineConfig,
    pub mem_limit_bytes: Option<u64>,
    /// The threads each run computes on (its memory estimate depends on them).
    pub n_procs: usize,
    /// The named variant the results go to (each process of the run is given it).
    pub variant: Option<&'a qsmxt_io::variants::Variant>,
}

/// `--force`, `--debug` and `--clean-intermediates`, as the plan reports them.
pub(super) fn exec_flags(force: bool, debug: bool, clean_intermediates: bool) -> (bool, bool, bool) {
    (force, debug, clean_intermediates)
}

/// The `run_plan` event of a dry run with `--events` ([`qsmxt_io::events`]).
pub(super) fn run_plan_event(
    p: &Plan<'_>, exec: &(bool, bool, bool), source_dicom: Option<&std::path::Path>, dicom_outputs: Option<&[String]>, accept: &AcceptArgs,
) -> qsmxt_io::Result<()> {
    use qsmxt_io::events::{absolute, PlannedRun, RunEvent, RunPlan};
    let &(force, debug, clean_intermediates) = exec;
    qsmxt_io::events::emit(RunEvent::RunPlan(RunPlan {
        bids_dir: absolute(&p.dataset.bids_dir),
        output_dir: p.dataset.output_dir.as_deref().map(absolute),
        derivatives_dir: absolute(p.derivatives_dir),
        runs: p.runs.iter().map(|r| PlannedRun { key: r.key.to_string(), memory_bytes: run_memory(r, p.config, p.n_procs) }).collect(),
        memory_limit_bytes: p.mem_limit_bytes,
        config_toml: p.config.to_toml().map_err(|e| qsmxt_io::error::QsmxtError::Config(e.to_string()))?,
        num_echoes: p.dataset.num_echoes.map(|n| n as u32),
        force, debug, clean_intermediates,
        source_dicom: source_dicom.map(absolute),
        dicom_outputs: dicom_outputs.map(<[String]>::to_vec),
        accepts: accept.accept_recommendations || accept.accept_reference_settings,
        variant: variant_ref(p.variant),
    }));
    Ok(())
}

/// A run's estimated peak memory on `threads` threads where this is built (a browser's heap
/// for the WebAssembly build), as the executors size their runs.
pub(crate) fn run_memory(run: &qsmxt_io::bids::discovery::QsmRun, config: &qsmxt_engine::PipelineConfig, threads: usize) -> u64 {
    use qsmxt_engine::memory::{run_peak_bytes, MemoryProfile, RunScan};
    let scan = RunScan { dims: run.dims, n_echoes: run.echoes.len(), n_coils: run.coils.as_ref().map_or(1, |c| c.len()), has_magnitude: run.has_magnitude };
    run_peak_bytes(&scan, config, &MemoryProfile::this_build(threads))
}

/// The `run_finished` event ([`qsmxt_io::events`]): how it went, and where its results are;
/// a refusal the page acts on (`error_code`) when `code` gives one.
pub(super) fn run_finished_event(
    result: &Result<(), String>, derivatives_dir: &std::path::Path, runs: &[String], variant: Option<&qsmxt_io::variants::Variant>,
    code: Option<qsmxt_protocol::ApiError>,
) {
    use qsmxt_io::events::{absolute, RunEvent, RunFinished};
    let methods = derivatives_dir.join("methods.md");
    qsmxt_io::events::emit(RunEvent::RunFinished(RunFinished {
        ok: result.is_ok(), seconds: None, runs: runs.to_vec(), output_dir: absolute(derivatives_dir),
        methods: methods.is_file().then(|| absolute(&methods)), error: result.as_ref().err().cloned(), error_code: code,
        variant: variant_ref(variant), sweep: None,
    }));
}

/// A run's named variant in its events: its slug (its folder's name) and its name; none for the
/// plain results.
fn variant_ref(variant: Option<&qsmxt_io::variants::Variant>) -> Option<qsmxt_io::events::VariantRef> {
    variant.map(|v| qsmxt_io::events::VariantRef { slug: v.slug.clone(), name: v.name.clone() })
}

/// The `run_started` event ([`qsmxt_io::events`]): the runs, their subjects, each run's memory
/// estimate and steps to come, and the variant written.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_started_event(
    bids_dir: &std::path::Path, derivatives_dir: &std::path::Path, runs: &[QsmRun], subjects: &[&str],
    config: &PipelineConfig, n_procs: usize, variant: Option<&qsmxt_io::variants::Variant>,
) {
    use qsmxt_io::events::{absolute, RunEvent, RunStarted};
    qsmxt_io::events::set_folder(derivatives_dir);
    qsmxt_io::events::emit(RunEvent::RunStarted(RunStarted {
        bids_dir: absolute(bids_dir),
        output_dir: absolute(derivatives_dir),
        runs: runs.iter().map(|r| r.key.to_string()).collect(),
        subjects: subjects.iter().map(|s| s.to_string()).collect(),
        memory_bytes: runs.iter().map(|r| (r.key.to_string(), run_memory(r, config, n_procs))).collect(),
        plans: runs.iter().map(|r| (r.key.to_string(), qsmxt_io::pipeline::runner::planned_steps(r, config))).collect(),
        variant: variant_ref(variant),
        sweep: None,
    }));
}

/// What a dry run prints: the pipeline, each run with its memory estimate, the orientation
/// groups, and how many runs fit in memory at once.
pub(super) fn print_dry_run(
    config: &PipelineConfig, runs: &[discovery::QsmRun], n_procs: usize,
    mem_limit_bytes: Option<u64>, mem_limit_source: &str,
) {
    println!("Pipeline:");
    println!("  Phase offset removal: {}", if config.field_mapping.phase_offset_removal { "enabled" } else { "disabled" });
    if config.masking.inhomogeneity_correction {
        println!("  Inhomogeneity:     {}", config.masking.inhomogeneity_method);
    }
    let joiner = format!(" {} ", config.masking.combine.to_string().to_uppercase());
    let mut masking = config.masking.sections.iter()
        .map(|s| format!("{}", s))
        .collect::<Vec<_>>()
        .join(&joiner);
    for op in &config.masking.refinements {
        masking.push_str(&format!(" → {op}"));
    }
    println!("  Masking:           {masking}");
    println!("  Unwrapping:        {}", config.field_mapping.unwrapping_algorithm);
    println!("  BG removal:        {}", config.bg_removal.algorithm);
    println!("  QSM algorithm:     {:?}", config.inversion.algorithm);
    println!("  QSM reference:     {:?}", config.qsm.reference);
    println!();
    for run in runs {
        let (nx, ny, nz) = run.dims;
        let n_coils = run.coils.as_ref().map_or(1, |c| c.len());
        let scan = qsmxt_engine::memory::RunScan { dims: (nx, ny, nz), n_echoes: run.echoes.len(), n_coils, has_magnitude: run.has_magnitude };
        let est = qsmxt_engine::memory::run_peak_bytes(&scan, config, &qsmxt_engine::memory::MemoryProfile::this_build(n_procs));
        println!(
            "  {} ({} echo(es){}, {}x{}x{}, B0={:.1}T{}, est. {})",
            run.key,
            run.echoes.len(),
            if n_coils > 1 {
                let combination = match config.field_mapping.coil_combination {
                    qsmxt_engine::enums::CoilCombination::Mcpc3ds => "MCPC-3D-S",
                    qsmxt_engine::enums::CoilCombination::Ukb => "UK Biobank's coil combination",
                };
                format!(" x {n_coils} uncombined coils ({combination})")
            } else { String::new() },
            nx, ny, nz,
            run.magnetic_field_strength,
            if config.field_mapping.field_strength_source == qsmxt_engine::enums::FieldStrengthSource::Nominal {
                ", ppm from the nominal field".to_string()
            } else {
                qsmxt_io::pipeline::requirements::centre_frequency_note(run)
            },
            qsmxt_engine::memory::format_bytes(est),
        );
        if let Ok((_, changes)) = qsmxt_io::pipeline::requirements::run_config(run, config) {
            for c in changes {
                println!("    {}: {} → {} (the pipeline's on this scan)", c.label, c.from_text, c.to_text);
            }
        }
    }
    if let Err(e) = super::print_orientation_groups(runs, config) {
        eprintln!("  orientation grouping: {e}");
    }

    if let Some(mem) = mem_limit_bytes {
        let (c, _) = executor::local::plan_concurrency(runs, config, n_procs, Some(mem));
        println!();
        println!(
            "Memory: {} available{}, max {} concurrent run(s)",
            qsmxt_engine::memory::format_bytes(mem),
            mem_limit_source,
            c.runs,
        );
    }
}

