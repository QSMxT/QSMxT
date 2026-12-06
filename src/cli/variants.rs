use clap::Subcommand;
use std::path::PathBuf;

/// `qsmxt variants`: the named variants of a dataset, in `<dir>/derivatives/qsmxt-variants/`.
#[derive(Subcommand, Debug)]
pub enum VariantsCommand {
    /// List a dataset's variants: name, status and runs
    List {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
    },
    /// Make the results in derivatives/qsmxt/ a named variant, moving them into
    /// derivatives/qsmxt-variants/<name>/
    Keep {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name
        name: String,
    },
    /// Rename a variant: its folder moves to the new name's, and its records, the index and the
    /// sweeps that made it name it anew
    Rename {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name or slug
        old: String,
        /// Its new name
        new: String,
        /// Say what would change, and change nothing
        #[arg(long)]
        dry: bool,
        /// Rename a variant recorded as running when no run of it is going on (one stopped before
        /// finishing). A run in progress on this file system is refused regardless
        #[arg(long)]
        force: bool,
        /// Print what was renamed and updated as JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove the steps kept in derivatives/qsmxt-variants/steps/ that no variant uses any more
    Gc {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// Say what would be removed, and remove nothing
        #[arg(long)]
        dry: bool,
    },
    /// Remove some runs from a variant: their results, workflow folders and records, and the
    /// shared steps only they used
    RmRun {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name
        name: String,
        /// The keys of the runs to remove, such as sub-1_acq-gre_MEGRE
        #[arg(required = true)]
        runs: Vec<String>,
        /// Say what would be removed, and remove nothing
        #[arg(long)]
        dry: bool,
    },
    /// Remove a variant and its results, and the shared steps only it used. A variant other
    /// results sets build on is refused unless --with-dependents or --orphan says what becomes of them
    Rm {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name
        name: String,
        /// Say what would be removed, and remove nothing
        #[arg(long)]
        dry: bool,
        /// Remove the results sets built on it too
        #[arg(long, conflicts_with = "orphan")]
        with_dependents: bool,
        /// Keep the results sets built on it, marked orphaned (their results stay)
        #[arg(long)]
        orphan: bool,
    },
}

/// `qsmxt sweep`: sweep files (`qsmxt run --sweep-file`).
#[derive(Subcommand, Debug)]
pub enum SweepCommand {
    /// Print a commented sweep file to start from
    Init {
        /// Write it to this file instead of printing it (an existing file is refused)
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

/// `qsmxt compare`.
#[derive(clap::Args, Debug)]
pub struct CompareArgs {
    /// The BIDS directory, or the output directory given to `qsmxt run`
    pub dir: PathBuf,

    /// Compare these variants, comma-separated, by name (if omitted: every variant, or the
    /// sweep's)
    #[arg(long, value_delimiter = ',', conflicts_with = "sweep")]
    pub variants: Vec<String>,

    /// Compare the variants this sweep made, into its folder (if omitted: into
    /// qsmxt-variants/compare/)
    #[arg(long, value_name = "NAME")]
    pub sweep: Option<String>,
}
