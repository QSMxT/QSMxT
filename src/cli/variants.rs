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
    /// Remove the steps kept in derivatives/qsmxt-variants/steps/ that no variant uses any more
    Gc {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// Say what would be removed, and remove nothing
        #[arg(long)]
        dry: bool,
    },
    /// Remove a variant and its results, and the shared steps only it used
    Rm {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name
        name: String,
        /// Say what would be removed, and remove nothing
        #[arg(long)]
        dry: bool,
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
