//! A results folder's status, kept by QSMxT so no front end guesses it from file times
//! (`crates/qsmxt-protocol/PROTOCOL.md` §6).
//!
//! **Writing.** Each `qsmxt run` invocation that computes ([`start`]) keeps one file in each
//! results folder it writes, `<folder>/.qsmxt/runs/<run_id>.json` ([`RunStatusFile`]), updated
//! from its events as they are emitted ([`observe`]: the run starting, each run's step and end,
//! the invocation's end) and, while it runs, renewed every [`HEARTBEAT_SECONDS`] by a thread of
//! its own. Each write replaces the file whole.
//!
//! **Reading.** [`folder_status`] makes one [`FolderStatus`] of a folder's files: per run, the
//! newest invocation that names it; a run an invocation left queued or running is `interrupted`
//! unless that invocation is alive (this machine: its process, by pid and start time; another
//! machine: a heartbeat under [`HEARTBEAT_STALE_SECONDS`] old). Runs from before status files
//! are `done` when their `.pipeline_state.json` says complete, else `interrupted` (or `running`
//! while their variant's lock is held).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use qsmxt_protocol::status::*;
use qsmxt_protocol::{DataPath, RunEvent, RunEventEnvelope, PROTOCOL};

/// The folder of the status files, under a results folder.
pub const DIR: &str = ".qsmxt/runs";

/// The finished invocations' files kept per folder (older ones are removed as new ones start).
const KEEP: usize = 20;

struct Tracker {
    template: RunStatusFile,
    files: BTreeMap<PathBuf, RunStatusFile>,
}

static TRACKER: Mutex<Option<Tracker>> = Mutex::new(None);

fn tracker() -> std::sync::MutexGuard<'static, Option<Tracker>> {
    TRACKER.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// This machine's name, as status files record it.
pub fn host() -> String {
    #[cfg(target_os = "wasi")]
    return "browser".into();
    #[allow(unreachable_code)]
    std::fs::read_to_string("/proc/sys/kernel/hostname").ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_string()).filter(|h| !h.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok()).or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "this computer".into())
}

/// When process `pid` started (Linux: `/proc/<pid>/stat` field 22), so a later process given the
/// same pid is never taken for it. `None` where it cannot be known.
pub fn process_start(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// Keep this invocation's status files from now on (a run that computes; not a dry run), with a
/// heartbeat while it runs.
pub fn start(run_id: &str) {
    let pid = crate::process_id();
    let t = now();
    let template = RunStatusFile {
        protocol: PROTOCOL, run_id: run_id.to_string(), pid, host: host(), process_start: process_start(pid), started: t,
        heartbeat: t, finished: None, state: InvocationState::Running, runs: BTreeMap::new(),
    };
    *tracker() = Some(Tracker { template, files: BTreeMap::new() });
    let _ = std::thread::Builder::new().name("qsmxt-heartbeat".into()).spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(HEARTBEAT_SECONDS));
        if !heartbeat() {
            break;
        }
    });
}

/// Renew the heartbeat of every folder still running; false once there is nothing to keep.
fn heartbeat() -> bool {
    let mut guard = tracker();
    let Some(t) = guard.as_mut() else { return false };
    let at = now();
    let mut any = false;
    for (folder, file) in t.files.iter_mut().filter(|(_, f)| f.state == InvocationState::Running) {
        file.heartbeat = at;
        write(folder, file);
        any = true;
    }
    any || t.files.is_empty()
}

/// The file of invocation `run_id` in `folder`.
pub fn file_path(folder: &Path, run_id: &str) -> PathBuf {
    folder.join(DIR).join(format!("{run_id}.json"))
}

fn write(folder: &Path, file: &RunStatusFile) {
    let path = file_path(folder, &file.run_id);
    let Ok(text) = serde_json::to_string_pretty(file) else { return };
    if let Some(dir) = path.parent() {
        let _ = fs_err::create_dir_all(dir);
    }
    if let Err(e) = crate::write_atomic(&path, &text) {
        log::debug!("{}: {e}", path.display());
    }
}

