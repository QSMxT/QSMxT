//! `qsmxt tui`: the TUI, then what it was left to do. The TUI builds a run's options as plain
//! data; here they become `qsmxt run`'s or `qsmxt slurm`'s arguments, and the run starts as that
//! command would.

use crate::cli::{AcceptArgs, DatasetArgs, DicomExportArgs, RunArgs, RunFilterArgs, SlurmArgs, UpdateArgs};
use qsmxt_tui::{Outcome, RunOptions, SlurmOptions, SweepOptions};

pub fn execute(bids_dir: Option<std::path::PathBuf>) -> qsmxt_io::Result<()> {
    match qsmxt_tui::run_tui(std::sync::Arc::new(super::update::TuiInstaller), bids_dir)? {
        // Only a Design task (`qsmxt pipelines new|edit --tui`) saves or discards a pipeline.
        Outcome::Quit | Outcome::PipelineSaved { .. } | Outcome::PipelineDiscarded | Outcome::Converted { .. } | Outcome::ConvertQuit { .. } => Ok(()),
        // Confirmed in the TUI's update window, so not asked again.
        Outcome::BuildMain => {
            let result = super::update::execute(UpdateArgs { yes: true, force: false, main: true, version: None, list: false, allow_unverified: false });
            if result.is_ok() {
                println!("\nRestart qsmxt to use the new version.");
            }
            result
        }
        Outcome::Run(options) => super::run::execute(run_args(options)),
        Outcome::Slurm(options) => super::slurm::execute(slurm_args(options)),
    }
}

/// `qsmxt dicom-convert --tui` and `qsmxt nifti-convert --tui`: the TUI's Convert task.
/// Converted: say where (status 0), then open the dataset in `qsmxt tui` if asked. Quit without
/// converting: say so, with status 3 ([`qsmxt_tui::EXIT_DISCARDED`]); quit after a failed
/// conversion: that error (status 1).
pub fn convert_task(spec: qsmxt_tui::TaskSpec) -> qsmxt_io::Result<()> {
    match qsmxt_tui::run_task(std::sync::Arc::new(super::update::TuiInstaller), spec)? {
        Outcome::Converted { bids_dir, open_tui, log } => {
            for line in log {
                println!("{line}");
            }
            println!("Converted: BIDS written to {}", bids_dir.display());
            if open_tui {
                return execute(Some(bids_dir));
            }
            Ok(())
        }
        Outcome::ConvertQuit { failed: Some(e) } => Err(qsmxt_io::error::QsmxtError::Dicom(e)),
        _ => {
            println!("Quit: nothing was converted");
            std::process::exit(qsmxt_tui::EXIT_DISCARDED);
        }
    }
}

/// `qsmxt run`'s arguments for the TUI's run.
pub fn run_args(o: RunOptions) -> RunArgs {
    let RunOptions {
        accept_recommendations, accept_reference_settings, bids_dir, output_dir, config, include, exclude,
        num_echoes, source_dicom, dicom_outputs, dry, local, exec, no_dataset_steps, pipeline, variant, replace, from_pipeline, sweep,
    } = o;
    RunArgs {
        dataset: DatasetArgs { bids_dir, output_dir, config, filter: RunFilterArgs { include, exclude }, num_echoes },
        pipeline: pipeline.into(), dicom: DicomExportArgs { source_dicom, dicom_outputs }, dry,
        accept: AcceptArgs { accept_recommendations, accept_reference_settings },
        exec, local, no_dataset_steps, until: None, events: None, run_id: None,
        variant: crate::cli::VariantArgs { variant, replace, from_pipeline },
        sweep: sweep_args(sweep),
    }
}

/// `qsmxt slurm`'s arguments for the TUI's SLURM run.
pub fn slurm_args(o: SlurmOptions) -> SlurmArgs {
    let SlurmOptions {
        accept_recommendations, accept_reference_settings, bids_dir, output_dir, config, job, include, exclude,
        num_echoes, exec, source_dicom, dicom_outputs, pipeline, variant, replace, from_pipeline, sweep,
    } = o;
    SlurmArgs {
        dataset: DatasetArgs { bids_dir, output_dir, config, filter: RunFilterArgs { include, exclude }, num_echoes },
        job, exec,
        dicom: DicomExportArgs { source_dicom, dicom_outputs },
        accept: AcceptArgs { accept_recommendations, accept_reference_settings }, pipeline: pipeline.into(),
        variant: crate::cli::VariantArgs { variant, replace, from_pipeline },
        sweep: sweep_args(sweep),
    }
}

/// `qsmxt run`'s (or `slurm`'s) sweep arguments for the TUI's sweep.
fn sweep_args(o: SweepOptions) -> crate::cli::SweepArgs {
    let SweepOptions { sweep, sweep_name, sweep_file, max_variants, skip_invalid, replace_variants } = o;
    crate::cli::SweepArgs { sweep, sweep_name, sweep_file, variants: vec![], max_variants, skip_invalid, replace_variants }
}
