use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// `qsmxt pipelines`: the saved pipelines in your library (`~/.qsmxt/pipelines/`, or
/// `$QSMXT_PIPELINES_DIR`) and in a dataset's `code/qsmxt/pipelines/`.
#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum PipelinesCommand {
    /// List the built-in pipelines, the dataset's (with --bids) and your library's
    List {
        /// Also list this BIDS dataset's pipelines (its code/qsmxt/pipelines/)
        #[arg(long)]
        bids: Option<PathBuf>,
    },
    /// Show the settings a pipeline changes from QSMxT's defaults, or from another pipeline
    Show {
        /// The pipeline: a built-in id, a saved pipeline's name, or a file
        name: String,
        /// Compare with this pipeline instead of QSMxT's defaults
        #[arg(long, value_name = "PIPELINE")]
        diff: Option<String>,
        /// Also look in this BIDS dataset's pipelines
        #[arg(long)]
        bids: Option<PathBuf>,
    },
    /// Save settings to your library under a name: a configuration file, or the settings that
    /// `qsmxt run`'s flags give. The orientation groups and the tools whose derivatives are used
    /// belong to a dataset, and are left out
    Save(PipelinesSaveArgs),
    /// Rename a pipeline in your library
    Rename {
        /// The library pipeline's name
        name: String,
        /// Its new name
        new_name: String,
    },
    /// Copy a pipeline (built-in, the dataset's or your library's) into your library under a new
    /// name
    Copy {
        /// The pipeline to copy: a built-in id, a saved pipeline's name, or a file
        name: String,
        /// The copy's name
        new_name: String,
        /// Also look in this BIDS dataset's pipelines
        #[arg(long)]
        bids: Option<PathBuf>,
    },
    /// Remove a pipeline from your library. Results made with it are not touched
    Rm {
        /// The library pipeline's name
        name: String,
    },
    /// Write a pipeline to a file, with its name and description
    Export {
        /// The pipeline: a built-in id, a saved pipeline's name, or a file
        name: String,
        /// The file to write (TOML)
        file: PathBuf,
        /// Also look in this BIDS dataset's pipelines
        #[arg(long)]
        bids: Option<PathBuf>,
    },
    /// Add a pipeline file to your library. A settings file without a [saved_pipeline] name, such
    /// as a run's pipeline_config.toml, needs --name
    Import {
        /// The pipeline file (TOML)
        file: PathBuf,
        /// The name to save it under (default: the file's own)
        #[arg(long)]
        name: Option<String>,
        /// Replace a library pipeline of the same name
        #[arg(long)]
        replace: bool,
    },
    /// Copy a pipeline from your library into a BIDS dataset's code/qsmxt/pipelines/, so it
    /// travels with the dataset
    #[command(name = "save-to-dataset")]
    SaveToDataset {
        /// The library pipeline's name
        name: String,
        /// The BIDS dataset
        bids_dir: PathBuf,
        /// Replace the dataset's copy of the same name
        #[arg(long)]
        replace: bool,
    },
}

#[derive(Parser, Debug)]
pub struct PipelinesSaveArgs {
    /// The pipeline's name, such as "RTS, PDF, 7T"; its file is named after it (rts-pdf-7t.toml)
    pub name: String,

    /// A line saying what the pipeline is for (if omitted: none)
    #[arg(long)]
    pub description: Option<String>,

    /// Replace a library pipeline of the same name
    #[arg(long)]
    pub replace: bool,

    /// Start from this configuration file (TOML) rather than QSMxT's defaults
    #[arg(long)]
    pub config: Option<PathBuf>,

    #[command(flatten)]
    pub pipeline: crate::cli_settings::SettingsArgs,
}
