//! A sweep's Slurm jobs: its step graph ([`super::graph`]) as jobs with dependencies. Each
//! segment, a linear chain of steps, is one job (`qsmxt run --include <run> --no-dataset-steps`,
//! stopped after the segment's last step with `--until` unless it is a variant's own steps); a
//! segment waits for the one it follows (`afterok`), and each variant's aggregation job for every
//! one of its own.

use std::path::{Path, PathBuf};

use super::graph::Segment;
use super::slurm::{aggregate_estimate, mem_gb_for, sbatch, sbatch_header, shell_quote, SlurmOptions};
use crate::bids::discovery::QsmRun;
use crate::variants::Variant;
use qsmxt_engine::PipelineConfig;

/// What [`generate_sweep_slurm`] wrote.
#[derive(Debug)]
pub struct SweepJobs {
    /// One script per segment, in the segments' order (parents first).
    pub segment_scripts: Vec<PathBuf>,
    /// Each variant's aggregation job, in the variants' order.
    pub aggregate_scripts: Vec<PathBuf>,
    /// `qsmxt compare --sweep` once every aggregation has finished, into the sweep's folder.
    pub compare_script: PathBuf,
    /// Submits them all, with their dependencies.
    pub submit_script: PathBuf,
}

/// Write the jobs of a sweep's `segments` (over `runs` and `variants`), each variant's into its own
/// `slurm/` folder, and `submit.sh` into `dir`.
pub fn generate_sweep_slurm(
    runs: &[QsmRun], bids_dir: &Path, output_dir: &Path, variants: &[(&Variant, &PipelineConfig)], segments: &[Segment],
    dir: &Path, opts: &SlurmOptions,
) -> crate::Result<SweepJobs> {
    let qsmxt_bin = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("qsmxt"));
    let q = |p: &Path| shell_quote(&p.display().to_string());
    let mut config_paths = Vec::new();
    for (v, config) in variants {
        let d = v.dir(output_dir);
        fs_err::create_dir_all(d.join("slurm"))?;
        config_paths.push(crate::dataset::write_pipeline_config(&d, config)?);
    }
    let common = |v: usize| format!("{} {} --config {} --variant {}", q(bids_dir), q(output_dir), q(&config_paths[v]),
        shell_quote(&variants[v].0.name));
    let mut shared = String::new();
    if let Some(n) = opts.num_echoes {
        shared.push_str(&format!(" \\\n  --num-echoes {n}"));
    }
    if opts.force {
        shared.push_str(" \\\n  --force");
    }
    if opts.debug {
        shared.push_str(" \\\n  --debug");
    }
    let mut segment_scripts = Vec::new();
    for (i, seg) in segments.iter().enumerate() {
        let (run, (v, _)) = (&runs[seg.run], &variants[seg.variant]);
        let slurm_dir = v.dir(output_dir).join("slurm");
        let job_name = match &seg.until {
            Some(step) => format!("qsmxt_{}_{}_shared-to-{step}", run.key, v.slug),
            None => format!("qsmxt_{}_{}", run.key, v.slug),
        };
        let mem_gb = opts.mem_gb.unwrap_or_else(|| mem_gb_for(seg.memory));
        let mut flags = shared.clone();
        if let Some(step) = &seg.until {
            flags.push_str(&format!(" \\\n  --until {}", shell_quote(step)));
        } else {
            if let Some(dir) = opts.source_dicom {
                flags.push_str(&format!(" \\\n  --source-dicom {}", q(dir)));
            }
            if let Some(outputs) = opts.dicom_outputs.filter(|o| !o.is_empty()) {
                flags.push_str(&format!(" \\\n  --dicom-outputs {}", shell_quote(&outputs.join(","))));
            }
        }
        let script = format!(
            "{header}# Segment {i}: {steps}\nexec {bin} run {common} \\\n  --include {include} \\\n  --no-dataset-steps \\\n  --n-procs {cpus}{flags}\n",
            header = sbatch_header(&job_name, &slurm_dir, opts, mem_gb),
            steps = if seg.steps.is_empty() { "nothing left to compute".to_string() } else { seg.steps.join(", ") },
            bin = q(&qsmxt_bin), common = common(seg.variant), include = shell_quote(&run.key.to_string()), cpus = opts.cpus,
        );
        let path = slurm_dir.join(format!("{job_name}.sh"));
        fs_err::write(&path, script)?;
        segment_scripts.push(path);
    }
    let includes: Vec<String> = runs.iter().map(|r| shell_quote(&r.key.to_string())).collect();
    let mut aggregate_scripts = Vec::new();
    for (k, (v, config)) in variants.iter().enumerate() {
        let slurm_dir = v.dir(output_dir).join("slurm");
        let mem = opts.mem_gb.unwrap_or_else(|| mem_gb_for(aggregate_estimate(runs, config, opts.cpus)));
        let mut flags = shared.clone();
        if opts.clean_intermediates {
            flags.push_str(" \\\n  --clean-intermediates");
        }
        let script = format!(
            "{header}exec {bin} aggregate {common} \\\n  --include {includes}{flags} \\\n  --command-line {cmd}\n",
            header = sbatch_header("qsmxt_aggregate", &slurm_dir, opts, mem), bin = q(&qsmxt_bin), common = common(k),
            includes = includes.join(" "), cmd = shell_quote(&opts.command_line),
        );
        let path = slurm_dir.join("qsmxt_aggregate.sh");
        fs_err::write(&path, script)?;
        aggregate_scripts.push(path);
    }
    let mut submit = String::from(
        "#!/bin/bash\n\
         # Submit a sweep's jobs: each segment of its step graph after the one it follows, and each\n\
         # variant's aggregation job after every one of its own (--dependency=afterok).\n\
         set -euo pipefail\n",
    );
    for (i, (seg, script)) in segments.iter().zip(&segment_scripts).enumerate() {
        let dep = seg.parent.map(|p| format!("--dependency=afterok:$s{p} ")).unwrap_or_default();
        submit.push_str(&format!("s{i}=$(sbatch --parsable {dep}{} | cut -d';' -f1)\n", q(script)));
    }
    for (k, script) in aggregate_scripts.iter().enumerate() {
        let deps: Vec<String> = segments.iter().enumerate().filter(|(_, s)| s.is_leaf() && s.variant == k).map(|(i, _)| format!("$s{i}")).collect();
        submit.push_str(&format!("a{k}=$(sbatch --parsable --dependency=afterok:{} {} | cut -d';' -f1)\n", deps.join(":"), q(script)));
    }
    // The comparison runs once every aggregation has ended, whether or not each succeeded: it
    // compares what there is.
    fs_err::create_dir_all(dir)?;
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let compare_script = dir.join("qsmxt_compare.sh");
    fs_err::write(&compare_script, format!(
        "{header}exec {bin} compare {out} --sweep {name}\n",
        header = sbatch_header("qsmxt_compare", dir, opts, 2), bin = q(&qsmxt_bin), out = q(output_dir), name = shell_quote(&name),
    ))?;
    let aggs: Vec<String> = (0..aggregate_scripts.len()).map(|k| format!("$a{k}")).collect();
    submit.push_str(&format!("sbatch --parsable --dependency=afterany:{} {} >/dev/null\n", aggs.join(":"), q(&compare_script)));
    submit.push_str(&format!("echo \"Submitted {} segment job(s), {} aggregation job(s) and the comparison\"\n", segments.len(), variants.len()));
    let submit_script = dir.join("submit.sh");
    fs_err::write(&submit_script, submit)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in segment_scripts.iter().chain(&aggregate_scripts).chain([&compare_script, &submit_script]) {
            let _ = fs_err::set_permissions(p, std::fs::Permissions::from_mode(0o755));
        }
    }
    Ok(SweepJobs { segment_scripts, aggregate_scripts, compare_script, submit_script })
}

