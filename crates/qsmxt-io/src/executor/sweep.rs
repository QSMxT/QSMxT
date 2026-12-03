//! A sweep's runs on one machine: every run's variants merged into one step graph
//! ([`super::graph`]), the steps they share computed once, and the segments of every run and
//! variant scheduled together within the threads and memory available.

use std::collections::HashMap;

use log::info;

use super::graph::{self, KeyedStep, Segment};
use super::local::ExecutionConfig;
use crate::bids::derivatives::DerivativeOutputs;
use crate::bids::discovery::QsmRun;
use crate::pipeline::runner;
use qsmxt_engine::PipelineConfig;

/// One variant of a sweep: its configuration (recommendations accepted, if asked), where it
/// writes, what the log calls it, and the recommendations it accepted, by run.
pub struct VariantRun<'a> {
    pub config: &'a PipelineConfig,
    pub output: DerivativeOutputs,
    pub name: String,
    pub applied: HashMap<String, Vec<qsmxt_engine::recommendations::Recommendation>>,
}

/// The segments of `runs` × `variants` ([`graph::build`]).
pub fn plan(runs: &[QsmRun], variants: &[VariantRun]) -> Vec<Segment> {
    let keyed: Vec<Vec<Vec<KeyedStep>>> = runs.iter().map(|run| variants.iter().map(|v| {
        // A run that cannot be planned is a leaf of its own, which fails as the run does.
        runner::planned(run, v.config, false).map(|(_, _, plan)| graph::step_keys(&plan)).unwrap_or_default()
    }).collect()).collect();
    graph::build(&keyed)
}

/// Run every variant of a sweep on every run, as one graph: returns each variant's outcome on
/// each run, `[variant][run]`. Each run's steps shared by several variants are computed once,
/// by the first of them, before any of their own; segments of different runs and branches run at
/// once, up to `--n-procs` of them and as many as fit in the memory limit.
pub fn execute_sweep(runs: &[QsmRun], variants: &[VariantRun], exec: &ExecutionConfig) -> Vec<Vec<crate::Result<()>>> {
    rayon::ThreadPoolBuilder::new().num_threads(exec.n_procs.max(1)).build_global().ok();
    for v in variants {
        runner::write_planned_runs(runs, v.config, &v.output);
    }
    let segments = plan(runs, variants);
    let shared = segments.iter().filter(|s| !s.is_leaf()).map(|s| s.steps.len() * (s.variants.len() - 1)).sum::<usize>();
    info!("Sweep: {} variant(s) × {} run(s) in {} segment(s); {} step(s) computed once instead of once per variant",
        variants.len(), runs.len(), segments.len(), shared);
    let start = std::time::Instant::now();
    let outcomes = graph::schedule(&segments, exec.mem_limit_bytes, exec.n_procs, |i| {
        let seg = &segments[i];
        let (run, v) = (&runs[seg.run], &variants[seg.variant]);
        let name = format!("{} [{}]", run.key, v.name);
        let what = if seg.is_leaf() { "its own steps" } else { "the steps it shares with the others" };
        let others = if seg.variants.len() > 1 { format!(" for {} variants", seg.variants.len()) } else { String::new() };
        info!("{name}: {what}{others}: {}", if seg.steps.is_empty() { "none to compute".to_string() } else { seg.steps.join(", ") });
        let t0 = std::time::Instant::now();
        let applied = v.applied.get(&run.key.to_string()).map_or(&[][..], |a| a.as_slice());
        let result = runner::run_pipeline_until(run, v.config, &v.output, exec.force, applied,
            &|msg| info!("{name}: {msg}"), seg.until.as_deref());
        if seg.is_leaf() {
            super::local::after_run(run, v.config, &v.output, exec, &result, t0.elapsed(), &name);
            // This run of this variant has ended (as a plain run's `run_done`, with its folder).
            crate::events::emit(crate::events::RunEvent::RunDone(crate::events::RunDone {
                run: run.key.to_string(), ok: result.is_ok(), error: result.as_ref().err().map(|e| e.to_string()),
                seconds: t0.elapsed().as_secs_f64(), output_dir: crate::events::absolute(&v.output.output_dir),
            }));
        } else if let Err(e) = &result {
            log::error!("{name}: the shared steps failed - {e}");
        }
        result.map_err(|e| e.to_string())
    });
    info!("Sweep: every segment finished in {:.1}s", start.elapsed().as_secs_f64());
    graph::leaf_outcomes(&segments, &outcomes, variants.len(), runs.len()).into_iter().map(|per_run| {
        per_run.into_iter().map(|o| o.map_err(|message| crate::error::QsmxtError::Algorithm { stage: "pipeline".into(), message })).collect()
    }).collect()
}
