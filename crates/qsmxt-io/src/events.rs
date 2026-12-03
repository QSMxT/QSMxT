//! `qsmxt run`'s events: what a run is doing, as JSON lines a front end or script can follow
//! while it runs (`qsmxt run --events <file>`). The browser build also hands each one to the page
//! as it happens (`qsmxt-browser-host`), so the page can follow a run however it was started
//! (the command line or the TUI).
//!
//! One JSON object per line, each with `event` (its type) and `time` (seconds since the run
//! started):
//!
//! - `run_plan` (a dry run with `--events` only): `bids_dir`, `output_dir`, `derivatives_dir`,
//!   `runs` (`key`, `memory_bytes`), `memory_limit_bytes`, `config_toml`, and the flags a run of
//!   one run each (`--include <key> --no-dataset-steps`) and `qsmxt aggregate` need: `num_echoes`,
//!   `force`, `debug`, `clean_intermediates`, `source_dicom`, `dicom_outputs`, `accepts`.
//! - `run_started`: `bids_dir`, `output_dir`, `runs` (keys), `subjects`, `memory_bytes` (each
//!   run's estimated peak, by run), `plans` (each run's steps to come, by run: `step`, `label`,
//!   `only_when` for a step the scan's header decides).
//! - `step_started`: `run`, `step`, `label`, `algorithm`, `what` (the status line).
//! - `step_cached`: `run`, `step`, `label` (done in an earlier invocation with the same settings).
//! - `step_finished`: `run`, `step`, `label`, `seconds`.
//!
//! `step_*`, `output` and `run_done` also carry `output_dir`, the results folder the run writes,
//! so a sweep's variants (one process, several folders) can be told apart.
//!
//! A sweep (`qsmxt run --sweep…`) is one `run_started` … `run_finished` too: `output_dir` is the
//! variants' container, `sweep` names it and lists its `variants` (`slug`, `name`, `output_dir`, `plans`),
//! and each variant's run ends with its own `run_done`.
//!
//! A step's `label` is its stage's name ([`qsmxt_engine::plan::Stage::label`]), the same in every
//! event and in the run record.
//! - `output`: `run`, `step`, `path` (absolute), `kind` (`chi`, `field`, `magnitude`, `phase`,
//!   `relaxometry`, `mask`, `segmentation`, `swi`, `table`, `report`), `label`, `units`,
//!   `published` (among the run's outputs rather than an intermediate).
//! - `warning`, `error`: `message`, `target`.
//! - `run_done`: `run`, `ok`, `seconds`, `error` (when it failed): one run of several has ended.
//! - `run_finished`: `ok`, `seconds`, `runs` (keys, as in `run_started`), `output_dir`, `methods`
//!   (the dataset's methods text, when written), `error` (when it failed).
//!
//! The events are emitted where every run goes through, not by each algorithm: the run's
//! observer (steps), its file store (outputs), the logger (warnings, errors) and `qsmxt run`
//! itself (start and finish).

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

struct Sink {
    file: Option<fs_err::File>,
    started: Instant,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

fn sink() -> std::sync::MutexGuard<'static, Option<Sink>> {
    SINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start the events for this process: written to `file` when given (created, or emptied), and,
/// in the browser build, always sent to the page. Without a call, nothing is emitted natively.
pub fn start(file: Option<&Path>) -> crate::Result<()> {
    let file = match file {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs_err::create_dir_all(parent)?;
            }
            Some(fs_err::File::create(path)?)
        }
        None => None,
    };
    *sink() = Some(Sink { file, started: Instant::now() });
    Ok(())
}

/// Whether anything receives events: a file, or the page.
pub fn enabled() -> bool {
    match &*sink() {
        Some(s) => s.file.is_some() || crate::page::linked(),
        None => false,
    }
}

/// Emit an event of type `event` with `fields` (a JSON object).
pub fn emit(event: &str, fields: serde_json::Value) {
    let mut guard = sink();
    let Some(sink) = guard.as_mut() else { return };
    let page = crate::page::linked();
    if sink.file.is_none() && !page {
        return;
    }
    let mut object = serde_json::Map::new();
    object.insert("event".into(), event.into());
    if let serde_json::Value::Object(rest) = fields {
        object.extend(rest);
    }
    // Seconds since the start, to the millisecond.
    object.insert("time".into(), serde_json::json!((sink.started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0));
    let line = serde_json::Value::Object(object).to_string();
    if let Some(file) = sink.file.as_mut() {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
    if page {
        crate::page::send_event(&line);
    }
}

/// `path` made absolute against the working directory, for an event.
pub fn absolute(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string()
}
