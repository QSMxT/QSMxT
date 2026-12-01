//! How a run runs, as opposed to what it computes: the threads and memory of a local run, the
//! Slurm job's resources, and the cache, log and clean-up options of both. These are not
//! settings of the pipeline's config (the settings registry describes those), so they are
//! described here, once.
//!
//! Each option's flag name, help and the TUI's label are one [`RunOption`]. The option structs
//! are what `qsmxt run` and `qsmxt slurm` flatten into their arguments (with the `clap` feature,
//! which the binary turns on; the help is the [`RunOption`]'s) and what the TUI hands the
//! binary to start a run; the TUI's rows take their labels and help from the same entries.

use crate::executor::slurm::{DEFAULT_CPUS, DEFAULT_TIME};

/// One run option: its flag, its help (for `--help` and the TUI's row), and the TUI's label.
#[derive(Debug, Clone, Copy)]
pub struct RunOption {
    /// The flag's long name, without the dashes.
    pub long: &'static str,
    /// The TUI's label, indented as the Execution tab shows it.
    pub label: &'static str,
    pub help: &'static str,
    /// The TUI row's help where the form reads the row differently from the flag (`none` for no
    /// memory limit).
    pub form_help: Option<&'static str>,
}

impl RunOption {
    /// The flag as typed: `--n-procs`.
    pub fn flag(&self) -> String {
        format!("--{}", self.long)
    }

    /// The help the TUI's row shows.
    pub fn row_help(&self) -> &'static str {
        self.form_help.unwrap_or(self.help)
    }
}

const fn opt(long: &'static str, label: &'static str, help: &'static str) -> RunOption {
    RunOption { long, label, help, form_help: None }
}

pub const N_PROCS: RunOption = opt("n-procs", "  Num processes",
    "Number of parallel threads (if omitted: the number of CPUs available)");
pub const MEM_LIMIT_GB: RunOption = RunOption {
    form_help: Some("Memory limit in GB for concurrent run scheduling: empty detects it (the memory available, \
                     within a Slurm job's or container's memory limit when there is one), a number of GB, or none \
                     for no limit"),
    ..opt("mem-limit-gb", "  Memory limit (GB)",
          "Memory limit in GB for concurrent run scheduling (if omitted: the memory available, within a Slurm \
           job's or container's memory limit when there is one)")
};
pub const NO_MEM_LIMIT: RunOption = opt("no-mem-limit", "", "Disable memory-aware concurrency limiting");
pub const FORCE: RunOption = opt("force", "Force re-run", "Force re-run, ignoring cached pipeline state");
pub const DEBUG: RunOption = opt("debug", "Debug logging", "Enable debug logging");
pub const CLEAN_INTERMEDIATES: RunOption = opt("clean-intermediates", "Clean intermediates",
    "Once every run (and any multi-orientation combination) is done, delete the intermediate images under \
     workflow/. Published outputs, per-step provenance and the cache state are kept: a re-run with the same \
     configuration recomputes nothing, one with a changed configuration recomputes the intermediates it needs");
pub const ACCOUNT: RunOption = opt("account", "  SLURM account", "SLURM account name");
pub const PARTITION: RunOption = opt("partition", "  SLURM partition",
    "SLURM partition (if omitted: the cluster's default)");
pub const TIME: RunOption = opt("time", "  SLURM time limit", "Wall time limit (e.g., 02:00:00)");
pub const MEM: RunOption = opt("mem", "  SLURM memory (GB)",
    "Memory per job in GB [default: estimated per run from its size and the pipeline]");
pub const CPUS_PER_TASK: RunOption = opt("cpus-per-task", "  SLURM CPUs/Task", "CPUs per task");
pub const SUBMIT: RunOption = opt("submit", "  Auto-submit", "Auto-submit scripts via sbatch");

/// How a pipeline command runs: the cache, the log and the intermediates.
#[derive(Debug, Default, Clone, PartialEq)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct ExecOptions {
    #[cfg_attr(feature = "clap", arg(long = FORCE.long, help = FORCE.help))]
    pub force: bool,
    #[cfg_attr(feature = "clap", arg(long = DEBUG.long, help = DEBUG.help))]
    pub debug: bool,
    #[cfg_attr(feature = "clap", arg(long = CLEAN_INTERMEDIATES.long, help = CLEAN_INTERMEDIATES.help))]
    pub clean_intermediates: bool,
}

/// A local run's threads and memory.
#[derive(Debug, Default, Clone, PartialEq)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct LocalRunOptions {
    #[cfg_attr(feature = "clap", arg(long = N_PROCS.long, help = N_PROCS.help))]
    pub n_procs: Option<usize>,
    #[cfg_attr(feature = "clap", arg(long = MEM_LIMIT_GB.long, help = MEM_LIMIT_GB.help))]
    pub mem_limit_gb: Option<f64>,
    #[cfg_attr(feature = "clap", arg(long = NO_MEM_LIMIT.long, help = NO_MEM_LIMIT.help))]
    pub no_mem_limit: bool,
}

/// A Slurm job's account and resources, and whether to submit the jobs.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "clap", derive(clap::Args))]
pub struct SlurmJobOptions {
    #[cfg_attr(feature = "clap", arg(long = ACCOUNT.long, help = ACCOUNT.help))]
    pub account: String,
    #[cfg_attr(feature = "clap", arg(long = PARTITION.long, help = PARTITION.help))]
    pub partition: Option<String>,
    #[cfg_attr(feature = "clap", arg(long = TIME.long, help = TIME.help, default_value = DEFAULT_TIME))]
    pub time: String,
    #[cfg_attr(feature = "clap", arg(long = MEM.long, help = MEM.help))]
    pub mem: Option<usize>,
    #[cfg_attr(feature = "clap", arg(long = CPUS_PER_TASK.long, help = CPUS_PER_TASK.help, default_value_t = DEFAULT_CPUS))]
    pub cpus_per_task: usize,
    #[cfg_attr(feature = "clap", arg(long = SUBMIT.long, help = SUBMIT.help))]
    pub submit: bool,
}

impl SlurmJobOptions {
    /// The defaults `qsmxt slurm` takes, for `account`.
    pub fn for_account(account: impl Into<String>) -> Self {
        Self { account: account.into(), partition: None, time: DEFAULT_TIME.to_string(), mem: None,
               cpus_per_task: DEFAULT_CPUS, submit: false }
    }
}
