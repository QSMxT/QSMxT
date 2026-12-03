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
    /// derivatives/qsmxt-variants/<name>/ (they stay cached there)
    Keep {
        /// The BIDS directory, or the output directory given to `qsmxt run`
        dir: PathBuf,
        /// The variant's name
        name: String,
    },
    /// Remove a variant and its results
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
