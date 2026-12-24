use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// Whether this build includes deep-learning (ONNX) support — shown in `--version` so a
/// non-`dl` build (e.g. the Windows/ARM64 binary) advertises the missing models up front.
#[cfg(feature = "dl")]
const DL_STATUS: &str = "deep-learning models: enabled";
#[cfg(not(feature = "dl"))]
const DL_STATUS: &str = "deep-learning models: DISABLED in this build (classical algorithms only)";

/// The maps `--dicom-outputs` can name: the exported series' suffixes, in lower case (matched
/// case-insensitively). One value per use, so a list cannot swallow the BIDS directory after it.
pub const DICOM_OUTPUT_TOKENS: [&str; 17] = [
    "magnitude", "chimap", "swi", "minip", "desc-swi_phase", "desc-paramagnetic_smwi", "desc-diamagnetic_smwi", "desc-paramagneticsmwi_minip",
    "desc-diamagneticsmwi_minip", "t2starmap", "r2starmap", "r2map", "r2primemap",
    "desc-paramagnetic_chimap", "desc-diamagnetic_chimap", "desc-total_chimap", "dseg",
];

#[derive(Parser, Debug)]
#[command(
    name = "qsmxt",
    version,
    long_version = const_format::formatcp!(
        "{}{}\nQSM.rs (qsm-core): {}\n{}",
        env!("CARGO_PKG_VERSION"),
        crate::commands::update::BUILD_COMMIT_SUFFIX,
        env!("QSM_CORE_DESCRIBE"),
        DL_STATUS,
    ),
    about = "QSMxT: Quantitative Susceptibility Mapping tool (Rust)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    /// Run the full QSM pipeline on a BIDS dataset
    Run(RunArgs),
    /// Generate a pipeline configuration file
    Init(InitArgs),
    /// List, save and manage saved pipelines, which `qsmxt run --pipeline <name>` runs
    Pipelines {
        #[command(subcommand)]
        command: PipelinesCommand,
    },
    /// List, keep, rename and remove a dataset's named variants (`qsmxt run --variant <name>`)
    Variants {
        #[command(subcommand)]
        command: VariantsCommand,
    },
    /// Sweeps: `qsmxt sweep init` prints a sweep file to start from (`qsmxt run --sweep-file`)
    Sweep {
        #[command(subcommand)]
        command: SweepCommand,
    },
    /// Compare a dataset's variants side by side: their statistics and reference tables stacked,
    /// and a report with a dot plot per structure and a slice of every map
    Compare(CompareArgs),
    /// Validate BIDS dataset structure for QSM processing
    Validate(ValidateArgs),
    /// Convert a DICOM directory to BIDS using automatic series classification
    #[command(name = "dicom-convert")]
    DicomConvert(DicomConvertArgs),
    /// Turn loose magnitude and phase NIfTI images, with or without JSON sidecars, into a BIDS
    /// dataset
    #[command(name = "nifti-convert")]
    NiftiConvert(NiftiConvertArgs),
    /// Generate SLURM job scripts for HPC execution: one job per run, then an aggregation job
    Slurm(SlurmArgs),
    /// Run the dataset-level steps over runs already processed with `qsmxt run
    /// --no-dataset-steps` (multi-orientation, summary tables, provenance, clean-up)
    Aggregate(AggregateArgs),
    /// Masking operations
    Mask {
        #[command(subcommand)]
        command: MaskCommand,
    },
    /// Multi-coil phase combination (uncombined receive-coil channels -> combined echoes)
    Combine {
        #[command(subcommand)]
        command: CombineCommand,
    },
    /// Phase unwrapping
    Unwrap {
        #[command(subcommand)]
        command: UnwrapCommand,
    },
    /// B0 field mapping from multi-echo phase (NIfTI in, ppm out)
    Fieldmap {
        #[command(subcommand)]
        command: FieldmapCommand,
    },
    /// Background field removal
    Bgremove {
        #[command(subcommand)]
        command: BgremoveCommand,
    },
    /// Dipole inversion
    Invert {
        #[command(subcommand)]
        command: InvertCommand,
    },
    /// Susceptibility source separation
    Separate {
        #[command(subcommand)]
        command: SeparateCommand,
    },
    /// QSMART vessel-aware reconstruction: total field -> susceptibility
    Qsmart(QsmartArgs),
    /// Susceptibility-weighted imaging
    Swi(SwiArgs),
    /// Whole-brain segmentation of a magnitude image with SynthSeg
    Segment(SegmentArgs),
    /// R2* mapping from multi-echo magnitude data
    R2star(R2starArgs),
    /// T2* mapping from multi-echo magnitude data
    T2star(T2starArgs),
    /// R2 mapping from multi-echo spin-echo (MESE) magnitude data (EPG)
    R2(R2Args),
    /// R2' mapping: measured as R2* - R2, or estimated from R2* by R2PRIMEnet
    R2prime(R2primeArgs),
    /// Inhomogeneity correction on magnitude data (makehomogeneous or N4)
    Homogeneity(HomogeneityArgs),
    /// Resample oblique volume to axial orientation
    Resample(ResampleArgs),
    /// Compute ROMEO phase quality map
    #[command(name = "quality-map")]
    QualityMap(QualityMapArgs),
    /// Download an example BIDS dataset to try the pipeline on
    Example(ExampleArgs),
    /// Launch interactive TUI for pipeline configuration
    Tui {
        /// A BIDS directory to start with: the Input tab opens on it, its runs scanned
        bids_dir: Option<PathBuf>,
    },
    /// Check for updates and optionally install the latest version, or install a particular
    /// release
    Update(UpdateArgs),
    /// Show the announcements from the QSMxT team, newest first
    News,
    /// Answer the web page's questions about its files (the page protocol's query methods), one
    /// JSON request per line on standard input and one reply per line on standard output: for the
    /// browser QSMxT, without starting a process each time
    Serve,
    /// Serve the QSMxT web page with QSMxT running here, natively: its terminal, TUI, runs and
    /// files (under --root), in a browser on this computer or, through an SSH tunnel, another
    #[cfg(not(target_os = "wasi"))]
    Web(WebArgs),
}

