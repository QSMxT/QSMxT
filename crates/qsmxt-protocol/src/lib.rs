//! The QSMxT page protocol: every message between QSMxT and its web page, defined once here and
//! generated as TypeScript into `web/src/protocol/` (`cargo test -p qsmxt-protocol --features
//! ts`). `PROTOCOL.md` beside this crate is the specification; this crate is its types.
//!
//! No I/O and no async runtime: the crate builds everywhere QSMxT does (the browser's WASI build
//! included). Optional fields are always present on the wire, as `null` when absent, so the
//! TypeScript types say exactly what arrives.

use serde::{Deserialize, Serialize};

pub mod compose;
pub mod dataset;
mod datapath;
pub mod error;
pub mod events;
pub mod methods;
pub mod notice;
pub mod results;
pub mod spawn;
pub mod status;
pub mod tui;

pub use datapath::DataPath;
pub use error::{ApiError, ErrorKind};
pub use events::{OutputInfo, OutputKind, PlannedStep, RunEvent, RunEventEnvelope, StepShort};
pub use methods::{Reply, Request, RequestEnvelope, Response};
pub use notice::Notice;
pub use status::{FolderState, FolderStatus, RunState, RunStatusFile};
pub use tui::{PageMessage, TuiEvent};

/// The protocol's version: bumped only on a breaking change. Additions keep it and add a
/// capability ([`CAPABILITIES`]).
pub const PROTOCOL: u32 = 1;

/// What this QSMxT offers beyond the methods (each method's name is a capability too).
pub const FEATURES: [&str; 5] = ["run_id", "status_file", "typed_spawn", "data_path_events", "error_codes"];

/// Every capability: the method names ([`methods::METHODS`]) and the [`FEATURES`].
pub fn capabilities() -> Vec<String> {
    methods::METHODS.iter().chain(FEATURES.iter()).map(|s| s.to_string()).collect()
}

/// Which QSMxT answers: `qsmxt web` natively, or `qsmxt serve` in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ServerKind {
    Native,
    Wasi,
}

/// A setting that differs between two configurations (`qsmxt pipelines show`'s
/// `settings_differing_from_defaults`, a variant's refusal).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SettingDiff {
    /// Its configuration path (`inversion.algorithm`).
    pub path: String,
    /// Its label ("QSM inversion").
    pub label: String,
    pub from: String,
    pub to: String,
}

#[cfg(all(test, feature = "ts"))]
mod typescript;
#[cfg(test)]
mod tests;
