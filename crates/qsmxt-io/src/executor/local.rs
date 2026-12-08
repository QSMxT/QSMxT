use log::{error, info, warn};

use crate::bids::derivatives::DerivativeOutputs;
use crate::bids::discovery::QsmRun;
use qsmxt_engine::PipelineConfig;
use crate::pipeline::runner;
use qsmxt_engine::memory;

/// Configuration for local execution.
#[derive(Clone)]
pub struct ExecutionConfig {
    /// Maximum number of threads (from --n-procs or auto-detected)
    pub n_procs: usize,
    /// Memory limit in bytes for concurrent run scheduling (None = no limit)
    pub mem_limit_bytes: Option<u64>,
    /// What set the memory limit, for the log: e.g. " (within this job's or container's limit
    /// of 48.0 GB)" ([`crate::pipeline::memory::Available::describe`]); empty for the system's.
    pub mem_limit_source: String,
    /// Force re-run, ignoring cached state
    pub force: bool,
    /// Optional source DICOM directory for `--export-dicom` (metadata inheritance).
    pub source_dicom: Option<std::path::PathBuf>,
    /// Optional subset of maps to export as DICOM (`--dicom-outputs`).
    pub dicom_outputs: Option<Vec<String>>,
    /// The recommendations `--accept-recommendations` applied that each run had, by run key: its
    /// run record keeps them.
    pub applied: std::collections::HashMap<String, Vec<qsmxt_engine::recommendations::Recommendation>>,
    /// Stop each run after this step (`qsmxt run --until`, a Slurm job of the steps several
    /// variants share: [`super::graph`]); `None` runs the whole plan.
    pub until: Option<String>,
}

/// Execute pipeline runs in parallel using Rayon.
///
/// The thread pool has `n_procs` threads; how many runs go at once on it is set by the memory
/// limit, from each run's estimated peak ([`compute_concurrency`]).
pub fn execute_local(
    runs: &[QsmRun],
    config: &PipelineConfig,
    output: &DerivativeOutputs,
    exec_config: &ExecutionConfig,
) -> Vec<crate::Result<()>> {
    let Concurrency { runs: in_flight, threads } = compute_concurrency(runs, config, exec_config);

    rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build_global()
        .ok();

    let total_start = std::time::Instant::now();
    // What each run will do, before any step: its methods text and graph as planned.
    runner::write_planned_runs(runs, config, output);

    let results = in_parallel(runs, in_flight, |run| {
            info!("Processing {}", run.key);
            let run_start = std::time::Instant::now();
            let result = runner::run_pipeline_until(
                run,
                config,
                output,
                exec_config.force,
                exec_config.applied.get(&run.key.to_string()).map_or(&[], |a| a.as_slice()),
                &|msg| { info!("{}: {}", run.key, msg); },
                exec_config.until.as_deref(),
            );
            match &exec_config.until {
                None => after_run(run, config, output, exec_config, &result, run_start.elapsed(), &run.key.to_string()),
                Some(step) if result.is_ok() => info!("{}: stopped after {step}, as asked", run.key),
                Some(_) => after_run(run, config, output, exec_config, &result, run_start.elapsed(), &run.key.to_string()),
            }
            // Each run's end, for a front end following several ([`crate::events`]).
            crate::events::emit(crate::events::RunEvent::RunDone(crate::events::RunDone {
                run: run.key.to_string(), ok: result.is_ok(), error: result.as_ref().err().map(|e| e.to_string()),
                seconds: run_start.elapsed().as_secs_f64(), output_dir: crate::events::absolute(&output.output_dir),
            }));
            result
        });

    let total_elapsed = total_start.elapsed();
    let n_ok = results.iter().filter(|r| r.is_ok()).count();
    let n_fail = results.iter().filter(|r| r.is_err()).count();
    if n_fail == 0 {
        info!("All {} run(s) completed in {:.1}s", n_ok, total_elapsed.as_secs_f64());
    } else {
        info!("{} run(s) completed, {} failed in {:.1}s", n_ok, n_fail, total_elapsed.as_secs_f64());
    }

    results
}

