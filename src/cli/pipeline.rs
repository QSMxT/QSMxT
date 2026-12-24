use clap::{Args, Parser};
use std::path::PathBuf;

use super::*;

// ─── Pipeline commands ───

/// Which runs of a dataset to process: the `--include` and `--exclude` patterns.
#[derive(Args, Debug, Default)]
pub struct RunFilterArgs {
    /// Include only runs matching these glob patterns (e.g. "sub-1*" "*ses-pre*") (if omitted:
    /// every run)
    #[arg(long, num_args = 1..)]
    pub include: Option<Vec<String>>,

    /// Exclude runs matching these glob patterns (e.g. "*mygrea*") (if omitted: none)
    #[arg(long, num_args = 1..)]
    pub exclude: Option<Vec<String>>,
}

/// The dataset a pipeline command works on: where it is and its outputs go, the configuration
/// file, and which runs and echoes.
#[derive(Args, Debug, Default)]
pub struct DatasetArgs {
    /// Input BIDS directory
    pub bids_dir: PathBuf,

    /// Output directory (defaults to bids_dir; outputs go into <dir>/derivatives/qsmxt/)
    pub output_dir: Option<PathBuf>,

    /// Pipeline configuration file (TOML)
    #[arg(long)]
    pub config: Option<PathBuf>,

    #[command(flatten)]
    pub filter: RunFilterArgs,

    /// Process only this many echoes, the earliest by echo time (if omitted: every echo)
    #[arg(long)]
    pub num_echoes: Option<usize>,
}

impl DatasetArgs {
    /// The dataset, output and configuration paths made absolute against the working directory.
    /// Every path a run records (its state file's outputs, the step store, provenance, Slurm
    /// scripts) comes from these, so a later run from another directory, or another reader, finds
    /// the same files. A path that cannot be made absolute is left as it is.
    pub fn absolute(mut self) -> Self {
        fn abs(p: std::path::PathBuf) -> std::path::PathBuf {
            std::path::absolute(&p).unwrap_or(p)
        }
        self.bids_dir = abs(self.bids_dir);
        self.output_dir = self.output_dir.map(abs);
        self.config = self.config.map(abs);
        self
    }

    /// Where the outputs go: `<output_dir or bids_dir>/derivatives/qsmxt/`'s parent.
    pub fn base_dir(&self) -> &std::path::Path {
        self.output_dir.as_deref().unwrap_or(&self.bids_dir)
    }

    /// The runs to discover.
    pub fn discovery_filter(&self) -> qsmxt_io::bids::discovery::DiscoveryFilter {
        qsmxt_io::bids::discovery::DiscoveryFilter {
            include: self.filter.include.clone(),
            exclude: self.filter.exclude.clone(),
            num_echoes: self.num_echoes,
        }
    }
}

/// How a pipeline command runs: the cache, the log and the intermediates (described with the
/// other run options, in [`qsmxt_io::run_options`]).
pub use qsmxt_io::run_options::ExecOptions as ExecArgs;
pub use qsmxt_io::run_options::{LocalRunOptions, SlurmJobOptions};

/// DICOM export's run options (the export itself is `--export-dicom`, a setting).
#[derive(Args, Debug, Default)]
pub struct DicomExportArgs {
    /// Optional source DICOM directory; inherit patient/study identity from the
    /// original DICOMs when exporting (used with --export-dicom)
    #[arg(long)]
    pub source_dicom: Option<PathBuf>,

    /// Restrict DICOM export to these maps (default: all produced); repeat the flag or
    /// comma-separate them (used with --export-dicom)
    #[arg(long, value_delimiter = ',', action = clap::ArgAction::Append, ignore_case = true,
          value_parser = clap::builder::PossibleValuesParser::new(DICOM_OUTPUT_TOKENS))]
    pub dicom_outputs: Option<Vec<String>>,
}

/// Which of the chosen methods' recommendations to apply before running.
#[derive(Args, Debug, Default, Clone, Copy)]
pub struct AcceptArgs {
    /// Apply the recommended value of every reasoned recommendation that is not dismissed
    /// (required, recommended and discouraged findings, each with its reason) before running.
    /// The original authors' settings are not applied; see --accept-reference-settings. Two
    /// equally strong recommendations that disagree on a setting are left for you to choose.
    /// Without it, no setting is ever changed
    #[arg(long)]
    pub accept_recommendations: bool,