/// `qsmxt web`'s options.
#[cfg(not(target_os = "wasi"))]
#[derive(clap::Args, Debug)]
#[cfg_attr(test, derive(Default))]
pub struct WebArgs {
    /// The port to listen on
    #[arg(long, default_value_t = 8080)]
    pub port: u16,
    /// The address to listen on: this computer only by default (reach it from elsewhere through an
    /// SSH tunnel)
    #[arg(long, default_value = "127.0.0.1")]
    pub bind: String,
    /// The folder the page works in (its /data): its files, and where runs write (default: the
    /// last one used, else the current directory)
    #[arg(long)]
    pub root: Option<PathBuf>,
    /// Where the page may move its root to: any folder under this one, home (your home folder),
    /// or none (default: folders under --root with the open policy; none with the others)
    #[arg(long, value_name = "BASE")]
    pub browse: Option<String>,
    /// The page's files from this folder instead of the ones built in (developing the page:
    /// web/dist)
    #[arg(long)]
    pub ui: Option<PathBuf>,
    /// Do not open the address in a browser
    #[arg(long)]
    pub no_browser: bool,
    /// What the page may do with the files: open (everything), restricted (no downloads,
    /// identifying sidecar fields hidden, an access log), outputs-only (restricted, and only
    /// derivatives are seen); default: open. The flags below change single parts. Only open is
    /// accepted for now: the others, and the flags that restrict, are refused until the server
    /// enforces them for every operation
    #[arg(long, value_name = "PRESET")]
    pub policy: Option<String>,
    /// No downloads (files or zips)
    #[arg(long)]
    pub no_download: bool,
    /// No uploads
    #[arg(long)]
    pub no_upload: bool,
    /// Only derivatives are listed and read, never the raw inputs
    #[arg(long)]
    pub outputs_only: bool,
    /// Tables and plots only: no images are served
    #[arg(long)]
    pub quantitative_only: bool,
    /// Identifying sidecar fields (PatientName, dates, …), participants.tsv and sourcedata/ hidden
    #[arg(long)]
    pub hide_identifiers: bool,
    /// The terminal's shell: none, qsmxt (the page's own: qsmxt and file commands, in the root;
    /// the default), or full (a real login shell: anyone with access gets one)
    #[arg(long, value_name = "LEVEL")]
    pub shell: Option<String>,
    /// A file with the password hash (`qsmxt web --hash-password`); or set
    /// QSMXT_WEB_PASSWORD_HASH. Never the password itself on the command line
    #[arg(long, value_name = "FILE")]
    pub password_file: Option<PathBuf>,
    /// Append a line per request to this file (default with a policy other than open:
    /// <root>/.qsmxt/access.log)
    #[arg(long, value_name = "FILE")]
    pub access_log: Option<PathBuf>,
    /// Print a hash of the password typed on standard input, for --password-file, and exit
    #[arg(long)]
    pub hash_password: bool,
    /// A file holding the access token (keep it private: chmod 600); or set QSMXT_WEB_TOKEN.
    /// Default: a random token, printed in the address
    #[arg(long, value_name = "FILE")]
    pub token_file: Option<PathBuf>,
    /// The access token (default: a random one, as for --token-file). Every user of this
    /// computer can read it in the process list: prefer --token-file or QSMXT_WEB_TOKEN
    #[arg(long)]
    pub token: Option<String>,
}