/// What follows a run's pipeline: its published maps listed, its DICOM export when asked for, or
/// its failure logged. `name` is how the log names it (`sub-01`, or `sub-01 [rts]` in a sweep).
pub(crate) fn after_run(
    run: &QsmRun, config: &PipelineConfig, output: &DerivativeOutputs, exec_config: &ExecutionConfig,
    result: &crate::Result<()>, elapsed: std::time::Duration, name: &str,
) {
    match result {
        Ok(()) => {
            info!("{name}: Done ({:.1}s)", elapsed.as_secs_f64());
            // The dataset's methods text from the runs finished so far (still provisional).
            if let Err(e) = crate::dataset::update_methods_so_far(&output.output_dir, config) {
                log::debug!("{name}: the dataset's methods text was not updated: {e}");
            }
            let published = &output.published(&run.key);
            let final_paths: Vec<_> = [
                published.qsm_path(&run.key),
                published.mask_path(&run.key),
                published.magnitude_path(&run.key),
                published.swi_path(&run.key),
                published.swi_mip_path(&run.key),
                published.swi_phase_path(&run.key),
                published.t2star_path(&run.key),
                published.r2star_path(&run.key),
            ]
            .into_iter()
            .filter(|p| p.exists())
            .collect();
            for path in &final_paths {
                info!("{name}: -> {}", path.display());
            }
            // Optional DICOM export (best-effort: never fails the run).
            if config.pipeline.export_dicom {
                export_dicom(run, config, output, exec_config);
            }
        }
        Err(e) => error!("{name}: FAILED after {:.1}s - {}", elapsed.as_secs_f64(), e),
    }
}

/// A run's DICOM export, recorded in its run record (best-effort).
fn export_dicom(run: &QsmRun, config: &PipelineConfig, output: &DerivativeOutputs, exec_config: &ExecutionConfig) {
    // The maps asked for: χ-sepnet's toolbox route measures R2′ (and R2) on the scans that can
    // without publishing them, so they are not exported.
    let facts = crate::pipeline::requirements::scan_facts(run, config);
    let normalised = config;
    let opts = crate::dicom::export::DicomExportOptions {
        export_swi: normalised.pipeline.do_swi,
        export_swi_phase: normalised.pipeline.do_swi && normalised.swi.filtered_phase,
        export_smwi: normalised.pipeline.do_smwi,
        export_t2star: normalised.pipeline.do_t2starmap,
        export_r2star: normalised.pipeline.do_r2starmap,
        export_r2: normalised.pipeline.do_r2map,
        export_r2prime: normalised.pipeline.do_r2primemap,
        export_chisep: normalised.pipeline.do_chi_separation,
        source_dicom: exec_config.source_dicom.as_deref(),
        outputs_filter: exec_config.dicom_outputs.as_deref(),
        segmentation: segmentation_export(normalised, facts.custom_dseg),
    };
    let exported = match crate::dicom::export::export_run_dicoms(run, output, &opts) {
        Ok(0) => {
            warn!("{}: DICOM export wrote nothing: no map it was set to export was found", run.key);
            false
        }
        Ok(_) => true,
        Err(e) => {
            error!("{}: DICOM export failed - {}", run.key, e);
            false
        }
    };
    // The methods say it only of a run that did it. The record is the one the run wrote, of the
    // settings it was given.
    if let Err(e) = runner::record_dicom_export(run, config, output, exported) {
        warn!("{}: could not record its DICOM export: {}", run.key, e);
    }
}

/// Compute the effective number of concurrent threads based on memory constraints.
/// The DICOM SEG description of the run's segmentation, when it makes one (SynthSeg) or reads one
/// (`supplied`: a `dseg` from `--use-custom-dseg`'s tool was found for the scan; without one,
/// SynthSeg runs instead).
fn segmentation_export(config: &PipelineConfig, supplied: bool) -> Option<crate::dicom::export::SegmentationExport> {
    let seg = &config.segmentation;
    if !config.pipeline.do_segmentation && seg.custom_dseg_tool.is_none() {
        return None;
    }
    Some(match seg.custom_dseg_tool.as_deref() {
        Some(tool) if supplied => crate::dicom::export::SegmentationExport {
            synthseg: false,
            algorithm: if tool == "*" { "supplied segmentation".into() } else { tool.to_string() },
        },
        _ => crate::dicom::export::SegmentationExport {
            synthseg: true,
            algorithm: match seg.version {
                qsmxt_engine::SynthSegVersion::V1 => "SynthSeg 1.0".into(),
                qsmxt_engine::SynthSegVersion::V2 => "SynthSeg 2.0".into(),
            },
        },
    })
}

