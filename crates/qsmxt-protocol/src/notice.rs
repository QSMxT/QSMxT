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
    /// Its bytes (base64), when the page asked for files this small ([`Inline::max_bytes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub data: Option<String>,
    /// Its first bytes (base64), when asked ([`Inline`]): a NIfTI file's header (352 bytes, a
    /// `.nii.gz` unpacked), or a file without a known extension's first 136 (to tell DICOM).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub head: Option<String>,
}

/// What a listing (`files.list`) or the `changed` notices (`hello`'s `inline`) carry of each
/// file besides its name, size and time: nothing unless asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Inline {
    /// Text-like files (JSON, TSV, TOML, Markdown, text, CSV, bval/bvec) up to this size come
    /// with their bytes (`data`); at most 262144 (256 KiB). 0: none.
    #[serde(default)]
    pub max_bytes: u32,
    /// NIfTI files come with their header (`head`, 352 bytes; a `.nii.gz` unpacked).
    #[serde(default)]
    pub nifti_head: bool,
    /// Files without a known extension come with their first 136 bytes (`head`), which say
    /// whether one is DICOM.
    #[serde(default)]
    pub sniff: bool,
}

/// The most a file's bytes may be inlined at.
pub const INLINE_MAX_BYTES: u32 = 256 * 1024;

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