    /// Apply the original authors' settings of the chosen methods (what their code, paper or
    /// README does, where no reason is given that it is better) before running, so the run
    /// follows the methods' reference pipelines. Two methods whose authors' settings disagree on
    /// a setting are left for you to choose; a reasoned recommendation on the same setting wins
    /// when --accept-recommendations is also given
    #[arg(long)]
    pub accept_reference_settings: bool,
}

/// A named variant: results kept beside other pipelines' results for the same dataset.
#[derive(Args, Debug, Default, Clone)]
pub struct VariantArgs {
    /// Keep the results as a named variant, in <dir>/derivatives/qsmxt-variants/<name>/, beside
    /// other variants of the same dataset. Without a name, the name of the pipeline given with
    /// --pipeline. A name already holding results made with other settings is refused (if
    /// omitted: the results go to derivatives/qsmxt/)
    #[arg(long, value_name = "NAME", num_args = 0..=1, default_missing_value = "")]
    pub variant: Option<String>,

    /// With --variant: replace a variant of the same name made with other settings (its results
    /// are removed first)
    #[arg(long, requires = "variant")]
    pub replace: bool,

    /// With --variant: the saved pipeline the variant is run from, recorded in its variant.json
    /// when it is not the variant's own name (the TUI's "Keep both")
    #[arg(long, value_name = "NAME", requires = "variant", hide = true)]
    pub from_pipeline: Option<String>,
}

/// A sweep: several named variants of one base pipeline, run side by side
/// ([`qsmxt_engine::sweep`]).
#[derive(Args, Debug, Default, Clone)]
pub struct SweepArgs {
    /// Sweep a setting over these values, each value one variant: the setting by its qsmxt run
    /// option or path, as --sweep qsm-algorithm=rts,tv. Several --sweep flags form a product. The
    /// variants are kept in <dir>/derivatives/qsmxt-variants/ (if omitted: no sweep)
    #[arg(long, value_name = "SETTING=VALUES", action = clap::ArgAction::Append,
          conflicts_with_all = ["variant", "sweep_file", "variants"])]
    pub sweep: Vec<String>,

    /// The name of a --sweep sweep: its variants' name prefix and its folder in
    /// qsmxt-variants/sweeps/ (if omitted: sweep)
    #[arg(long, value_name = "NAME", requires = "sweep")]
    pub sweep_name: Option<String>,

    /// Run the sweep in this file: a base pipeline, axes, variants given outright and
    /// combinations left out (`qsmxt sweep init` prints a template) (if omitted: no sweep)
    #[arg(long, value_name = "FILE", conflicts_with_all = ["variant", "variants"])]
    pub sweep_file: Option<PathBuf>,

    /// Run each of these saved or built-in pipelines as a variant of its own name,
    /// comma-separated (if omitted: no variants)
    #[arg(long, value_name = "PIPELINES", value_delimiter = ',', conflicts_with = "variant")]
    pub variants: Vec<String>,

    /// The most variants a sweep may have (if omitted: the sweep file's max_variants, else 32)
    #[arg(long, value_name = "N")]
    pub max_variants: Option<usize>,

    /// Drop the variants the data cannot run, listing them, rather than refuse the sweep
    #[arg(long)]
    pub skip_invalid: bool,

    /// Replace variants of the same names made with other settings (their results are removed
    /// first)
    #[arg(long)]
    pub replace_variants: bool,
}

impl SweepArgs {
    /// Whether a sweep is asked for.
    pub fn any(&self) -> bool {
        !self.sweep.is_empty() || self.sweep_file.is_some() || !self.variants.is_empty()
    }
}

#[derive(Parser, Debug)]
pub struct RunArgs {
    #[command(flatten)]
    pub dataset: DatasetArgs,

    #[command(flatten)]
    pub variant: VariantArgs,

    #[command(flatten)]
    pub sweep: SweepArgs,

    #[command(flatten)]
    pub pipeline: crate::cli_settings::SettingsArgs,

    #[command(flatten)]
    pub dicom: DicomExportArgs,