/// How a set of runs is processed: `runs` at once, on a pool of `threads` threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Concurrency {
    pub runs: usize,
    pub threads: usize,
}

/// Up to `in_flight` calls of `f` at once, one per run ([`super::graph::schedule`], each run a
/// segment of its own); the results in the runs' order. Each call's algorithms spread their
/// parallel work over the whole pool, so fewer runs at once leaves more threads to each.
pub(crate) fn in_parallel<T: Send>(runs: &[QsmRun], in_flight: usize, f: impl Fn(&QsmRun) -> T + Sync) -> Vec<T> {
    let segments: Vec<super::graph::Segment> = (0..runs.len()).map(|r| super::graph::Segment {
        run: r, variant: 0, variants: vec![0], until: None, steps: vec![], parent: None, memory: 0,
    }).collect();
    let slots: Vec<std::sync::Mutex<Option<T>>> = runs.iter().map(|_| std::sync::Mutex::new(None)).collect();
    super::graph::schedule(&segments, None, in_flight, |i| {
        *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(f(&runs[i]));
        Ok(())
    });
    slots.into_iter().map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()).expect("every run ran")).collect()
}

/// The threads and the runs at once for `runs` on `n_procs` threads within `mem_limit` bytes
/// (none: no limit), and the per-run estimate it was sized from (0 without a limit).
///
/// The pool always has `n_procs` threads unless a run's estimate grows with its threads (tiled
/// deep-learning inference holds a tile per thread) and the run would not fit on all of them:
/// then the most threads it fits on. Memory limits how many runs go at once, not the threads
/// each gets, since runs at once share the one pool.
pub fn plan_concurrency(runs: &[QsmRun], config: &PipelineConfig, n_procs: usize, mem_limit: Option<u64>) -> (Concurrency, u64) {
    let n_procs = n_procs.max(1);
    let all = Concurrency { runs: n_procs, threads: n_procs };
    let Some(mem_limit) = mem_limit else { return (all, 0) };
    if runs.is_empty() {
        return (all, 0);
    }
    // The largest run's peak on `t` threads, each run estimated as if it had the whole pool.
    let mut scans: Vec<memory::RunScan> = runs.iter().map(|run| memory::RunScan {
        dims: run.dims, n_echoes: run.echoes.len(),
        n_coils: run.coils.as_ref().map_or(1, |c| c.len()), has_magnitude: run.has_magnitude,
    }).collect();
    scans.sort_by_key(|s| (s.dims, s.n_echoes, s.n_coils, s.has_magnitude));
    scans.dedup();
    let per_run = |t: usize| scans.iter()
        .map(|scan| memory::run_peak_bytes(scan, config, &memory::MemoryProfile::this_build(t)))
        .max().unwrap_or(0);
    let at_most = per_run(n_procs);
    let threads = if at_most <= mem_limit {
        n_procs
    } else {
        // Fewer threads only where that lowers the estimate: the most that fit, or, when none
        // does, the most at the lowest estimate (a run that cannot fit is not slowed for nothing).
        let lowest = per_run(1);
        let budget = mem_limit.max(lowest);
        (1..=n_procs).rev().find(|&t| per_run(t) <= budget).unwrap_or(1)
    };
    let per = per_run(threads);
    let runs_at_once = mem_limit.checked_div(per).map_or(n_procs, |v| (v as usize).clamp(1, n_procs));
    (Concurrency { runs: runs_at_once, threads }, per)
}