#[derive(Parser, Debug)]
pub struct ExampleArgs {
    /// Directory to create or add the BIDS dataset in [default: qsmxt-example]
    pub output_dir: Option<PathBuf>,

    /// Which acquisition to fetch; repeat to add several to the one dataset
    /// [default: prisma-bridge-run1]
    #[arg(short, long, value_delimiter = ',')]
    pub name: Vec<String>,

    /// List the available acquisitions and exit
    #[arg(long)]
    pub list: bool,

    /// Rewrite acquisitions that are already present in the dataset
    #[arg(long)]
    pub force: bool,
}

#[derive(Parser, Debug)]
pub struct UpdateArgs {
    /// Update without prompting for confirmation
    #[arg(short, long)]
    pub yes: bool,

    /// Replace a development build (version 0.0.0) with the latest release. Without
    /// it, `qsmxt update` refuses on a dev build, since every release would look newer
    #[arg(long, conflicts_with = "main")]
    pub force: bool,

    /// Build the latest commit on the main branch from source and install it in place of
    /// this qsmxt. Needs the Rust toolchain (https://rustup.rs). The build is kept in
    /// ~/.qsmxt/build, so the next update rebuilds only what changed. `qsmxt update --force`
    /// goes back to the latest release
    #[arg(long)]
    pub main: bool,

    /// Install this release (such as 12.2.0 or v12.2.0), older or newer than the one running,
    /// instead of the latest. Releases from v9.0.0 on can be installed. If omitted, the latest
    /// release is installed
    #[arg(long, value_name = "VERSION", conflicts_with_all = ["main", "list"])]
    pub version: Option<String>,

    /// List the releases that --version can install, newest first, and exit
    #[arg(long, conflicts_with = "main")]
    pub list: bool,

    /// With --version, install a release that was published without a SHA256SUMS file, so its
    /// download cannot be checked
    #[arg(long, requires = "version")]
    pub allow_unverified: bool,
}

#[derive(Parser, Debug)]
pub struct DicomConvertArgs {
    /// Input DICOM directory (searched recursively)
    pub dicom_dir: PathBuf,

    /// Output BIDS directory. Optional with --tui (then bids_output next to the DICOM directory)
    #[arg(required_unless_present = "tui")]
    pub output_dir: Option<PathBuf>,

    /// Check and change the classification in the TUI first: its Source, Series and Subjects &
    /// output tabs. Convert and exit (F5) converts, then offers to open the dataset in the QSMxT
    /// TUI; q quits without converting. Exits with status 0 once converted, 3 when quit
    #[arg(long, conflicts_with_all = ["dry_run", "json"])]
    pub tui: bool,

    /// Print the auto-detected series classification and exit without converting
    #[arg(long)]
    pub dry_run: bool,

    /// With --dry-run: print the classification as one JSON object (each series' type, echoes,
    /// echo times, field strength and BIDS name, and the scan's warnings), for scripts and front
    /// ends
    #[arg(long, requires = "dry_run")]
    pub json: bool,

