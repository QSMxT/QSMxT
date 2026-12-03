//! What the server tells a page without being asked (PROTOCOL.md §4), tagged by `notice`.

use serde::{Deserialize, Serialize};

use crate::events::RunEventEnvelope;
use crate::status::FolderStatus;
use crate::tui::TuiEvent;
use crate::DataPath;

/// A file or folder, as a listing or a change gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Entry {
    pub path: DataPath,
    /// `file` or `dir`.
    pub kind: String,
    pub size: u64,
    /// Milliseconds since the epoch.
    pub mtime: f64,
    /// It no longer exists (a change).
    #[serde(default)]
    pub gone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "notice", rename_all = "snake_case")]
pub enum Notice {
    /// Process output (a pty's is `fd` 1), base64.
    Output { proc: u64, fd: u8, data: String },
    /// A run's event. `proc` is null for a detached run this page did not start.
    RunEvent { proc: Option<u64>, event: RunEventEnvelope },
    TuiEvent { proc: u64, event: TuiEvent },
    /// After the process's last output, events and file changes.
    Exit { proc: u64, code: i64 },
    Changed { entries: Vec<Entry> },
    /// A results folder's status changed.
    Status { folder: DataPath, status: FolderStatus },
    /// A process's memory (RSS), every second.
    Memory { proc: u64, bytes: u64 },
    /// The root moved: everything shown is to be asked for again.
    Root { root_label: String },
    /// Notices were dropped (a page that fell behind): ask again for what is shown.
    Resync,
}
