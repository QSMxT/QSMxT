use std::io::Write;
use std::sync::Mutex;

use log::{error, info, warn};

use qsmxt_io::bids::discovery;
use qsmxt_io::bids::derivatives::DerivativeOutputs;
use crate::cli::{AcceptArgs, DatasetArgs, DicomExportArgs, ExecArgs, LocalRunOptions, RunArgs};
use qsmxt_io::executor;
use qsmxt_engine::PipelineConfig;

mod report;
pub(crate) use report::run_memory;
use report::{exec_flags, print_dry_run, run_finished_event, run_plan_event, run_started_event, Plan};


/// Where log records go besides stderr.
pub(crate) enum LogSink {
    /// stderr only (a dry run: it must not create files in the dataset).
    Discard,
    /// Held until the log file is known: a `--no-dataset-steps` worker names its log after the
    /// runs it discovers, and `qsmxt aggregate` puts the workers' logs first.
    Buffer(Vec<String>),
    File(fs_err::File),
}

/// One sink for the process, swapped by each command that runs the pipeline. A global rather
/// than state captured by the logger, because `env_logger` can be installed only once.
static LOG_SINK: Mutex<LogSink> = Mutex::new(LogSink::Discard);

fn log_line(line: &str) {
    let mut sink = LOG_SINK.lock().unwrap_or_else(|e| e.into_inner());
    match &mut *sink {
        LogSink::Discard => {}
        LogSink::Buffer(lines) => lines.push(line.to_string()),
        LogSink::File(f) => {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Send the log to `file` from here on, writing whatever was buffered first.
pub(crate) fn attach_log_file(mut file: fs_err::File) -> std::io::Result<()> {
    let mut sink = LOG_SINK.lock().unwrap_or_else(|e| e.into_inner());
    if let LogSink::Buffer(lines) = &*sink {
        for line in lines {
            writeln!(file, "{line}")?;
        }
    }
    *sink = LogSink::File(file);
    Ok(())
}

/// What the deep-learning engine's kernel library may log: errors only. Off Linux it warns, once
/// per process, that it cannot read `/proc/cpuinfo`, which says nothing about the run (it detects
/// the CPU's features another way).
pub(crate) const TRACT_LINALG_LEVEL: log::LevelFilter = log::LevelFilter::Error;

/// Route `log` records to stderr (through the progress-bar multiplexer) and to `sink`
/// (`derivatives/qsmxt/qsmxt.log` for a real run).
pub(crate) fn init_logging(sink: LogSink, debug: bool) {
    *LOG_SINK.lock().unwrap_or_else(|e| e.into_inner()) = sink;
    let log_level = if debug { log::LevelFilter::Debug } else { log::LevelFilter::Info };
    env_logger::Builder::new()
        .filter_level(log_level)
        .filter_module("tract_linalg", TRACT_LINALG_LEVEL)
        .format_timestamp(None)
        .format(move |_buf, record| {
            use env_logger::fmt::style::{AnsiColor, Style};
            let level = record.level();
            let style = match level {
                log::Level::Error => Style::new().fg_color(Some(AnsiColor::Red.into())),
                log::Level::Warn  => Style::new().fg_color(Some(AnsiColor::Yellow.into())),
                log::Level::Info  => Style::new().fg_color(Some(AnsiColor::Green.into())),
                log::Level::Debug => Style::new().fg_color(Some(AnsiColor::Blue.into())),
                log::Level::Trace => Style::new().fg_color(Some(AnsiColor::Cyan.into())),
            };
            // Above the progress bars, ended by a real newline (`print_log_line`).
            let line = format!("[{style}{level:5}{style:#} {}] {}",
                record.target(), record.args());
            // When stderr is not a terminal (a SLURM job, a CI log, any redirect) the line is
            // written without colour.
            if cfg!(test) {
                // The logger is process-global, so once a test has run the pipeline every later
                // test's warnings would reach the test output (tens of thousands of lines from the
                // TUI parity test alone). Tests keep only the log sink.
            } else if qsmxt_io::pipeline::runner::MULTI_PROGRESS.is_hidden() {
                let _ = writeln!(std::io::stderr(), "[{level:5} {}] {}",
                                 record.target(), record.args());
            } else {
                qsmxt_io::pipeline::runner::print_log_line(&line);
            }
            // Warnings and errors are also events (`qsmxt run --events`).
            if level <= log::Level::Warn {
                qsmxt_io::events::log(level, record.args().to_string(), record.target());
            }
            // Plain text to the log file
            log_line(&format!("[{level:5} {}] {}", record.target(), record.args()));
            Ok(())
        })
        .try_init()
        .ok();
}

/// The configuration a pipeline command runs with: the file, then the command-line overrides,
/// then every check that can be made before a run starts. Shared by `qsmxt run`, `qsmxt slurm`
/// and `qsmxt aggregate`, so the three cannot disagree about what a set of flags means.
///
/// A `--pipeline` naming a saved pipeline (by name, from the dataset's `code/qsmxt/pipelines/` or
/// the user's library, or by file) gives the whole configuration in place of `--config`
/// ([`qsmxt_io::library::run_base`]).
pub(crate) fn build_config(
    config_file: Option<&std::path::Path>, bids_dir: Option<&std::path::Path>,
    settings: &crate::cli_settings::SettingsArgs,
) -> qsmxt_io::Result<PipelineConfig> {
    let (config, settings, _) = qsmxt_io::library::run_base(config_file, bids_dir, settings)?;
    let block = settings.given.iter().find(|g| g.flag.long == "pipeline").and_then(|g| g.values.first())
        .and_then(|id| qsmxt_engine::compose::Block::from_id(id));
    match bids_dir {
        Some(base) => qsmxt_io::settings::build_config_in(config, &settings, base, block.is_some()),
        None => crate::cli_settings::build_config(config, &settings),
    }
}

/// The log of a `--no-dataset-steps` worker: `logs/<run>.log`, named after the run it processed
/// (`<first run>_and_<n>_more.log` when it was given several). `qsmxt aggregate` gathers these
/// into `qsmxt.log`.
pub(crate) fn worker_log_path(derivatives_dir: &std::path::Path, runs: &[discovery::QsmRun]) -> std::path::PathBuf {
    let name = match runs {
        [] => "qsmxt".to_string(),
        [one] => one.key.to_string(),
        [first, rest @ ..] => format!("{}_and_{}_more", first.key, rest.len()),
    };
    derivatives_dir.join("logs").join(format!("{name}.log"))
}

pub(crate) use qsmxt_io::dataset::{
    clean_run, dataset_graph, write_dataset_files, write_dataset_summary, write_group_figures,
    write_reference_summary,
};
#[cfg(test)]
pub(crate) use qsmxt_io::dataset::current_run_records;

/// What `qsmxt run` and `qsmxt slurm` start from: the configuration (the file, the flags and any
/// recommendations accepted), the runs, and the checks a run makes before it starts. Shared, so
/// a job runs what `qsmxt run` would.
pub(crate) struct Prepared {
    pub config: PipelineConfig,
    /// The configuration before any recommendation was accepted (what `--dry` lists against).
    pub as_configured: PipelineConfig,
    pub runs: Vec<discovery::QsmRun>,
    pub which: qsmxt_engine::recommendations::Accept,
    pub accepted: super::recommend::Accepted,
}

/// [`Prepared`] for these options: the configuration built ([`build_config`]), the runs
/// discovered, the recommendations asked for accepted, and every check that can be made before a
/// run starts: each requested output each run can produce, the DICOM selection, and (with
/// `check_groups`) the orientation groups.
pub(crate) fn prepare(
    dataset: &DatasetArgs, pipeline: &crate::cli_settings::SettingsArgs, accept: &AcceptArgs,
    dicom_outputs: Option<&[String]>, check_groups: bool,
) -> qsmxt_io::Result<Prepared> {
    let AcceptArgs { accept_recommendations, accept_reference_settings } = *accept;
    let mut config = build_config(dataset.config.as_deref(), Some(&dataset.bids_dir), pipeline)?;
    let filter = dataset.discovery_filter();
    let runs = discovery::discover_runs(&dataset.bids_dir, &filter)?;
    if runs.is_empty() {
        return Err(discovery::no_runs(&dataset.bids_dir, &filter));
    }
    // What the chosen methods' rules recommend is only ever applied when asked, before the
    // checks (a required one would otherwise refuse the run).
    let as_configured = config.clone();
    let which = super::recommend::which(accept_recommendations, accept_reference_settings);
    let accepted = if which.any() {
        super::recommend::accept(&mut config, &runs, which)
    } else {
        super::recommend::Accepted::default()
    };
    // Every requested output every run can produce, before any run starts (#193, #273).
    qsmxt_io::pipeline::requirements::check_runs(&runs, &config)?;
    // A DICOM SEG is drawn on another exported series: refuse a selection that leaves it none.
    qsmxt_io::dicom::export::check_outputs(dicom_outputs, &config).map_err(qsmxt_io::error::QsmxtError::Config)?;
    // The orientation groups resolve now, not after hours of per-run pipelines: a reference that
    // matches no member would otherwise only surface at the fan-in.
    if check_groups {
        orientation_groups(&runs, &config).map_err(qsmxt_io::error::QsmxtError::Config)?;
    }
    Ok(Prepared { config, as_configured, runs, which, accepted })
}

pub fn execute(args: RunArgs) -> qsmxt_io::Result<()> {
    // Every option is taken apart here, so one that nothing reads is a warning (an unused
    // variable), which CI's clippy refuses: no flag is parsed and silently ignored.
    let RunArgs { dataset, variant, sweep, dicom, dry, accept, exec, local, no_dataset_steps, until, pipeline, events, run_id } = args;
    // Absolute, so the paths the run records hold from any working directory.
    let dataset = dataset.absolute();
    let ExecArgs { force, debug, clean_intermediates } = exec;
    let LocalRunOptions { n_procs, mem_limit_gb, no_mem_limit } = local;
    let DicomExportArgs { source_dicom, dicom_outputs } = dicom;

    // Resolve output: <dir>/derivatives/qsmxt/, or a variant's folder. Both come from args alone,
    // so this can happen before anything else — which it must, because the logger writes there.
    let replace = variant.replace;
    // (Refused, nothing is written: the log goes to stderr only.)
    let resolved = super::variants::resolve(&variant, &pipeline, &dataset.bids_dir)
        .and_then(|v| output_folder(&v, &sweep, dataset.base_dir()).map(|d| (v, d)));
    let (variant, derivatives_dir) = resolved.inspect_err(|_| init_logging(LogSink::Discard, debug))?;

    // The logger goes up before the config is built, because building it is the step that
    // validates the CLI: every "ignoring invalid ..." warning applying the flags emits was
    // being written to a logger that did not exist yet, and silently dropped. A dry run gets
    // stderr only — it must not create directories in the dataset, and its whole purpose is to
    // show what a real run would do, warnings included. A worker (`--no-dataset-steps`) holds its
    // lines until it knows which runs it has, which name its log.
    // A missing input directory is refused before anything is created: the default output
    // directory is inside it.
    discovery::require_bids_dir(&dataset.bids_dir).inspect_err(|_| init_logging(LogSink::Discard, debug))?;
    start_log(dry, no_dataset_steps, &derivatives_dir, debug)?;

    // The events start with the log: a run refused before it starts still says so (a dry run's
    // too: a front end planning a run learns why it would be refused).
    start_events(events.as_deref(), run_id.as_deref(), dry)?;

    if no_dataset_steps && clean_intermediates {
        return Err(qsmxt_io::error::QsmxtError::Config(
            "--clean-intermediates runs after the dataset-level steps, which --no-dataset-steps \
             skips (a multi-orientation group still needs its members' intermediates); pass it to \
             `qsmxt aggregate` instead".to_string(),
        ));
    }

    // A worker sees only its share of the runs, so its partial orientation groups prove nothing;
    // the aggregation step checks the whole.
    let Prepared { config, as_configured, runs, which, accepted } =
        match prepare(&dataset, &pipeline, &accept, dicom_outputs.as_deref(), !no_dataset_steps && !dry) {
            Ok(p) => p,
            Err(e) => {
                run_finished_event(&Err(e.to_string()), &derivatives_dir, &[], variant.as_ref(), None);
                return Err(e);
            }
        };
    // A variant's name keeps its results: other settings under it are refused before anything
    // is computed (a dry run checks, and writes nothing).
    check_variant(variant.as_ref(), dataset.base_dir(), &config, replace, dry, &derivatives_dir, (&runs, sweep.any()))?;

    // Count unique subjects
    let mut subjects: Vec<&str> = runs.iter().map(|r| r.key.subject.as_str()).collect();
    subjects.sort();
    subjects.dedup();

    info!(
        "Discovered {} run(s) across {} subject(s)",
        runs.len(),
        subjects.len()
    );

    let (n_procs, mem_limit_bytes, mem_limit_source) = execution_parameters(n_procs, mem_limit_gb, no_mem_limit);

    // A sweep: every variant checked before the first runs, then run one after another, each
    // finding the steps it shares with the variants before it in the shared step store.
    let planned = if sweep.any() {
        Some(super::sweep::plan(&sweep, &dataset, &pipeline, &config, &runs)?)
    } else {
        None
    };

    if dry {
        // With --events, the plan as data too: what a front end needs to run each run as a
        // process of its own and aggregate them (as `qsmxt slurm` does), and how much memory each
        // run is estimated to take.
        if events.is_some() {
            let plan = Plan { dataset: &dataset, derivatives_dir: &derivatives_dir, runs: &runs, config: &config, mem_limit_bytes, n_procs, variant: variant.as_ref() };
            run_plan_event(&plan, &exec_flags(force, debug, clean_intermediates), source_dicom.as_deref(), dicom_outputs.as_deref(), &accept)?;
        }
        print_dry_run(&config, &runs, n_procs, mem_limit_bytes, &mem_limit_source);
        match &planned {
            Some(p) => super::sweep::print_dry(dataset.base_dir(), p, &runs, n_procs),
            None => print_planned(&derivatives_dir, &config, &runs),
        }
        super::recommend::print_dry(&as_configured, &runs, which);
        return Ok(());
    }
    super::recommend::log_found(&config, &runs);

    // Execute
    let exec_config = executor::local::ExecutionConfig {
        n_procs,
        mem_limit_bytes,
        mem_limit_source,
        force,
        source_dicom,
        dicom_outputs,
        applied: accepted.per_run.clone(),
        until,
    };

    if let Some(planned) = planned {
        let worker = Worker { bids_dir: &dataset.bids_dir, no_dataset_steps, force, clean_intermediates, variant: None };
        return super::sweep::run(&worker, dataset.base_dir(), &planned, sweep.replace_variants, &runs, subjects.len(), &exec_config, which);
    }
    run_started_event(&dataset.bids_dir, &derivatives_dir, &runs, &subjects, &config, n_procs, variant.as_ref());
    let worker = Worker {
        bids_dir: &dataset.bids_dir, no_dataset_steps, force, clean_intermediates,
        variant: variant.as_ref().map(|v| (dataset.base_dir(), v)),
    };
    let result = run_pipelines(&worker, &derivatives_dir, &config, &runs, subjects.len(), exec_config, &accepted);
    let keys: Vec<String> = runs.iter().map(|r| r.key.to_string()).collect();
    run_finished_event(&result.as_ref().map(|_| ()).map_err(|e| e.to_string()), &derivatives_dir, &keys, variant.as_ref(), None);
    result
}

/// A variant's name keeps its results: other settings under it are refused before anything is
/// computed (a dry run checks, and writes nothing; a real one claims the name).
fn check_variant(
    variant: Option<&qsmxt_io::variants::Variant>, base: &std::path::Path, config: &PipelineConfig, replace: bool, dry: bool,
    derivatives_dir: &std::path::Path, (runs, sweep): (&[discovery::QsmRun], bool),
) -> qsmxt_io::Result<()> {
    // Results sets live in the variants' container: a set that builds on them is one too (one
    // that computes every need itself builds on nothing).
    let builds_on = qsmxt_engine::compose::Need::ALL.iter().any(|n| qsmxt_engine::compose::sourced(config, *n));
    if builds_on && variant.is_none() && !sweep {
        let e = qsmxt_io::error::QsmxtError::Config(
            "--from takes outputs from other results sets, so this run must be one too: give it a name with --variant".into());
        run_finished_event(&Err(e.to_string()), derivatives_dir, &[], None, None);
        return Err(e);
    }
    let Some(v) = variant else { return Ok(()) };
    let checked = if dry {
        qsmxt_io::variants::check(base, v, config, replace)
    } else {
        qsmxt_io::variants::claim(base, v, config, replace).map(|_| ())
    };
    if let Err(e) = checked {
        run_finished_event(&Err(e.to_string()), derivatives_dir, &[], variant, qsmxt_io::variants::refusal(base, v, config));
        return Err(e);
    }
    if !dry {
        info!("Variant '{}': results in {}", v.name, derivatives_dir.display());
        // The results sets it builds on, as they are now (what staleness compares).
        qsmxt_io::variants::set_sources(base, v, qsmxt_io::sources::records(runs, config))?;
    }
    Ok(())
}

/// Start the events (`--events`, the page) under the invocation's id, and, for a run that
/// computes, its results folders' status files ([`qsmxt_io::status`]).
fn start_events(file: Option<&std::path::Path>, run_id: Option<&str>, dry: bool) -> qsmxt_io::Result<()> {
    let run_id = qsmxt_io::events::make_run_id(run_id);
    qsmxt_io::events::start(file, run_id.clone())?;
    if !dry {
        qsmxt_io::status::start(&run_id);
    }
    Ok(())
}

/// Start the log: stderr only for a dry run, held for a worker until it knows its runs, and
/// `qsmxt.log` in `dir` otherwise.
fn start_log(dry: bool, no_dataset_steps: bool, dir: &std::path::Path, debug: bool) -> qsmxt_io::Result<()> {
    if dry {
        init_logging(LogSink::Discard, debug);
        return Ok(());
    }
    fs_err::create_dir_all(dir)?;
    if no_dataset_steps {
        init_logging(LogSink::Buffer(Vec::new()), debug);
    } else {
        init_logging(LogSink::File(fs_err::File::create(dir.join("qsmxt.log"))?), debug);
    }
    Ok(())
}

/// Where a run writes (and logs): `derivatives/qsmxt/`, a named variant's folder, or a sweep's own
/// folder (each of its variants then writes its own).
fn output_folder(
    variant: &Option<qsmxt_io::variants::Variant>, sweep: &crate::cli::SweepArgs, base: &std::path::Path,
) -> qsmxt_io::Result<std::path::PathBuf> {
    if sweep.any() {
        return Ok(qsmxt_io::variants::sweep_dir(base, &super::sweep::sweep_name(sweep)?));
    }
    Ok(match variant {
        Some(v) => v.dir(base),
        None => base.join("derivatives").join("qsmxt"),
    })
}

/// What [`run_pipelines`] needs of the command line: whether this is a worker, and how the
/// dataset-level steps run.
pub(crate) struct Worker<'a> {
    pub bids_dir: &'a std::path::Path,
    pub no_dataset_steps: bool,
    pub force: bool,
    pub clean_intermediates: bool,
    /// The named variant written, and the folder its container is under.
    pub variant: Option<(&'a std::path::Path, &'a qsmxt_io::variants::Variant)>,
}

/// The threads a run computes on without `--n-procs`: the machine's. A WebAssembly build cannot
/// see the machine (WASI reports one processor), so there its host's `RAYON_NUM_THREADS` (the
/// browser page sets it to the threads it gives QSMxT) says how many.
fn default_threads() -> usize {
    #[cfg(target_arch = "wasm32")]
    if let Some(n) = std::env::var("RAYON_NUM_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&n| n > 0) {
        return n;
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}

/// The execution parameters: how many runs at once, and the memory they share (with what
/// limited it, for the "Memory: … available" line).
fn execution_parameters(n_procs: Option<usize>, mem_limit_gb: Option<f64>, no_mem_limit: bool) -> (usize, Option<u64>, String) {
    let n_procs = n_procs.unwrap_or_else(default_threads);

    // What limited it goes into the "Memory: … available" line.
    let (mem_limit_bytes, mem_limit_source) = if no_mem_limit {
        (None, String::new())
    } else if let Some(gb) = mem_limit_gb {
        (Some((gb * 1024.0 * 1024.0 * 1024.0) as u64), " (--mem-limit-gb)".to_string())
    } else {
        // Auto-detect: what the system, or a Slurm job's or container's limit, leaves; 1 GB
        // reserved for the OS.
        let available = qsmxt_io::pipeline::memory::available_memory();
        let reserved = 1024 * 1024 * 1024; // 1 GB
        (Some(available.bytes.saturating_sub(reserved)), available.describe())
    };

    (n_procs, mem_limit_bytes, mem_limit_source)
}

/// Process every run, then the dataset-level steps (unless this is a worker), and report.
fn run_pipelines(
    args: &Worker, derivatives_dir: &std::path::Path, config: &PipelineConfig,
    runs: &[discovery::QsmRun], n_subjects: usize, exec_config: executor::local::ExecutionConfig,
    accepted: &super::recommend::Accepted,
) -> qsmxt_io::Result<()> {
    if args.no_dataset_steps {
        let path = worker_log_path(derivatives_dir, runs);
        if let Some(parent) = path.parent() {
            fs_err::create_dir_all(parent)?;
        }
        attach_log_file(fs_err::File::create(&path)?)?;
    }

    // Log version info
    info!("qsmxt {}", crate::commands::update::describe_version());
    info!("QSM.rs {}", env!("QSM_CORE_DESCRIBE"));
    info!(
        "Processing {} run(s) across {} subject(s)",
        runs.len(),
        n_subjects
    );

    let output = DerivativeOutputs::new(derivatives_dir);

    if args.no_dataset_steps && !derivatives_dir.join("methods.md").exists() {
        // A worker's: the dataset's methods and graph as planned, until the first worker's runs
        // finish (`qsmxt aggregate` writes the final ones).
        qsmxt_io::dataset::write_planned(derivatives_dir, config, runs)?;
    }
    if !args.no_dataset_steps {
        write_dataset_files(derivatives_dir, args.bids_dir, config, runs)?;
        if let Some((_, v)) = args.variant {
            qsmxt_io::variants::describe(derivatives_dir, v, config)?;
        }
    }

    let results = executor::local::execute_local(runs, config, &output, &exec_config);
    let run_failures: Vec<String> = runs.iter().zip(&results)
        .filter_map(|(run, r)| r.as_ref().err().map(|e| format!("{}: {e}", run.key))).collect();

    if args.no_dataset_steps {
        info!("Dataset-level steps skipped (--no-dataset-steps): run `qsmxt aggregate` once every run is done");
        super::recommend::log_summary(config, runs, accepted);
        return finish(&run_failures, &[], derivatives_dir);
    }

    let completed: Vec<bool> = results.iter().map(|r| r.is_ok()).collect();
    let group_failures = run_dataset_steps(&DatasetSteps {
        derivatives_dir,
        runs,
        completed: &completed,
        config,
        force: args.force,
        clean_intermediates: args.clean_intermediates,
        command_line: &std::env::args().collect::<Vec<_>>().join(" "),
    });
    if let Some((base, v)) = args.variant {
        let ok = completed.iter().filter(|&&c| c).count();
        qsmxt_io::variants::finish(base, v, ok, completed.len() - ok)?;
    }
    super::recommend::log_summary(config, runs, accepted);
    finish(&run_failures, &group_failures, derivatives_dir)
}

/// What the dataset-level steps work from.
pub(crate) struct DatasetSteps<'a> {
    pub derivatives_dir: &'a std::path::Path,
    /// Every run of the dataset (as discovered), in discovery order.
    pub runs: &'a [discovery::QsmRun],
    /// Whether each of `runs` completed its per-run pipeline.
    pub completed: &'a [bool],
    pub config: &'a PipelineConfig,
    /// Recompute the multi-orientation groups rather than reuse them.
    pub force: bool,
    pub clean_intermediates: bool,
    /// The command recorded in the provenance.
    pub command_line: &'a str,
}

/// Everything after the per-run pipelines: the multi-orientation fan-in, the reference summary,
/// the dataset-level statistics table and cohort figures, BIDS-Prov, and `--clean-intermediates`.
///
/// `qsmxt run` calls this once its runs are done, and `qsmxt aggregate` (the final SLURM job)
/// calls it over runs processed by `qsmxt run --no-dataset-steps`, so a distributed run and a
/// local one cannot drift apart. Returns the orientation groups that failed.
pub(crate) fn run_dataset_steps(steps: &DatasetSteps) -> Vec<String> {
    let DatasetSteps { derivatives_dir, runs, completed, config, force, clean_intermediates, command_line } = *steps;
    let output = DerivativeOutputs::new(derivatives_dir);

    // Multi-orientation fan-in. Members have just produced their own local fields (and their
    // own single-orientation maps, which are what you check registration against), so the
    // groups can now be combined — before the tables below, which include the group maps. A
    // group that fails is reported and the rest continue: one bad direction table should not
    // throw away a dataset's worth of work.
    let mut group_failures = Vec::new();
    let mut prov_groups = Vec::new();
    let mut group_keys: Vec<qsmxt_io::bids::entities::AcquisitionKey> = Vec::new();
    let mut combined: std::collections::HashMap<&qsmxt_io::bids::entities::AcquisitionKey, String> =
        std::collections::HashMap::new();
    if config.multi_orientation.enabled() {
        match orientation_groups(runs, config) {
            Err(e) => group_failures.push(e),
            Ok(groups) => {
                if groups.is_empty() {
                    warn!(
                        "--orientation-group '{}' matched no set of 2+ runs in a session; \
                        everything was processed one orientation at a time",
                        config.multi_orientation.group_by
                    );
                }
                for group in &groups {
                    let members: Vec<&discovery::QsmRun> =
                        group.members.iter().map(|&i| &runs[i]).collect();
                    let progress = |msg: &str| info!("{msg}");
                    match qsmxt_io::pipeline::multiorient::reconstruct_group(
                        group, &members, config, &output, force, &progress,
                    ) {
                        Ok(paths) => {
                            for p in paths {
                                info!("  wrote {}", p.display());
                            }
                            group_keys.push(qsmxt_io::pipeline::multiorient::group_key(&members));
                            combined.extend(members.iter().map(|&m| (&m.key, group.label.clone())));
                            prov_groups.push(qsmxt_io::bids::bidsprov::ProvGroup {
                                key: qsmxt_io::pipeline::multiorient::group_key(&members),
                                magnetic_field_strength: members[0].magnetic_field_strength,
                            });
                        }
                        Err(e) => {
                            error!("{}: {}", group.label, e);
                            group_failures.push(format!("{}: {}", group.label, e));
                        }
                    }
                }
            }
        }
    }

    // What the fan-in did belongs to the members' records, whose methods say it. Every run is
    // checked, since a record can still say an earlier fan-in combined it.
    for run in runs {
        let group = combined.get(&run.key).map(String::as_str);
        if let Err(e) = qsmxt_io::pipeline::runner::record_orientation_group(run, config, &output, group) {
            warn!("{}: could not record its orientation group: {}", run.key, e);
        }
    }

    // The methods text and pipeline graph from what the runs did, and the runs that differ.
    // Best-effort: the planned ones are already written.
    if let Err(e) = write_dataset_summary(derivatives_dir, config) {
        warn!("Could not describe the dataset from its runs' records: {}", e);
    }

    // Every key with outputs: the runs, then the orientation groups.
    let all_keys: Vec<qsmxt_io::bids::entities::AcquisitionKey> = runs.iter().map(|r| r.key.clone())
        .chain(group_keys.iter().cloned()).collect();

    // What each run's map was referenced to — written whether or not the statistics were asked
    // for, since it describes the susceptibility maps themselves.
    if config.pipeline.do_qsm {
        write_reference_summary(derivatives_dir, &output, &all_keys);
    }

    // Gather every run's per-structure table into one dataset-level TSV. Best-effort, and after
    // the runs rather than inside them: it is a convenience view of files already written, so a
    // failure here must not fail an otherwise-successful run.
    if config.pipeline.do_analysis {
        let keys: Vec<_> = all_keys.iter().collect();
        match qsmxt_io::pipeline::stats::write_group_table(derivatives_dir, &output, &keys) {
            Ok(Some(path)) => {
                info!("Per-structure statistics for all runs -> {}", path.display());
                write_group_figures(derivatives_dir, &path);
            }
            Ok(None) => {}
            Err(e) => warn!("Failed to write the dataset-level statistics table: {}", e),
        }
    }

    // Write BEP028 (BIDS-Prov) records and per-output GeneratedBy sidecars — last, so the
    // multi-orientation outputs are covered too. Best-effort: provenance output must never fail
    // an otherwise-successful run.
    if let Err(e) = qsmxt_io::bids::bidsprov::write_provenance(
        derivatives_dir, runs, &prov_groups, &output, command_line,
    ) {
        warn!("Failed to write BIDS-Prov provenance records: {}", e);
    }

    // Last of all, once nothing else will read them (the multi-orientation fan-in reads each
    // member's local field): the intermediates of every run that completed.
    if clean_intermediates {
        for (run, &done) in runs.iter().zip(completed) {
            if done {
                clean_run(&output, run);
            }
        }
    }
    group_failures
}

/// Report what failed, as the command's result.
pub(crate) fn finish(
    run_failures: &[String], group_failures: &[String], derivatives_dir: &std::path::Path,
) -> qsmxt_io::Result<()> {
    if !run_failures.is_empty() {
        error!("{} run(s) failed:", run_failures.len());
        for f in run_failures {
            error!("  {}", f);
        }
        return Err(qsmxt_io::error::QsmxtError::Algorithm {
            stage: "pipeline".to_string(),
            message: format!("{} run(s) failed: {}", run_failures.len(), run_failures.join("; ")),
        });
    }

    if !group_failures.is_empty() {
        error!("{} orientation group(s) failed:", group_failures.len());
        for f in group_failures {
            error!("  {}", f);
        }
        return Err(qsmxt_io::error::QsmxtError::Algorithm {
            stage: "multi-orientation".to_string(),
            message: format!("{} orientation group(s) failed: {}", group_failures.len(), group_failures.join("; ")),
        });
    }

    info!("All runs completed successfully — results in {}", derivatives_dir.display());
    Ok(())
}


/// What a `--dry` run shows of the methods text and pipeline graph a run would write, as planned
/// from the configuration and each run's scan. Nothing is written: a dry run leaves the dataset
/// alone.
fn print_planned(derivatives_dir: &std::path::Path, config: &PipelineConfig, runs: &[discovery::QsmRun]) {
    // A `--pipeline` is completed on each scan: show what the runs will run when they agree.
    let config = &qsmxt_io::pipeline::requirements::planned_config(config, runs);
    let output = DerivativeOutputs::new(derivatives_dir);
    if let Some(graph) = dataset_graph(config, runs) {
        println!();
        println!("Pipeline graph (a run writes it to {} and .svg):", output.dataset_graph_path().display());
        print!("{}", graph.to_text());
    }
    println!();
    println!("Methods (a run writes them to {}):", derivatives_dir.join("methods.md").display());
    println!();
    print!("{}", qsmxt_engine::methods::generate_methods(config));
}

/// The orientation groups `config` forms over `runs`, each with its reference member first
/// (`--orientation-reference`). Empty when multi-orientation is off.
pub(crate) fn orientation_groups(
    runs: &[discovery::QsmRun],
    config: &qsmxt_engine::PipelineConfig,
) -> Result<Vec<qsmxt_io::bids::orientation::OrientationGroup>, String> {
    let m = &config.multi_orientation;
    let Some(pattern) = qsmxt_io::bids::orientation::parse_pattern(&m.group_by)? else {
        return Ok(Vec::new());
    };
    let mut groups = qsmxt_io::bids::orientation::group_runs(runs, &pattern);
    let keys: Vec<String> = runs.iter().map(|r| r.key.to_string()).collect();
    qsmxt_io::bids::orientation::apply_reference(&mut groups, &keys, &m.reference)?;
    let run_keys: Vec<_> = runs.iter().map(|r| r.key.clone()).collect();
    qsmxt_io::bids::orientation::distinct_outputs(&groups, &run_keys)?;
    Ok(groups)
}

/// Print the orientation groups a `--dry` run would reconstruct, with the direction table and
/// the go/no-go verdict for each.
///
/// This is where a multi-orientation run should be checked before it is started. The TUI shows
/// which runs group together; only here are the B0 directions actually read, and they are what
/// decides whether the reconstruction means anything.
fn print_orientation_groups(
    runs: &[discovery::QsmRun],
    config: &qsmxt_engine::PipelineConfig,
) -> Result<(), String> {
    if !config.multi_orientation.enabled() {
        return Ok(());
    }
    let kind = qsmxt_io::pipeline::multiorient::kind_of(config);
    let groups = orientation_groups(runs, config)?;

    println!();
    if groups.is_empty() {
        println!(
            "Multi-orientation ({kind}): '{}' matched no set of 2+ runs in a session — every \
            run would be processed on its own",
            config.multi_orientation.group_by
        );
        return Ok(());
    }
    println!("Multi-orientation ({kind}), {} group(s):", groups.len());
    for group in &groups {
        let members: Vec<&discovery::QsmRun> = group.members.iter().map(|&i| &runs[i]).collect();
        use qsmxt_io::pipeline::multiorient::RegistrationPlan;
        let (orientations, check, plan) = qsmxt_io::pipeline::multiorient::preview_group(
            &members, kind, config.multi_orientation.register,
        );
        // A group that will be registered must not be marked REFUSED on directions read off
        // affines that registration is about to replace — that is the whole point of the plan.
        let mark = match plan {
            RegistrationPlan::WillRegister => "will co-register",
            RegistrationPlan::Disabled => "REFUSED",
            RegistrationPlan::NotNeeded if check.is_ok() => "ok",
            RegistrationPlan::NotNeeded => "REFUSED",
        };
        println!("  {} ({} orientations) [{mark}]", group.label, members.len());
        for row in qsmxt_io::pipeline::multiorient::directions::direction_table(&orientations) {
            println!("      {row}");
        }
        match plan {
            RegistrationPlan::WillRegister => {
                println!(
                    "      directions above are from the affines; they will be replaced by ones \
                     recovered from the registration against {}",
                    members[0].key
                );
            }
            RegistrationPlan::Disabled => {
                println!(
                    "      needs co-registration, but --no-orientation-registration is set — \
                     this group will be refused"
                );
                println!("      {}", check.summary());
            }
            RegistrationPlan::NotNeeded => println!("      {}", check.summary()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    fn pipeline_args(argv: &[&str]) -> crate::cli_settings::SettingsArgs {
        let mut full = vec!["qsmxt", "run", "<bids>"];
        full.extend_from_slice(argv);
        match crate::cli::Cli::try_parse_from(full).expect("clap accepts it").command {
            crate::cli::Command::Run(a) => a.pipeline,
            _ => panic!("expected run"),
        }
    }

    /// A value outside a setting's range is refused before the run, from the command line and
    /// from a config file alike, naming the setting, its value and its range.
    #[test]
    fn a_setting_out_of_range_is_refused_before_the_run() {
        let e = super::build_config(None, None, &pipeline_args(&["--qsm-algorithm", "tkd", "--tkd-threshold", "0"]))
            .unwrap_err().to_string();
        assert!(e.contains("inversion.tkd.threshold (--tkd-threshold) is 0.0; it must be from 0 to 2/3 (not 0 or 2/3)"), "{e}");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.toml");
        fs_err::write(&path, "[bg_removal.vsharp]\nmin_radius = 0.0\n").unwrap();
        let e = super::build_config(Some(&path), None, &pipeline_args(&[])).unwrap_err().to_string();
        assert!(e.contains("bg_removal.vsharp.min_radius"), "{e}");

        // χ-sepnet's patch on the toolbox route is refused before the weights download.
        let chi_sepnet = ["--do-chisep", "--chisep", "chi-sepnet"];
        let frame = |p: &[&'static str]| [&chi_sepnet[..], &["--chi-sepnet-frame-patch"], p].concat();
        let e = super::build_config(None, None, &pipeline_args(&frame(&["100", "128", "64"]))).unwrap_err().to_string();
        assert!(e.contains("separation.chi_sepnet.frame_patch (--chi-sepnet-frame-patch): χ-sepnet frame patch D = 100"), "{e}");
        assert!(super::build_config(None, None, &pipeline_args(&frame(&["128", "128", "64"]))).is_ok());

        // In range, or set on a method that does not run: accepted.
        assert!(super::build_config(None, None, &pipeline_args(&["--tkd-threshold", "0"])).is_ok());
        assert!(super::build_config(None, None, &pipeline_args(&[])).is_ok());
    }
}