    /// Keep the study's DICOM UIDs (Study, Series and Frame of Reference) and dates in the
    /// sidecars, so `qsmxt run --export-dicom` files its series into the original study. Patient
    /// identity is still removed, but the UIDs link the dataset to the original study: don't
    /// share such a dataset outside your site
    #[arg(long)]
    pub keep_dicom_uids: bool,

    /// A patient's BIDS subject label, as PATIENT=LABEL (repeatable): PATIENT is the patient ID
    /// the classification shows (sub-PATIENT), LABEL letters and digits. If omitted for a
    /// patient, its patient ID is its label
    #[arg(long = "subject", value_name = "PATIENT=LABEL")]
    pub subjects: Vec<String>,

    /// Subject labels from a file: one patient ID and its label per line, separated by a tab or
    /// a comma (a header line starting `patient` is skipped). If omitted, each patient's ID is
    /// its label (and --subject still applies, after the file)
    #[arg(long, value_name = "FILE")]
    pub subject_map: Option<PathBuf>,

    /// Read every file again instead of reusing what an earlier scan found in files that have
    /// not changed since (kept in the user's cache folder, under qsmxt/dicom-scan). Setting
    /// QSMXT_NO_SCAN_CACHE does the same for every scan
    #[arg(long)]
    pub no_scan_cache: bool,
}

/// `qsmxt nifti-convert`: guesses where each image goes, from sidecars, names, folders, headers
/// and values, and writes the dataset once nothing is missing. Check the guess with `--dry-run`;
/// fill in what is missing with `--echo-times` and `--field-strength`, or edit the
/// `--dry-run --json` mapping and give it back with `--mapping`.
#[derive(Parser, Debug)]
pub struct NiftiConvertArgs {
    /// NIfTI images or folders of them (searched recursively), then the BIDS directory to write.
    /// With --mapping, only the BIDS directory. With --tui and a single path, that path is the
    /// input and the BIDS directory is bids_output next to it
    #[arg(required = true, num_args = 1.., value_name = "INPUTS... BIDS_DIR")]
    pub paths: Vec<PathBuf>,

    /// Check and change the mapping in the TUI first: its Source, Images and Subjects & output
    /// tabs. Convert and exit (F5) writes the dataset, then offers to open it in the QSMxT TUI;
    /// q quits without converting. Exits with status 0 once converted, 3 when quit
    #[arg(long, conflicts_with_all = ["dry_run", "json", "mapping", "echo_times", "field_strength", "b0_direction"])]
    pub tui: bool,

    /// Print where each image would go, and what is missing, without writing anything
    #[arg(long)]
    pub dry_run: bool,

    /// With --dry-run: print the mapping as one JSON object (each image's role, BIDS entities,
    /// target, echo time, and where each came from; the field strength and B0 direction; what is
    /// missing or ambiguous). Edited, it is what --mapping reads
    #[arg(long, requires = "dry_run")]
    pub json: bool,

    /// Write this mapping instead of guessing one: the JSON --dry-run --json prints, or a TSV with
    /// a header row (path, role, sub, ses, acq, run, echo, echo_time_ms, field_strength_t, b0_dir)
    #[arg(long)]
    pub mapping: Option<PathBuf>,

    /// Echo times in seconds, by echo number (comma-separated), for every image. If omitted, each
    /// image's sidecar gives its echo time
    #[arg(long, value_delimiter = ',')]
    pub echo_times: Vec<f64>,

    /// Field strength (T). If omitted, each image's sidecar gives it
    #[arg(long)]
    pub field_strength: Option<f64>,

    /// B0 direction in the images' voxel axes (3 values). If omitted (and no sidecar has B0_dir),
    /// QSMxT takes it from each image's orientation
    #[arg(long, num_args = 3, allow_negative_numbers = true)]
    pub b0_direction: Option<Vec<f64>>,
}

mod bgremove;
mod enums;
mod fieldmap;
mod invert;
mod mask;
mod multi_orient;
mod parsers;
mod pipeline;
mod pipelines;
mod variants;
mod separate;
mod standalone;
mod unwrap;

