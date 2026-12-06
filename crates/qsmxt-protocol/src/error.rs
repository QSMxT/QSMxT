//! Errors with stable codes: the page branches on [`ErrorKind`] (its `code`), never on the
//! message, which is a sentence for people and may change.

use serde::{Deserialize, Serialize};

use crate::{DataPath, SettingDiff};

/// A method's error, and a run's refusal (`run_finished.error_code`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ApiError {
    /// What went wrong, as a sentence to show.
    pub message: String,
    /// Boxed: an error is passed back through every caller, kept small.
    #[serde(flatten)]
    pub kind: Box<ErrorKind>,
}

/// A variant's slug and name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct VariantName {
    pub slug: String,
    pub name: String,
}

/// What kind of error, with its data. On the wire: `code` and the fields beside `message`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum ErrorKind {
    /// The params do not parse, or a value is out of range.
    InvalidParams { detail: String },
    /// Not a [`DataPath`].
    InvalidPath { path: String },
    /// It resolves (through a symbolic link) outside the root.
    OutsideRoot { path: DataPath },
    NotFound { path: DataPath },
    /// No BIDS runs there.
    NotADataset { path: DataPath },
    /// The variant holds results made with other settings: replace them, or keep both under
    /// `next_free`.
    VariantSettingsDiffer { slug: String, name: String, differences: Vec<SettingDiff>, next_free: VariantName },
    /// A run is writing the variant.
    VariantRunning { slug: String, name: String },
    /// The name is taken by another variant.
    VariantExists { slug: String, name: String },
    /// The server's access policy refuses it.
    PolicyRefused { what: String },
    /// Not now (runs going in the root).
    Busy,
    /// This server does not answer that method (`qsmxt serve`: processes and files).
    Unsupported { method: String },
    NoSuchProcess { proc: u64 },
    /// Anything else: a bug, or a failure the message explains.
    Internal,
}

impl ApiError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> ApiError {
        ApiError { message: message.into(), kind: Box::new(kind) }
    }

    pub fn internal(message: impl Into<String>) -> ApiError {
        ApiError::new(ErrorKind::Internal, message)
    }

    pub fn invalid_params(detail: impl Into<String>) -> ApiError {
        let detail = detail.into();
        ApiError::new(ErrorKind::InvalidParams { detail: detail.clone() }, detail)
    }

    pub fn not_found(path: &DataPath) -> ApiError {
        ApiError::new(ErrorKind::NotFound { path: path.clone() }, format!("{} does not exist", path.to_page()))
    }

    /// The error's `code` as it is on the wire.
    pub fn code(&self) -> String {
        serde_json::to_value(&self.kind).ok().and_then(|v| v.get("code").and_then(|c| c.as_str()).map(str::to_string)).unwrap_or_default()
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}