/// The folder's file of this invocation, made (and its older finished files pruned) when new.
fn file_for<'a>(t: &'a mut Tracker, folder: &Path) -> &'a mut RunStatusFile {
    if !t.files.contains_key(folder) {
        prune(folder);
        t.files.insert(folder.to_path_buf(), t.template.clone());
    }
    t.files.get_mut(folder).expect("just inserted")
}

/// Remove all but the newest [`KEEP`] finished invocations' files in `folder`.
fn prune(folder: &Path) {
    let mut finished: Vec<(f64, PathBuf)> = read_files(folder).into_iter()
        .filter(|(_, f)| f.state != InvocationState::Running).map(|(p, f)| (f.started, p)).collect();
    if finished.len() < KEEP {
        return;
    }
    finished.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, path) in finished.into_iter().skip(KEEP - 1) {
        let _ = std::fs::remove_file(path);
    }
}

fn entry(state: RunState) -> RunEntry {
    RunEntry { state, step: None, label: None, seconds: None, error: None, ended: None }
}

/// Keep `event` in this invocation's status files (nothing before [`start`]).
pub fn observe(envelope: &RunEventEnvelope) {
    let mut guard = tracker();
    let Some(t) = guard.as_mut() else { return };
    let mut changed: Vec<PathBuf> = Vec::new();
    match &envelope.event {
        RunEvent::RunStarted(e) => {
            let folders: Vec<&str> = match &e.sweep {
                Some(s) if !s.variants.is_empty() => s.variants.iter().map(|v| v.output_dir.as_str()).collect(),
                _ => vec![e.output_dir.as_str()],
            };
            for folder in folders {
                let f = file_for(t, Path::new(folder));
                for run in &e.runs {
                    f.runs.entry(run.clone()).or_insert_with(|| entry(RunState::Queued));
                }
                changed.push(PathBuf::from(folder));
            }
        }
        RunEvent::StepStarted(e) => {
            let f = file_for(t, Path::new(&e.output_dir));
            let r = f.runs.entry(e.run.clone()).or_insert_with(|| entry(RunState::Running));
            r.state = RunState::Running;
            r.step = Some(e.step.clone());
            r.label = Some(e.label.clone());
            changed.push(PathBuf::from(&e.output_dir));
        }
        RunEvent::RunDone(e) => {
            let f = file_for(t, Path::new(&e.output_dir));
            let r = f.runs.entry(e.run.clone()).or_insert_with(|| entry(RunState::Running));
            r.state = if e.ok { RunState::Done } else { RunState::Failed };
            r.seconds = Some(e.seconds);
            r.error = e.error.clone();
            r.ended = Some(now());
            if e.ok {
                r.step = None;
                r.label = None;
            }
            changed.push(PathBuf::from(&e.output_dir));
        }
        RunEvent::RunFinished(e) => {
            let at = now();
            for (folder, f) in t.files.iter_mut() {
                for r in f.runs.values_mut().filter(|r| !r.state.finished()) {
                    r.state = RunState::Failed;
                    r.error = Some(e.error.clone().unwrap_or_else(|| "it did not run: its invocation ended first".into()));
                    r.ended = Some(at);
                }
                let failed = f.runs.values().any(|r| r.state != RunState::Done);
                f.state = if e.ok && !failed { InvocationState::Done } else { InvocationState::Failed };
                f.finished = Some(at);
                f.heartbeat = at;
                changed.push(folder.clone());
            }
        }
        _ => {}
    }
    changed.sort();
    changed.dedup();
    for folder in changed {
        if let Some(f) = t.files.get(&folder) {
            write(&folder, f);
        }
    }
}

/// Every status file in `folder`, with its path.
pub fn read_files(folder: &Path) -> Vec<(PathBuf, RunStatusFile)> {
    let Ok(entries) = std::fs::read_dir(folder.join(DIR)) else { return Vec::new() };
    entries.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((p.clone(), serde_json::from_str(&std::fs::read_to_string(&p).ok()?).ok()?))).collect()
}