pub use bgremove::*;
pub use enums::*;
pub use fieldmap::*;
pub use invert::*;
pub use mask::*;
pub use multi_orient::*;
pub use parsers::*;
pub use pipeline::*;
pub use pipelines::*;
pub use variants::*;
pub use separate::*;
pub use standalone::*;
pub use unwrap::*;

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from([&["qsmxt"][..], args].concat())
            .unwrap_or_else(|e| panic!("{args:?} did not parse:\n{e}"))
    }

    #[test]
    fn combine_mcpc3ds_takes_prelude_settings_for_the_hip_unwrap() {
        let cli = parse(&["combine", "mcpc3ds", "--phase", "p.nii", "--magnitude", "m.nii", "-o", "o",
            "--hip-unwrapping", "prelude", "--prelude-labelling", "volume", "--prelude-partitions", "6"]);
        let Command::Combine { command: CombineCommand::Mcpc3ds(a) } = cli.command
            else { panic!("expected combine mcpc3ds") };
        assert!(matches!(a.hip_unwrapping, UnwrapAlgorithmArg::Prelude));
        let mut c = qsmxt_engine::PipelineConfig::default();
        qsmxt_io::settings::apply(&mut c, &a.settings.0).unwrap();
        assert_eq!(qsm_core::unwrap::PreludeParams::from(&c.field_mapping.prelude), qsm_core::unwrap::PreludeParams {
            num_phase_partitions: 6,
            labelling: qsm_core::unwrap::PreludeLabelling::Volume,
            ..Default::default()
        });
    }

    /// The defaults the V-SHARP radius step and χ-sep iLSQR's QSM help states are qsm-core's.
    #[test]
    fn stated_reference_defaults_are_qsm_cores() {
        use clap::CommandFactory;
        let cli = Cli::command();
        let help = |path: &[&str], flag: &str| {
            let cmd = path.iter().fold(&cli, |c, name| c.find_subcommand(name).unwrap());
            let arg = cmd.get_arguments().find(|a| a.get_long() == Some(flag)).unwrap_or_else(|| panic!("no --{flag}"));
            arg.get_help().unwrap().to_string()
        };
        let v = qsm_core::bgremove::VsharpParams::default();
        let q = qsm_core::separation::ChiSepIlsqrParams::default().qsm_ilsqr;
        for (path, flag, default) in [
            (&["run"][..], "vsharp-radius-step", v.radius_step.to_string()),
            // The standalone commands show the run's flag help (cli_settings::SettingsOf).
            (&["bgremove", "vsharp"][..], "vsharp-radius-step", v.radius_step.to_string()),
            (&["run"][..], "chi-sep-ilsqr-qsm-max-iter", q.max_iter.to_string()),
            (&["run"][..], "chi-sep-ilsqr-qsm-pad-mm", q.pad_mm.to_string()),
        ] {
            let h = help(path, flag);
            assert!(h.contains(&format!("(default: {default})")) || h.contains(&format!("(default: {default};")), "--{flag}: {h}");
        }
    }

    /// The standalone subcommands take the boundary rim, NDI's weight normaliser and WH-QSM's
    /// flat-in-mask weight by the run flags' names.
    #[test]
    fn standalone_rim_and_weight_options() {
        for (alg, name) in [("harperella", "sti"), ("iharperella", "whole")] {
            let cli = parse(&["bgremove", alg, "f.nii", "-m", "m.nii", "-o", "o.nii", "--rim", name]);
            let got = match cli.command {
                Command::Bgremove { command: BgremoveCommand::Harperella(a) } => a.settings.values("harperella-rim").map(|v| v.join(" ")),
                Command::Bgremove { command: BgremoveCommand::Iharperella(a) } => a.settings.values("iharperella-rim").map(|v| v.join(" ")),
                _ => panic!("expected bgremove {alg}"),
            };
            assert_eq!(got.as_deref(), Some(name));
        }
        let cli = parse(&["invert", "ndi", "f.nii", "-m", "m.nii", "-o", "o.nii", "--magnitude", "mag.nii",
            "--field-strength", "3", "--echo-times", "0.02", "--weight-norm", "mask-p999"]);
        let Command::Invert { command: InvertCommand::Ndi(a) } = cli.command else { panic!("expected invert ndi") };
        assert_eq!(a.settings.values("ndi-weight-norm"), Some(vec!["mask-p999"]));
        let cli = parse(&["invert", "whqsm", "f.nii", "-m", "m.nii", "-o", "o.nii", "--field-strength", "3", "--echo-times", "0.02",
            "--weight", "flat-in-mask"]);
        let Command::Invert { command: InvertCommand::Whqsm(a) } = cli.command else { panic!("expected invert whqsm") };
        assert_eq!(a.settings.values("whqsm-weight"), Some(vec!["flat-in-mask"]));
        assert!(Cli::try_parse_from(["qsmxt", "bgremove", "harperella", "f.nii", "-m", "m.nii", "-o", "o.nii",
            "--rim", "edge"]).is_err());
    }

    /// Oblique slabs give B0 directions with negative components, written as `-0.05`. Clap
    /// reads a leading `-` as a flag unless the argument allows negative numbers, so every
    /// `--b0-direction` must, in every position of the triple.
    const DIRECTIONS: [[&str; 3]; 3] = [
        ["-0.05", "0.09", "0.99"],
        ["0.05", "-0.09", "0.99"],
        ["0.05", "0.09", "-0.99"],
    ];

    fn expected(d: &[&str; 3]) -> Vec<f64> {
        d.iter().map(|v| v.parse().unwrap()).collect()
    }

    #[test]
    fn bgremove_vsharp_accepts_negative_b0_direction() {
        for d in DIRECTIONS {
            let cli = parse(&[&["bgremove", "vsharp", "f.nii", "-m", "m.nii", "-o", "o.nii",
                "--b0-direction"][..], &d].concat());
            let Command::Bgremove { command: BgremoveCommand::Vsharp(a) } = cli.command
                else { panic!("expected bgremove vsharp") };
            assert_eq!(a.common.b0_direction, expected(&d));
        }
    }

    #[test]
    fn invert_accepts_negative_b0_direction() {
        for d in DIRECTIONS {
            let cli = parse(&[&["invert", "tkd", "f.nii", "-m", "m.nii", "-o", "o.nii",
                "--b0-direction"][..], &d].concat());
            let Command::Invert { command: InvertCommand::Tkd(a) } = cli.command
                else { panic!("expected invert tkd") };
            assert_eq!(a.common.b0_direction, expected(&d));
        }
        // A negative B0 component followed by another flag still ends the triple there.
        let cli = parse(&["invert", "rts", "f.nii", "-m", "m.nii", "-o", "o.nii",
            "--b0-direction", "-0.05", "-0.09", "0.99", "--tol", "1e-3"]);
        let Command::Invert { command: InvertCommand::Rts(a) } = cli.command
            else { panic!("expected invert rts") };
        assert_eq!(a.common.b0_direction, vec![-0.05, -0.09, 0.99]);
        assert_eq!(a.settings.values("rts-tol"), Some(vec!["1e-3"]));
    }

    #[test]
    fn cosmos_accepts_repeated_negative_b0_directions() {
        let cli = parse(&["invert", "cosmos", "-i", "a.nii", "-i", "b.nii", "-m", "m.nii",
            "-o", "o.nii", "--b0-direction", "-0.05", "0.09", "0.99",
            "--b0-direction", "0.05", "-0.09", "-0.99"]);
        let Command::Invert { command: InvertCommand::Cosmos(a) } = cli.command
            else { panic!("expected invert cosmos") };
        assert_eq!(a.common.b0_direction, vec![-0.05, 0.09, 0.99, 0.05, -0.09, -0.99]);
    }

    #[test]
    fn separate_and_qsmart_accept_negative_b0_direction() {
        let cli = parse(&["separate", "r2star-qsm", "--qsm", "q.nii", "-m", "m.nii", "-o", "out",
            "--r2star", "r.nii", "--field-strength", "3", "--b0-direction", "0.05", "-0.09", "0.99"]);
        let Command::Separate { command: SeparateCommand::R2starQsm(a) } = cli.command
            else { panic!("expected separate r2star-qsm") };
        assert_eq!(a.common.b0_direction, vec![0.05, -0.09, 0.99]);

        let cli = parse(&["qsmart", "f.nii", "-m", "m.nii", "-o", "o.nii", "--field-strength", "3",
            "--echo-time", "0.02", "--b0-direction", "0.05", "0.09", "-0.99"]);
        let Command::Qsmart(a) = cli.command else { panic!("expected qsmart") };
        assert_eq!(a.b0_direction, vec![0.05, 0.09, -0.99]);
    }

    /// A negative threshold parses (so the run can say what to use instead) and is refused when
    /// applied; `--axial-resampling` is what turns resampling on.
    #[test]
    fn a_negative_obliquity_threshold_points_to_axial_resampling() {
        let cli = parse(&["run", "bids", "--obliquity-threshold", "-1"]);
        let Command::Run(run) = cli.command else { panic!("expected run") };
        let mut c = qsmxt_engine::PipelineConfig::default();
        let err = crate::cli_settings::apply_normalised(&mut c, &run.pipeline).unwrap_err().to_string();
        assert!(err.contains("--axial-resampling"), "{err}");
        let cli = parse(&["run", "bids", "--axial-resampling", "--obliquity-threshold", "5"]);
        let Command::Run(run) = cli.command else { panic!("expected run") };
        crate::cli_settings::apply_normalised(&mut c, &run.pipeline).unwrap();
        assert!(c.pipeline.axial_resampling);
        assert_eq!(c.pipeline.obliquity_threshold, 5.0);
    }

    /// The χ-separation methods that use the field strength (D_r, CF, the signal model) need
    /// `--field-strength`: without it the error names the flag instead of assuming 3 T.
    #[test]
    fn separate_methods_that_use_the_field_strength_require_it() {
        let cases: [(&str, &[&str]); 5] = [
            ("r2star-qsm", &["--r2star", "r.nii"]),
            ("decompose", &["--magnitude", "mag.nii", "--qsm-per-echo", "q.nii", "--echo-times", "0.01"]),
            ("chi-sep-ilsqr", &["--local-field", "f.nii", "--r2prime", "r.nii"]),
            ("chi-sep-medi", &["--local-field", "f.nii", "--r2prime", "r.nii", "--magnitude", "mag.nii",
                "--echo-times", "0.01"]),
            ("hc-chisep", &["--r2prime", "r.nii", "--magnitude", "mag.nii", "--echo-times", "0.01"]),
        ];
        for (alg, inputs) in cases {
            let args = [&["qsmxt", "separate", alg, "--qsm", "q.nii", "-m", "m.nii", "-o", "out"][..], inputs].concat();
            let err = Cli::try_parse_from(&args).unwrap_err().to_string();
            assert!(err.contains("--field-strength"), "{alg}: {err}");
            let cli = Cli::try_parse_from([&args[..], &["--field-strength", "7"]].concat()).unwrap();
            let Command::Separate { command } = cli.command else { panic!("expected separate {alg}") };
            let common = match command {
                SeparateCommand::R2starQsm(a) => a.common,
                SeparateCommand::Decompose(a) => a.common,
                SeparateCommand::ChiSepIlsqr(a) => a.common,
                SeparateCommand::ChiSepMedi(a) => a.common,
                SeparateCommand::HcChisep(a) => a.common,
                _ => panic!("expected separate {alg}"),
            };
            assert_eq!(common.field_strength, Some(7.0), "{alg}");
        }
    }

    /// SUSEP-Net does not use the field strength: it parses without it, still accepts it, and does
    /// not list it in its help. WaveSep scales its 3 T relaxivities by B0/3, so it needs it.
    #[test]
    fn susep_net_does_not_need_the_field_strength_and_wavesep_does() {
        let args = ["qsmxt", "separate", "susep-net", "--qsm", "q.nii", "-m", "m.nii", "-o", "out",
                    "--r2prime", "r.nii", "--local-field", "f.nii"];
        assert!(Cli::try_parse_from(args).is_ok());
        assert!(Cli::try_parse_from([&args[..], &["--field-strength", "7"]].concat()).is_ok());
        let help = Cli::try_parse_from(["qsmxt", "separate", "susep-net", "--help"]).unwrap_err().to_string();
        assert!(!help.contains("--field-strength"), "{help}");
        let wavesep = ["qsmxt", "separate", "wavesep", "--qsm", "q.nii", "-m", "m.nii", "-o", "out", "--r2prime", "r.nii"];
        let err = Cli::try_parse_from(wavesep).unwrap_err().to_string();
        assert!(err.contains("--field-strength"), "{err}");
        assert!(Cli::try_parse_from([&wavesep[..], &["--field-strength", "7"]].concat()).is_ok());
    }

    /// WaveSep's relaxivities under their names from before they were the 3 T values are refused,
    /// saying what to give; the 3 T names are taken.
    #[test]
    fn wavesep_refuses_its_old_relaxivity_names() {
        let base = ["qsmxt", "separate", "wavesep", "--qsm", "q.nii", "-m", "m.nii", "-o", "out", "--r2prime", "r.nii",
                    "--field-strength", "7"];
        let parsed = |extra: &[&str]| {
            let Command::Separate { command: SeparateCommand::Wavesep(a) } = Cli::try_parse_from([&base[..], extra].concat()).unwrap().command
                else { panic!("separate wavesep") };
            a.old_relaxivity_problem()
        };
        assert_eq!(parsed(&["--dr-pos", "319.7"]).as_deref(),
            Some("--dr-pos is now --wavesep-dr-pos-3t, the relaxivity at 3 T, which is scaled by B0/3: give the 3 T value"));
        assert!(parsed(&["--dr-neg", "319.7"]).is_some_and(|m| m.starts_with("--dr-neg is now --wavesep-dr-neg-3t")));
        assert_eq!(parsed(&["--wavesep-dr-pos-3t", "137", "--wavesep-dr-neg-3t", "137"]), None);
    }

    /// χ-sepnet uses the field strength only through R2PRIMEnet's 3 T check, so `--r2star`
    /// needs it and `--r2prime` does not.
    #[test]
    fn chi_sepnet_requires_the_field_strength_with_r2star() {
        let base = ["qsmxt", "separate", "chi-sepnet", "--local-field", "f.nii", "-m", "m.nii", "-o", "out"];
        let err = Cli::try_parse_from([&base[..], &["--r2star", "r.nii"]].concat()).unwrap_err().to_string();
        assert!(err.contains("--field-strength"), "{err}");
        let cli = Cli::try_parse_from([&base[..], &["--r2star", "r.nii", "--field-strength", "7"]].concat()).unwrap();
        let Command::Separate { command: SeparateCommand::ChiSepNet(a) } = cli.command else { panic!("expected chi-sepnet") };
        assert_eq!(a.field_strength, Some(7.0));
        let cli = Cli::try_parse_from([&base[..], &["--r2prime", "r.nii"]].concat()).unwrap();
        let Command::Separate { command: SeparateCommand::ChiSepNet(a) } = cli.command else { panic!("expected chi-sepnet") };
        assert_eq!(a.field_strength, None);
    }

    /// `invert lsqr` and `invert amp-pe` need the field strength, like every other command that
    /// uses it: without `--b0` the error names the flag instead of assuming 3 T.
    #[test]
    fn invert_lsqr_and_amp_pe_require_b0() {
        for alg in ["lsqr", "amp-pe"] {
            let args = ["qsmxt", "invert", alg, "f.nii", "-m", "m.nii", "-o", "o.nii", "--magnitude", "mag.nii"];
            let err = Cli::try_parse_from(args).unwrap_err().to_string();
            assert!(err.contains("--b0"), "{alg}: {err}");
            let cli = Cli::try_parse_from([&args[..], &["--b0", "7"]].concat()).unwrap();
            let b0 = match cli.command {
                Command::Invert { command: InvertCommand::Lsqr(a) } => a.b0,
                Command::Invert { command: InvertCommand::AmpPe(a) } => a.b0,
                _ => panic!("expected invert {alg}"),
            };
            assert_eq!(b0, 7.0);
        }
    }
}