fn compute_concurrency(runs: &[QsmRun], config: &PipelineConfig, exec_config: &ExecutionConfig) -> Concurrency {
    let (c, per_run) = plan_concurrency(runs, config, exec_config.n_procs, exec_config.mem_limit_bytes);
    if let Some(mem_limit) = exec_config.mem_limit_bytes.filter(|_| !runs.is_empty()) {
        if per_run > mem_limit {
            warn!("Memory: a run is estimated to need {}, more than the {} available{}; it may run out of memory",
                  memory::format_bytes(per_run), memory::format_bytes(mem_limit), exec_config.mem_limit_source);
        }
        info!(
            "Memory: {} per run (est.), {} available{} — {} concurrent run(s) on {} thread(s) (requested {})",
            memory::format_bytes(per_run),
            memory::format_bytes(mem_limit),
            exec_config.mem_limit_source,
            c.runs.min(runs.len()),
            c.threads,
            exec_config.n_procs,
        );
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bids::discovery::{EchoFiles, QsmRun};
    use crate::bids::entities::AcquisitionKey;
    use std::path::PathBuf;

    /// The SEG is coded as SynthSeg's when SynthSeg made the segmentation, including when a
    /// supplied one was asked for and not found; generically when a supplied one was read.
    #[test]
    fn the_seg_says_where_the_segmentation_came_from() {
        let mut c = PipelineConfig::default();
        assert!(segmentation_export(&c, false).is_none(), "no segmentation, no SEG");
        c.pipeline.do_segmentation = true;
        let s = segmentation_export(&c, false).unwrap();
        assert!(s.synthseg && s.algorithm == "SynthSeg 1.0");
        c.pipeline.do_segmentation = false;
        c.segmentation.custom_dseg_tool = Some("fastsurfer".into());
        let s = segmentation_export(&c, true).unwrap();
        assert!(!s.synthseg && s.algorithm == "fastsurfer");
        assert!(segmentation_export(&c, false).unwrap().synthseg, "none found: SynthSeg ran instead");
    }

    fn dummy_run(dims: (usize, usize, usize), n_echoes: usize) -> QsmRun {
        QsmRun {
            key: AcquisitionKey {
                subject: "01".to_string(),
                session: None,
                acquisition: None,
                reconstruction: None,
                inversion: None,
                run: None,
                suffix: "MEGRE".to_string(),
            },
            echoes: (0..n_echoes)
                .map(|i| EchoFiles {
                    echo_number: i as u32 + 1,
                    phase_nifti: PathBuf::from("fake.nii"),
                    phase_json: PathBuf::from("fake.json"),
                    magnitude_nifti: Some(PathBuf::from("fake_mag.nii")),
                    magnitude_json: Some(PathBuf::from("fake_mag.json")),
                    imaginary_nifti: None,
                })
                .collect(),
            coils: None,
            magnetic_field_strength: 3.0,
            echo_times: vec![0.02; n_echoes],
            b0_dir: None,
            dims,
            has_magnitude: true,
            magnitude_reorientation: None, magnitude_unused: None,
            mese: None,
        }
    }

    #[test]
    fn test_compute_concurrency_no_limit() {
        let runs = vec![dummy_run((64, 64, 64), 3)];
        let config = PipelineConfig::default();
        let exec = ExecutionConfig {
            until: None,
            n_procs: 8,
            mem_limit_bytes: None,
            mem_limit_source: String::new(),
            force: false,
            source_dicom: None,
            dicom_outputs: None,
            applied: Default::default(),
        };
        assert_eq!(compute_concurrency(&runs, &config, &exec), Concurrency { runs: 8, threads: 8 });
    }

    #[test]
    fn test_compute_concurrency_empty_runs() {
        let config = PipelineConfig::default();
        let exec = ExecutionConfig {
            until: None,
            n_procs: 8,
            mem_limit_bytes: Some(1024 * 1024 * 1024),
            mem_limit_source: String::new(),
            force: false,
            source_dicom: None,
            dicom_outputs: None,
            applied: Default::default(),
        };
        assert_eq!(compute_concurrency(&[], &config, &exec), Concurrency { runs: 8, threads: 8 });
    }

    #[test]
    fn test_compute_concurrency_memory_limited() {
        let runs = vec![dummy_run((256, 256, 256), 4)];
        let config = PipelineConfig::default();
        let per_run = peak(&runs[0], &config, 16);
        // Allow exactly 2 runs: two at once, each on the whole pool
        let exec = ExecutionConfig {
            until: None,
            n_procs: 16,
            mem_limit_bytes: Some(per_run * 2),
            mem_limit_source: String::new(),
            force: false,
            source_dicom: None,
            dicom_outputs: None,
            applied: Default::default(),
        };
        assert_eq!(compute_concurrency(&runs, &config, &exec), Concurrency { runs: 2, threads: 16 });
    }

    #[test]
    fn test_compute_concurrency_memory_caps_below_nprocs() {
        let runs = vec![dummy_run((256, 256, 256), 4)];
        let config = PipelineConfig::default();
        let per_run = peak(&runs[0], &config, 16);
        // Allow only 1 run worth of memory, but request 16 procs: one run, on all 16 threads
        let exec = ExecutionConfig {
            until: None,
            n_procs: 16,
            mem_limit_bytes: Some(per_run),
            mem_limit_source: String::new(),
            force: false,
            source_dicom: None,
            dicom_outputs: None,
            applied: Default::default(),
        };
        assert_eq!(compute_concurrency(&runs, &config, &exec), Concurrency { runs: 1, threads: 16 });
    }

    fn peak(run: &QsmRun, config: &PipelineConfig, threads: usize) -> u64 {
        let scan = memory::RunScan { dims: run.dims, n_echoes: run.echoes.len(), n_coils: 1, has_magnitude: true };
        memory::run_peak_bytes(&scan, config, &memory::MemoryProfile::this_build(threads))
    }

    /// Threads are given up only where a run's estimate grows with them (tiled deep-learning
    /// inference holds a tile per thread), and then only as far as the memory needs.
    #[test]
    fn threads_are_limited_by_memory_only_where_they_need_memory() {
        let runs = vec![dummy_run((256, 256, 256), 4)];
        let mut tiled = PipelineConfig::default();
        tiled.inversion.algorithm = qsmxt_engine::QsmAlgorithm::Xqsm;
        tiled.inversion.tile_size = Some(56);
        let (one, sixteen) = (peak(&runs[0], &tiled, 1), peak(&runs[0], &tiled, 16));
        assert!(sixteen > one, "a tile per thread");
        let fits = (1..=16).rev().find(|&t| peak(&runs[0], &tiled, t) <= (one + sixteen) / 2).unwrap();
        assert!(fits > 1 && fits < 16);
        let (c, per) = plan_concurrency(&runs, &tiled, 16, Some((one + sixteen) / 2));
        assert_eq!((c, per), (Concurrency { runs: 1, threads: fits }, peak(&runs[0], &tiled, fits)));
        // Too little for even one thread: the most threads at the lowest estimate (another step
        // sets the peak up to a few threads).
        let lowest = (1..=16).rev().find(|&t| peak(&runs[0], &tiled, t) == one).unwrap();
        assert_eq!(plan_concurrency(&runs, &tiled, 16, Some(one / 2)).0, Concurrency { runs: 1, threads: lowest });
        // The defaults' estimate does not depend on threads: all 16, whatever the memory.
        let config = PipelineConfig::default();
        assert_eq!(plan_concurrency(&runs, &config, 16, Some(1)).0, Concurrency { runs: 1, threads: 16 });
    }

    /// Fewer runs at once than runs: each runs once, at most `in_flight` at a time, the results
    /// in the runs' order.
    #[test]
    fn runs_at_once_are_limited_and_results_keep_their_order() {
        let runs: Vec<QsmRun> = (0..6).map(|i| dummy_run((8, 8, 8 + i), 1)).collect();
        let (now, most) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let out = pool.install(|| in_parallel(&runs, 2, |run| {
            let n = now.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            most.fetch_max(n, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(20));
            now.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            run.dims.2
        }));
        assert_eq!(out, vec![8, 9, 10, 11, 12, 13]);
        assert!(most.load(std::sync::atomic::Ordering::SeqCst) <= 2);
    }
}