/// Whether invocation `f` (whose file says it is running) is alive: on this machine its process
/// (same pid and start time; where neither can be read, its heartbeat), on another a heartbeat
/// under [`HEARTBEAT_STALE_SECONDS`] old.
pub fn alive(f: &RunStatusFile, here: &str) -> bool {
    if f.state != InvocationState::Running {
        return false;
    }
    if f.host == here {
        if let Some(start) = &f.process_start {
            return process_start(f.pid).as_ref() == Some(start);
        }
    }
    now() - f.heartbeat < HEARTBEAT_STALE_SECONDS
}

/// A run recorded in a `.pipeline_state.json`: whether it completed, and, for a
/// multi-orientation group, what it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    pub complete: bool,
    pub group: Option<GroupInfo>,
}

/// The multi-orientation group a state file is the record of: its step is COSMOS or STI
/// (`reconstruct_group`), its members the `Sources` of the group's sidecar among its outputs.
pub fn group_of(state: &crate::pipeline::graph::PipelineState) -> Option<GroupInfo> {
    let (method, record) = state.completed_steps.iter().find_map(|(step, r)| Some((GroupMethod::from_step(step)?, r)))?;
    let members = record.outputs.iter().filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(p).ok()?).ok())
        .find_map(|v| v.get("Sources")?.as_array().map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect()))
        .unwrap_or_default();
    Some(GroupInfo { method, members })
}

/// The runs recorded in `folder`'s `.pipeline_state.json` files (results with or without status
/// files), by key. A group is complete once its one step is (results from before groups' records
/// were marked complete included).
pub fn recorded_runs(folder: &Path) -> BTreeMap<String, Recorded> {
    let mut out = BTreeMap::new();
    for path in crate::variants::state_files(folder) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Ok(state) = serde_json::from_str::<crate::pipeline::graph::PipelineState>(&text) else { continue };
        let group = group_of(&state);
        let complete = group.is_some() || state.status == crate::pipeline::graph::RunStatus::Complete;
        out.insert(state.run_key, Recorded { complete, group });
    }
    out
}

/// `folder`'s status (`name`, its data path), from its status files, its runs' states, and
/// `also_alive` (a server's own knowledge of invocations going, by run id).
pub fn folder_status(folder: &Path, name: DataPath, also_alive: &dyn Fn(&str) -> bool) -> FolderStatus {
    let here = host();
    let mut files = read_files(folder);
    files.sort_by(|a, b| a.1.started.total_cmp(&b.1.started));
    let mut runs: BTreeMap<String, RunEntry> = BTreeMap::new();
    let mut run_ids = Vec::new();
    let mut heartbeat: Option<f64> = None;
    for (_, f) in &files {
        let live = alive(f, &here) || (f.state == InvocationState::Running && also_alive(&f.run_id));
        if live {
            run_ids.push(f.run_id.clone());
            heartbeat = Some(heartbeat.map_or(f.heartbeat, |h| h.max(f.heartbeat)));
        }
        for (key, e) in &f.runs {
            let mut e = e.clone();
            if !live && !e.state.finished() {
                e.state = RunState::Interrupted;
                e.error.get_or_insert_with(|| "interrupted: its run stopped before it finished".into());
            }
            // Files from before `ended`: a finished run ended when its invocation did (or last
            // said it was alive).
            if e.state.finished() && e.ended.is_none() {
                e.ended = Some(f.finished.unwrap_or(f.heartbeat));
            }
            runs.insert(key.clone(), e);
        }
    }
    // Runs from before status files (or not in any): their state file says.
    let locked = crate::variants::in_use(folder);
    let recorded = recorded_runs(folder);
    for (key, r) in &recorded {
        runs.entry(key.clone()).or_insert_with(|| match (r.complete, locked) {
            (true, _) => entry(RunState::Done),
            (false, true) => entry(RunState::Running),
            (false, false) => RunEntry { error: Some("it did not finish: see its log in the workflow folder".into()), ..entry(RunState::Interrupted) },
        });
    }
    let runs = runs.into_iter().map(|(key, entry)| {
        let group = recorded.get(&key).and_then(|r| r.group.clone());
        RunStatus { kind: if group.is_some() { RunKind::Group } else { RunKind::Run }, group, key, entry }
    }).collect();
    FolderStatus::of(name, runs, run_ids, heartbeat)
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