/// The job ids [`submit_sweep`] got: the segments', each variant's aggregation and the comparison.
pub type Submitted = (Vec<String>, Vec<String>, String);

/// Submit a sweep's jobs as its `submit.sh` does.
pub fn submit_sweep(segments: &[Segment], jobs: &SweepJobs) -> crate::Result<Submitted> {
    submit_sweep_with(std::ffi::OsStr::new("sbatch"), segments, jobs)
}

fn submit_sweep_with(bin: &std::ffi::OsStr, segments: &[Segment], jobs: &SweepJobs) -> crate::Result<Submitted> {
    let mut ids: Vec<String> = Vec::new();
    for (seg, script) in segments.iter().zip(&jobs.segment_scripts) {
        let dep: Vec<String> = seg.parent.map(|p| vec![format!("--dependency=afterok:{}", ids[p])]).unwrap_or_default();
        ids.push(sbatch(bin, &dep, script)?);
    }
    let mut aggs = Vec::new();
    for (k, script) in jobs.aggregate_scripts.iter().enumerate() {
        let deps: Vec<&str> = segments.iter().zip(&ids).filter(|(s, _)| s.is_leaf() && s.variant == k).map(|(_, id)| id.as_str()).collect();
        aggs.push(sbatch(bin, &[format!("--dependency=afterok:{}", deps.join(":"))], script)?);
    }
    let compare = sbatch(bin, &[format!("--dependency=afterany:{}", aggs.join(":"))], &jobs.compare_script)?;
    Ok((ids, aggs, compare))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutils::slurm::{dummy_run_with_key, opts};

    /// Two variants sharing everything up to the inversion on one run: a shared job stopped after
    /// the last shared step, each variant's own job after it, and each variant's aggregation after
    /// its own job.
    #[test]
    fn a_sweeps_jobs_follow_its_step_graph() {
        let dir = tempfile::tempdir().unwrap();
        let runs = vec![dummy_run_with_key("01", None)];
        let (a, b) = (Variant::new("inv.qsm-tkd").unwrap(), Variant::new("inv.qsm-rts").unwrap());
        let config = PipelineConfig::default();
        let seg = |variant: usize, until: Option<&str>, parent: Option<usize>| Segment {
            run: 0, variant, variants: vec![variant], until: until.map(str::to_string), steps: vec!["invert".into()], parent, memory: 1 << 30,
        };
        let segments = vec![seg(0, Some("bgremove"), None), seg(0, None, Some(0)), seg(1, None, Some(0))];
        let jobs = generate_sweep_slurm(&runs, Path::new("/bids"), dir.path(), &[(&a, &config), (&b, &config)], &segments,
            &dir.path().join("sweep"), &opts("acc", None, None)).unwrap();
        let shared = fs_err::read_to_string(&jobs.segment_scripts[0]).unwrap();
        assert!(shared.contains("--until 'bgremove'") && shared.contains("--variant 'inv.qsm-tkd'"), "{shared}");
        let own = fs_err::read_to_string(&jobs.segment_scripts[2]).unwrap();
        assert!(!own.contains("--until") && own.contains("--variant 'inv.qsm-rts'") && own.contains("--no-dataset-steps"), "{own}");
        let submit = fs_err::read_to_string(&jobs.submit_script).unwrap();
        assert!(submit.contains("s1=$(sbatch --parsable --dependency=afterok:$s0 "), "{submit}");
        assert!(submit.contains("s2=$(sbatch --parsable --dependency=afterok:$s0 "), "{submit}");
        assert!(submit.contains("--dependency=afterok:$s1 ") && submit.contains("--dependency=afterok:$s2 "), "{submit}");
        assert_eq!(jobs.aggregate_scripts.len(), 2);
        assert!(submit.contains("--dependency=afterany:$a0:$a1 "), "the comparison after every aggregation: {submit}");
        let compare = fs_err::read_to_string(&jobs.compare_script).unwrap();
        assert!(compare.contains(" compare ") && compare.contains("--sweep 'sweep'"), "{compare}");
    }
}
