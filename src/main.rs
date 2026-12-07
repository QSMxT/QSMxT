mod cli;
mod cli_settings;
#[cfg(test)]
mod cli_config_tests;
#[cfg(test)]
mod cli_reference;
#[cfg(test)]
mod cli_snapshots;
#[cfg(test)]
#[path = "../tests/support/snapshot.rs"]
mod snapshot;
mod commands;
#[cfg(test)]
mod flag_default_tests;
#[cfg(test)]
mod standalone_flag_tests;
#[cfg(test)]
mod tui_cli_tests;


// The musl Linux release's allocator (see the mimalloc entry in Cargo.toml).
#[cfg(target_env = "musl")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use clap::Parser;
use cli::{Cli, Command};

fn main() {
    // The browser build: WASI has no working directory of its own, so the page passes its
    // terminal's in PWD, and relative paths resolve against it.
    #[cfg(target_os = "wasi")]
    if let Some(pwd) = std::env::var_os("PWD") {
        let _ = std::env::set_current_dir(pwd);
    }
    let cli = Cli::parse();

    // Run, aggregate and TUI init their own loggers (to write to log files).
    // All other commands use a simple stderr logger.
    let tui = matches!(&cli.command, Command::Pipelines { command } if command.opens_tui())
        || matches!(&cli.command, Command::DicomConvert(a) if a.tui)
        || matches!(&cli.command, Command::NiftiConvert(a) if a.tui);
    if !tui && !matches!(cli.command, Command::Run(_) | Command::Aggregate(_) | Command::Tui { .. }) {
        env_logger::Builder::new()
            .filter_level(log::LevelFilter::Info)
            .filter_module("tract_linalg", commands::run::TRACT_LINALG_LEVEL)
            .format_timestamp(None)
            .init();
    }

    let result = dispatch(cli.command);

    if let Err(e) = result {
        // A TUI task has no logger (it would write over the screen): its error is printed.
        if tui {
            eprintln!("Error: {e}");
        } else {
            log::error!("{}", e);
        }
        std::process::exit(1);
    }
}

/// Runs a command.
fn dispatch(command: Command) -> qsmxt_io::Result<()> {
    match command {
        Command::Run(args) => commands::run::execute(args),
        Command::Init(args) => commands::init::execute(args),
        Command::Pipelines { command } => commands::pipelines::execute(command),
        Command::Variants { command } => commands::variants::execute(command),
        Command::Sweep { command } => commands::sweep::execute(command),
        Command::Compare(args) => commands::compare::execute(args),
        Command::Validate(args) => commands::validate::execute(args),
        Command::DicomConvert(args) => commands::dicom::execute(args),
        Command::NiftiConvert(args) => commands::nifti_convert::execute(args),
        Command::Slurm(args) => commands::slurm::execute(args),
        Command::Aggregate(args) => commands::aggregate::execute(args),
        Command::Mask { command } => commands::mask::execute(command),
        Command::Combine { command } => commands::combine::execute(command),
        Command::Unwrap { command } => commands::unwrap::execute(command),
        Command::Fieldmap { command } => commands::fieldmap::execute(command),
        Command::Bgremove { command } => commands::bgremove::execute(command),
        Command::Invert { command } => commands::invert::execute(command),
        Command::Separate { command } => commands::separate::execute(command),
        Command::Qsmart(args) => commands::qsmart::execute(args),
        Command::Swi(args) => commands::swi::execute(args),
        Command::Segment(args) => commands::segment::execute(args),
        Command::R2star(args) => commands::r2star::execute(args),
        Command::T2star(args) => commands::t2star::execute(args),
        Command::R2(args) => commands::r2::execute(args),
        Command::R2prime(args) => commands::r2prime::execute(args),
        Command::Homogeneity(args) => commands::homogeneity::execute(args),
        Command::Resample(args) => commands::resample::execute(args),
        Command::QualityMap(args) => commands::quality_map::execute(args),
        Command::Example(args) => commands::example::execute(args),
        Command::Tui { bids_dir } => commands::tui::execute(bids_dir),
        Command::Update(args) => commands::update::execute(args),
        Command::News => commands::news::execute(),
        Command::Serve => commands::serve::execute(),
        #[cfg(not(target_os = "wasi"))]
        Command::Web(args) => commands::web::execute(args),
        }
}
