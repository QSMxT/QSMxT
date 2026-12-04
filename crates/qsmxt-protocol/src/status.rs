//! A results folder's status (PROTOCOL.md §6): what QSMxT writes while it runs
//! ([`RunStatusFile`], one per invocation) and what a reader makes of them ([`FolderStatus`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DataPath;

/// One run's state as an invocation records it, or as a folder's status resolves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Not started yet.
    Queued,
    Running,
    Done,
    Failed,
    /// Its invocation stopped (killed, crashed, the machine went down) before it finished.
    /// Never written: a reader's verdict on a `queued` or `running` run of an invocation that is
    /// not alive.
    Interrupted,
}

impl RunState {
    pub fn finished(self) -> bool {
        matches!(self, RunState::Done | RunState::Failed | RunState::Interrupted)
    }
}

/// One run in a status file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunEntry {
    pub state: RunState,
    /// The step it is on (running), or ended on (failed).
    #[serde(default)]
    pub step: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    /// How long it took (finished).
    #[serde(default)]
    pub seconds: Option<f64>,
    #[serde(default)]
    pub error: Option<String>,
    /// When it finished (Unix seconds). Status files from before this field: a reader gives
    /// a finished run its invocation's end (or last heartbeat).
    #[serde(default)]
    pub ended: Option<f64>,
}

/// An invocation's state: running until it ends, then done (every run done) or failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum InvocationState {
    Running,
    Done,
    Failed,
}

/// `<results folder>/.qsmxt/runs/<run_id>.json`: what one invocation says of its runs in that
/// folder, written by it (atomically) as it goes, with a heartbeat while it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunStatusFile {
    pub protocol: u32,
    pub run_id: String,
    pub pid: u32,
    pub host: String,
    /// The process's start time as the system gives it (Linux: `/proc/<pid>/stat` field 22), so
    /// a later process given the same pid is never taken for it.
    #[serde(default)]
    pub process_start: Option<String>,
    /// Unix seconds.
    pub started: f64,
    /// Unix seconds, renewed every [`HEARTBEAT_SECONDS`] while it runs.
    pub heartbeat: f64,
    #[serde(default)]
    pub finished: Option<f64>,
    pub state: InvocationState,
    pub runs: BTreeMap<String, RunEntry>,
}

/// How often a running invocation renews its heartbeat.
pub const HEARTBEAT_SECONDS: u64 = 10;

/// A heartbeat older than this, from another machine, is an invocation that stopped.
pub const HEARTBEAT_STALE_SECONDS: f64 = 60.0;

/// A results folder, all its invocations considered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    /// Some run is running or queued in an invocation that is alive.
    Running,
    /// Every run finished and none failed.
    Done,
    /// Some run failed (none going).
    Failed,
    /// Some run's invocation stopped before it finished (none going, none failed).
    Interrupted,
    /// No runs.
    Empty,
}

/// What a key of a results folder is: a run (one acquisition, a runnable input), or a
/// multi-orientation group (COSMOS or STI over several runs, made after them; never an input).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    #[default]
    Run,
    Group,
}

/// A multi-orientation method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum GroupMethod {
    Cosmos,
    Sti,
}

impl GroupMethod {
    /// Its step's name in a group's state and provenance (`cosmos`, `sti`).
    pub fn step(self) -> &'static str {
        match self {
            GroupMethod::Cosmos => "cosmos",
            GroupMethod::Sti => "sti",
        }
    }

    /// The method a group step's name is.
    pub fn from_step(step: &str) -> Option<GroupMethod> {
        match step {
            "cosmos" => Some(GroupMethod::Cosmos),
            "sti" => Some(GroupMethod::Sti),
            _ => None,
        }
    }
}

/// A multi-orientation group: how it was made, and from which runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct GroupInfo {
    pub method: GroupMethod,
    /// Its member runs, by key, the reference orientation first (empty when its record does not
    /// say).
    pub members: Vec<String>,
}

/// One run of a folder, resolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct RunStatus {
    pub key: String,
    /// A run, or a multi-orientation group (which `group` describes).
    #[serde(default)]
    pub kind: RunKind,
    #[serde(default)]
    pub group: Option<GroupInfo>,
    #[serde(flatten)]
    pub entry: RunEntry,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
/// Runs only: a folder's multi-orientation groups are counted apart, in `groups`.
pub struct RunCounts {
    pub done: u32,
    pub failed: u32,
    pub running: u32,
    pub queued: u32,
    pub interrupted: u32,
    /// Its multi-orientation groups (any state).
    #[serde(default)]
    pub groups: u32,
}

/// A results folder's status: one rule for every list the page shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FolderStatus {
    pub folder: DataPath,
    pub state: FolderState,
    /// Each run, by key order.
    pub runs: Vec<RunStatus>,
    pub counts: RunCounts,
    /// The invocations alive writing here.
    pub run_ids: Vec<String>,
    /// The newest heartbeat of an invocation alive (Unix seconds).
    pub heartbeat: Option<f64>,
}

impl FolderStatus {
    /// The status of `runs` (each key's resolved entry) in `folder`.
    pub fn of(folder: DataPath, runs: Vec<RunStatus>, run_ids: Vec<String>, heartbeat: Option<f64>) -> FolderStatus {
        let mut counts = RunCounts::default();
        for r in &runs {
            if r.kind == RunKind::Group {
                counts.groups += 1;
                continue;
            }
            match r.entry.state {
                RunState::Done => counts.done += 1,
                RunState::Failed => counts.failed += 1,
                RunState::Running => counts.running += 1,
                RunState::Queued => counts.queued += 1,
                RunState::Interrupted => counts.interrupted += 1,
            }
        }
        let state = if runs.is_empty() {
            FolderState::Empty
        } else if counts.running + counts.queued > 0 {
            FolderState::Running
        } else if counts.failed > 0 {
            FolderState::Failed
        } else if counts.interrupted > 0 {
            FolderState::Interrupted
        } else {
            FolderState::Done
        };
        FolderStatus { folder, state, runs, counts, run_ids, heartbeat }
    }
}
