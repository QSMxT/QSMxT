//! `qsmxt run`'s events: what a run is doing, as JSON lines a front end or script can follow
//! while it runs (`qsmxt run --events <file>`). The browser build also hands each one to the page
//! as it happens (`qsmxt-browser-host`), and so does a process `qsmxt web` started (its page
//! link), so the page can follow a run however it was started.
//!
//! The events are [`qsmxt_protocol::RunEvent`]s, each in a [`RunEventEnvelope`] with the
//! invocation's `run_id`, `time` (seconds since it started) and `folder` (its results folder);
//! `crates/qsmxt-protocol/PROTOCOL.md` §4 lists every field. Paths are absolute in the file;
//! sent to a page whose root this process was told (`QSMXT_DATA_ROOT`), they are relative to it.
//!
//! The events are emitted where every run goes through, not by each algorithm: the run's
//! observer (steps), its file store (outputs), the logger (warnings, errors) and `qsmxt run`
//! itself (start and finish). Every event also updates the run's status files
//! ([`crate::status`]), whether or not anything receives the events.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

pub use qsmxt_protocol::events::*;
pub use qsmxt_protocol::{RunEvent, RunEventEnvelope};

struct Sink {
    file: Option<fs_err::File>,
    started: Instant,
    run_id: String,
    folder: Option<String>,
    /// The page's root (`QSMXT_DATA_ROOT`): paths sent to the page are made relative to it.
    data_root: Option<String>,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

fn sink() -> std::sync::MutexGuard<'static, Option<Sink>> {
    SINK.lock().unwrap_or_else(|e| e.into_inner())
}

/// This invocation's id: `given` (`--run-id`), else `QSMXT_RUN_ID`, else `<epoch seconds>-<pid>`
/// (on WASI, which has no pids, [`crate::process_tag`] in its place).
pub fn make_run_id(given: Option<&str>) -> String {
    if let Some(id) = given.filter(|s| !s.trim().is_empty()) {
        return id.trim().to_string();
    }
    if let Some(id) = std::env::var("QSMXT_RUN_ID").ok().filter(|s| !s.trim().is_empty()) {
        return id.trim().to_string();
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{secs}-{}", crate::process_tag())
}

/// Start the events for this invocation, `run_id` ([`make_run_id`]): written to `file` when given
/// (created, or emptied), sent to the page when this process has one, and kept in the status
/// files ([`crate::status`]). Without a call, nothing is emitted.
pub fn start(file: Option<&Path>, run_id: String) -> crate::Result<()> {
    let file = match file {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs_err::create_dir_all(parent)?;
            }
            Some(fs_err::File::create(path)?)
        }
        None => None,
    };
    let data_root = std::env::var("QSMXT_DATA_ROOT").ok().filter(|r| !r.is_empty());
    *sink() = Some(Sink { file, started: Instant::now(), run_id, folder: None, data_root });
    Ok(())
}

/// This invocation's id, once [`start`]ed.
pub fn run_id() -> Option<String> {
    sink().as_ref().map(|s| s.run_id.clone())
}

/// The invocation's results folder (a sweep's: the variants' container), on every event from now.
pub fn set_folder(folder: &Path) {
    if let Some(s) = sink().as_mut() {
        s.folder = Some(absolute(folder));
    }
}

/// Whether anything receives events: a file, or the page.
pub fn enabled() -> bool {
    match &*sink() {
        Some(s) => s.file.is_some() || crate::page::linked(),
        None => false,
    }
}

/// Emit `event`: to the status files, the events file and the page.
pub fn emit(event: RunEvent) {
    let mut guard = sink();
    let Some(sink) = guard.as_mut() else { return };
    // Seconds since the start, to the millisecond.
    let time = (sink.started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0;
    let envelope = RunEventEnvelope { run_id: sink.run_id.clone(), time, folder: sink.folder.clone(), event };
    crate::status::observe(&envelope);
    let page = crate::page::linked();
    if sink.file.is_none() && !page {
        return;
    }
    if let Some(file) = sink.file.as_mut() {
        if let Ok(line) = serde_json::to_string(&envelope) {
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }
    if page {
        let mut for_page = envelope;
        if let Some(root) = &sink.data_root {
            for_page.map_paths(&|p| qsmxt_protocol::DataPath::under(root, p).map_or_else(|| p.to_string(), |d| d.to_string()));
        }
        if let Ok(line) = serde_json::to_string(&for_page) {
            crate::page::send_event(&line);
        }
    }
}

/// A warning or error from the log, as an event.
pub fn log(level: log::Level, message: String, target: &str) {
    let e = LogEvent { message, target: target.to_string() };
    emit(if level == log::Level::Error { RunEvent::Error(e) } else { RunEvent::Warning(e) });
}

/// `path` made absolute against the working directory, for an event.
pub fn absolute(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).display().to_string()
}

/// A step's short names ([`qsmxt_engine::plan::Stage::short`]); a step QSMxT has no stage for
/// gets its label's first word.
pub fn step_short(step: &str, label: &str) -> StepShort {
    if let Some(m) = qsmxt_protocol::status::GroupMethod::from_step(step) {
        let name = group_method_name(m);
        return StepShort { name: name.to_string(), abbrev: name.chars().take(3).collect() };
    }
    match qsmxt_engine::plan::Stage::from_name(step) {
        Some(s) => {
            let (name, abbrev) = s.short();
            StepShort { name, abbrev }
        }
        None => StepShort {
            name: label.split_whitespace().next().unwrap_or(step).to_string(),
            abbrev: label.chars().take(3).collect(),
        },
    }
}

/// A multi-orientation method's display name.
pub fn group_method_name(m: qsmxt_protocol::status::GroupMethod) -> &'static str {
    match m {
        qsmxt_protocol::status::GroupMethod::Cosmos => "COSMOS",
        qsmxt_protocol::status::GroupMethod::Sti => "STI",
    }
}

/// A step's label as the run record and the plan give it ([`qsmxt_engine::plan::Stage::label`]).
pub fn step_label(step: &str) -> String {
    if let Some(m) = qsmxt_protocol::status::GroupMethod::from_step(step) {
        return format!("{} reconstruction (multi-orientation)", group_method_name(m));
    }
    qsmxt_engine::plan::Stage::from_name(step).map_or_else(|| step.to_string(), |s| s.label())
}

/// An item written by a run, as an output event and the results describe it.
pub fn output_info(path: &Path, step: Option<&str>, meta: &qsmxt_engine::items::ItemMeta) -> OutputInfo {
    OutputInfo {
        path: absolute(path), step: step.map(str::to_string), kind: kind_of(meta.kind), label: meta.label.clone(),
        units: meta.units.map(str::to_string), published: meta.published, echo: meta.echo.map(|e| e as u32),
        coil: meta.coil.map(|c| c as u32),
    }
}

/// The protocol's name of an item's kind.
pub fn kind_of(kind: qsmxt_engine::items::ItemKind) -> OutputKind {
    use qsmxt_engine::items::ItemKind as K;
    match kind {
        K::Chi => OutputKind::Chi,
        K::Field => OutputKind::Field,
        K::Magnitude => OutputKind::Magnitude,
        K::Phase => OutputKind::Phase,
        K::Relaxometry => OutputKind::Relaxometry,
        K::Mask => OutputKind::Mask,
        K::Segmentation => OutputKind::Segmentation,
        K::Swi => OutputKind::Swi,
        K::Table => OutputKind::Table,
        K::Report => OutputKind::Report,
    }
}