    /// Print the processing plan, the pipeline graph and the methods text without running
    /// anything or writing any file. Also lists what the configuration departs from in the
    /// chosen methods' reference pipelines, for every run's scan, and each covered setting's
    /// reference value; with --accept-recommendations or --accept-reference-settings, the
    /// settings that would change
    #[arg(long)]
    pub dry: bool,

    #[command(flatten)]
    pub accept: AcceptArgs,

    #[command(flatten)]
    pub exec: ExecArgs,

    /// Threads and memory (`--n-procs`, `--mem-limit-gb`, `--no-mem-limit`)
    #[command(flatten)]
    pub local: LocalRunOptions,

    /// Process each run and stop: skip the dataset-level steps (multi-orientation
    /// reconstruction, summary tables, cohort figures, provenance, dataset_description.json,
    /// pipeline_config.toml, methods.md, the pipeline graph, changes/) and log to
    /// logs/<run>.log instead of qsmxt.log.
    /// `qsmxt aggregate` does those steps once every run is done; `qsmxt slurm` uses the pair
    #[arg(long, conflicts_with = "dry")]
    pub no_dataset_steps: bool,

    /// Write what the run does as it happens to this file, one JSON object per line: the run
    /// starting, each step starting and finishing (with its time), each file written (its path
    /// and kind: mask, phase, field, chi, …), warnings and errors, and the run finishing. For
    /// front ends and scripts that follow a run. With --dry, the plan instead: each run's
    /// estimated memory, the settings and the output folder (a front end that runs each run on
    /// its own)
    #[arg(long, value_name = "FILE")]
    pub events: Option<PathBuf>,

    /// The id this invocation's events and status files carry (default: `<epoch>-<pid>`); a
    /// front end that starts the run names it
    #[arg(long, value_name = "ID", hide = true)]
    pub run_id: Option<String>,

    /// With --no-dataset-steps: stop each run after this step (a sweep's Slurm job of the steps
    /// its variants share)
    #[arg(long, value_name = "STEP", requires = "no_dataset_steps", hide = true)]
    pub until: Option<String>,
}

#[derive(Parser, Debug)]
pub struct AggregateArgs {
    /// The dataset, configuration and runs the workers processed
    #[command(flatten)]
    pub dataset: DatasetArgs,

    #[command(flatten)]
    pub variant: VariantArgs,

    #[command(flatten)]
    pub pipeline: crate::cli_settings::SettingsArgs,

    #[command(flatten)]
    pub exec: ExecArgs,

    /// The command recorded as the provenance Activity's `Command` (default: this command).
    /// `qsmxt slurm` sets it to the `qsmxt slurm ...` invocation that produced the outputs
    #[arg(long, hide = true)]
    pub command_line: Option<String>,
}

#[derive(Parser, Debug)]
pub struct InitArgs {
    /// Output file path (prints to stdout if not specified)
    #[arg(short, long)]
    pub output: Option<PathBuf>,
}

#[derive(Parser, Debug)]
pub struct ValidateArgs {
    /// Input BIDS directory
    pub bids_dir: PathBuf,

    #[command(flatten)]
    pub filter: RunFilterArgs,

    /// Print the report as one JSON object (subjects, runs, echoes, field strength, what each
    /// run can make, the pipelines that run on it, problems), for scripts and front ends
    #[arg(long)]
    pub json: bool,
}

#[derive(Parser, Debug)]
pub struct SlurmArgs {
    #[command(flatten)]
    pub dataset: DatasetArgs,

    #[command(flatten)]
    pub variant: VariantArgs,

    #[command(flatten)]
    pub sweep: SweepArgs,

    /// The jobs' account and resources (`--account`, `--partition`, `--time`, `--mem`,
    /// `--cpus-per-task`, `--submit`)
    #[command(flatten)]
    pub job: SlurmJobOptions,

    /// Passed to every job; the intermediates are cleaned by the aggregation job
    #[command(flatten)]
    pub exec: ExecArgs,

    #[command(flatten)]
    pub dicom: DicomExportArgs,

    #[command(flatten)]
    pub accept: AcceptArgs,

    #[command(flatten)]
    pub pipeline: crate::cli_settings::SettingsArgs,
}
