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
pub(super) fn exec_flags(force: bool, debug: bool, clean_intermediates: bool) -> serde_json::Value {
    serde_json::json!({ "force": force, "debug": debug, "clean_intermediates": clean_intermediates })
}

/// The `run_plan` event of a dry run with `--events` ([`qsmxt_io::events`]).
pub(super) fn run_plan_event(
    p: &Plan<'_>, exec: &serde_json::Value, source_dicom: Option<&std::path::Path>, dicom_outputs: Option<&[String]>, accept: &AcceptArgs,
) -> qsmxt_io::Result<()> {
    let mut event = serde_json::json!({
        "bids_dir": qsmxt_io::events::absolute(&p.dataset.bids_dir),
        "output_dir": p.dataset.output_dir.as_deref().map(qsmxt_io::events::absolute),
        "derivatives_dir": qsmxt_io::events::absolute(p.derivatives_dir),
        "runs": p.runs.iter().map(|r| serde_json::json!({ "key": r.key.to_string(), "memory_bytes": run_memory(r, p.config, p.n_procs) })).collect::<Vec<_>>(),
        "memory_limit_bytes": p.mem_limit_bytes,
        "config_toml": p.config.to_toml().map_err(|e| qsmxt_io::error::QsmxtError::Config(e.to_string()))?,
        "num_echoes": p.dataset.num_echoes,
        "source_dicom": source_dicom.map(qsmxt_io::events::absolute),
        "dicom_outputs": dicom_outputs,
        "accepts": accept.accept_recommendations || accept.accept_reference_settings,
        "variant": variant_event(p.variant),
    });
    if let (Some(e), Some(x)) = (event.as_object_mut(), exec.as_object()) {
        e.extend(x.clone());
    }
    qsmxt_io::events::emit("run_plan", event);
    Ok(())
}

/// A run's estimated peak memory on `threads` threads where this is built (a browser's heap
/// for the WebAssembly build), as the executors size their runs.
pub(crate) fn run_memory(run: &qsmxt_io::bids::discovery::QsmRun, config: &qsmxt_engine::PipelineConfig, threads: usize) -> u64 {
    use qsmxt_engine::memory::{run_peak_bytes, MemoryProfile, RunScan};
    let scan = RunScan { dims: run.dims, n_echoes: run.echoes.len(), n_coils: run.coils.as_ref().map_or(1, |c| c.len()), has_magnitude: run.has_magnitude };
    run_peak_bytes(&scan, config, &MemoryProfile::this_build(threads))
}

/// The `run_finished` event ([`qsmxt_io::events`]): how it went, and where its results are.
pub(super) fn run_finished_event(result: &Result<(), String>, derivatives_dir: &std::path::Path, runs: &[String], variant: Option<&qsmxt_io::variants::Variant>) {
    let methods = derivatives_dir.join("methods.md");
    qsmxt_io::events::emit("run_finished", serde_json::json!({
        "ok": result.is_ok(),
        "error": result.as_ref().err(),
        "runs": runs,
        "output_dir": qsmxt_io::events::absolute(derivatives_dir),
        "methods": methods.is_file().then(|| qsmxt_io::events::absolute(&methods)),
        "variant": variant_event(variant),
    }));
}

/// A run's named variant in its events: its slug (its folder's name) and its name; null for the
/// plain results.
fn variant_event(variant: Option<&qsmxt_io::variants::Variant>) -> serde_json::Value {
    variant.map_or(serde_json::Value::Null, |v| serde_json::json!({ "slug": v.slug, "name": v.name }))
}

/// The `run_started` event ([`qsmxt_io::events`]): the runs, their subjects, each run's memory
/// estimate and steps to come, and the variant written.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_started_event(
    bids_dir: &std::path::Path, derivatives_dir: &std::path::Path, runs: &[QsmRun], subjects: &[&str],
    config: &PipelineConfig, n_procs: usize, variant: Option<&qsmxt_io::variants::Variant>,
) {
    qsmxt_io::events::emit("run_started", serde_json::json!({
        "bids_dir": qsmxt_io::events::absolute(bids_dir),
        "output_dir": qsmxt_io::events::absolute(derivatives_dir),
        "runs": runs.iter().map(|r| r.key.to_string()).collect::<Vec<_>>(),
        "subjects": subjects,
        // Each run's estimated peak memory, by run.
        "memory_bytes": runs.iter().map(|r| (r.key.to_string(), serde_json::Value::from(run_memory(r, config, n_procs)))).collect::<serde_json::Map<_, _>>(),
        "variant": variant_event(variant),
        // Each run's steps to come, by run.
        "plans": runs.iter().map(|r| (r.key.to_string(), serde_json::Value::from(qsmxt_io::pipeline::runner::planned_steps(r, config)))).collect::<serde_json::Map<_, _>>(),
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
            if n_coils > 1 { format!(" x {} uncombined coils (MCPC-3D-S)", n_coils) } else { String::new() },
            nx, ny, nz,
            run.magnetic_field_strength,
            qsmxt_io::pipeline::requirements::centre_frequency_note(run),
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

