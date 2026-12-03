use clap::{Parser, Subcommand, ValueEnum};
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
    /// Show the settings a pipeline changes from QSMxT's defaults, or from another pipeline; its
    /// methods text and pipeline graph, planned on a typical scan (or on a run with --run)
    Show {
        /// The pipeline: a built-in id, a saved pipeline's name, or a file
        name: String,
        /// Compare with this pipeline instead of QSMxT's defaults
        #[arg(long, value_name = "PIPELINE", conflicts_with_all = ["methods", "graph", "json"])]
        diff: Option<String>,
        /// Also look in this BIDS dataset's pipelines
        #[arg(long)]
        bids: Option<PathBuf>,
        /// Plan on this run of the --bids dataset (e.g. sub-1_ses-1_run-1) rather than a typical
        /// scan: its echoes, field strength and grid, and whether its phase is in radians. If
        /// omitted: planned on a typical scan, steps that depend on the data drawn as conditional
        #[arg(long, value_name = "RUN", requires = "bids")]
        run: Option<String>,
        /// Print the methods text (Markdown)
        #[arg(long, conflicts_with_all = ["graph", "json"])]
        methods: bool,
        /// Print the pipeline graph. If omitted: no graph (the settings, or what --methods or
        /// --json print)
        #[arg(long, value_enum, value_name = "FORMAT", conflicts_with = "json")]
        graph: Option<GraphFormat>,
        /// Print everything as one JSON object, for front ends
        #[arg(long)]
        json: bool,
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

/// How `qsmxt pipelines show --graph` writes the pipeline graph.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphFormat {
    /// SVG, as `pipeline.svg`
    Svg,
    /// Mermaid, as `pipeline.mmd`
    Mermaid,
    /// The graph's nodes, edges and items as JSON
    Json,
    /// Text, as the TUI's Methods tab shows it
    Text,
}
