//! The running TUI's link to its page (PROTOCOL.md §4.3): what the TUI tells ([`TuiEvent`]) and
//! what the page asks of it ([`PageMessage`]). `qsmxt-tui`'s `browser` module documents each key
//! and applies them (its `Change` enum is the TUI's own form of a message); this is their shape
//! on the wire. Optional fields may be absent, as a TUI from before them sends none.

use serde::{Deserialize, Serialize};

/// The pipeline the TUI's form has open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenPipeline {
    #[serde(rename = "builtin")]
    BuiltIn { id: String },
    Draft,
    Saved { slug: String, name: String, place: String },
}

/// The untitled draft: what it started from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Draft {
    pub from: String,
    pub from_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct TuiState {
    /// The [`PageMessage`] keys this TUI takes.
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
    /// Which TUI this is (`Task::id`): `run` (`qsmxt tui`), `design`, `convert-dicom` or
    /// `convert-nifti`. Additive: absent from an older TUI, which is `run`.
    #[serde(default)]
    pub task: Option<String>,
    /// The task's tabs, in order, as `tab` names them. Additive: absent means every tab.
    #[serde(default)]
    pub tabs: Option<Vec<String>>,
    pub tab: String,
    pub input_mode: String,
    pub bids_dir: String,
    pub output_dir: String,
    pub config_file: String,
    #[serde(default)]
    pub pipeline_open: Option<OpenPipeline>,
    #[serde(default)]
    pub draft: Option<Draft>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct TuiRunStarted {
    pub bids_dir: String,
    pub output_dir: String,
    pub command: String,
    /// The command's words, unquoted.
    #[serde(default)]
    pub args: Option<Vec<String>>,
    /// The page runs it (the TUI leaves).
    #[serde(default)]
    pub in_page: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct TuiMask {
    pub focus: bool,
    pub live: bool,
    pub request: u64,
    pub bids_dir: String,
    pub config_file: String,
    #[serde(default)]
    pub include: Option<Vec<String>>,
    #[serde(default)]
    pub exclude: Option<Vec<String>>,
    #[serde(default)]
    pub mask: Option<Vec<String>>,
    #[serde(default)]
    pub combine: Option<String>,
    #[serde(default)]
    pub refine: Option<Vec<String>>,
    #[serde(default)]
    pub key: Option<String>,
    /// The whole configuration (`qsmxt mask preview`'s `settings`).
    #[serde(default)]
    pub config: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct SavedPipeline {
    pub slug: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub modified: Option<String>,
    pub place: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct TuiPipelines {
    #[serde(default)]
    pub library: Option<String>,
    pub pipelines: Vec<SavedPipeline>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields = nullable))]
pub struct TuiPreview {
    #[serde(default)]
    pub magnitude: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TuiCursor {
    /// `pointer`, `text` or `default`.
    pub cursor: String,
}

/// What the TUI tells its page, tagged by `event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TuiEvent {
    TuiState(TuiState),
    TuiRunStarted(TuiRunStarted),
    TuiCursor(TuiCursor),
    TuiMask(TuiMask),
    TuiPipelines(TuiPipelines),
    TuiPreview(TuiPreview),
}

impl TuiEvent {
    /// Every path in it passed through `f`.
    pub fn map_paths(&mut self, f: &dyn Fn(&str) -> String) {
        let one = |s: &mut String| {
            if !s.is_empty() {
                *s = f(s);
            }
        };
        let opt = |s: &mut Option<String>| {
            if let Some(s) = s.as_mut() {
                *s = f(s);
            }
        };
        match self {
            TuiEvent::TuiState(e) => {
                one(&mut e.bids_dir);
                one(&mut e.output_dir);
                one(&mut e.config_file);
            }
            TuiEvent::TuiRunStarted(e) => {
                one(&mut e.bids_dir);
                one(&mut e.output_dir);
            }
            TuiEvent::TuiMask(e) => {
                one(&mut e.bids_dir);
                one(&mut e.config_file);
            }
            TuiEvent::TuiPreview(e) => {
                opt(&mut e.magnitude);
                opt(&mut e.phase);
            }
            TuiEvent::TuiPipelines(_) | TuiEvent::TuiCursor(_) => {}
        }
    }
}

/// A key that is present, its value possibly null (`Some(None)`); absent is `None` (the default).
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// The Input tab's fields a page sets (`null` clears one).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields))]
pub struct SetFields {
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub bids_dir: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub output_dir: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub config_file: Option<Option<String>>,
}

/// A mask recipe in `--mask`, `--mask-combine` and `--mask-refine`'s grammar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum MaskRecipe {
    One(String),
    Sections(Vec<String>),
    Full {
        #[serde(default)]
        sections: Option<Vec<String>>,
        #[serde(default)]
        combine: Option<String>,
        #[serde(default)]
        refine: Option<Vec<String>>,
    },
}

/// The page's mask viewer, as it tells the TUI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum ViewerState {
    Linked(bool),
    Set {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        busy: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        preview: Option<bool>,
    },
}

/// What a mask preview found (the TUI shows it on its Masking section).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields))]
pub struct MaskStats {
    pub voxels: u64,
    pub volume_ml: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// A conversion the page asks the TUI for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields))]
pub struct ConvertRequest {
    pub from: crate::results::ConvertFrom,
    pub inputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// The page's colour tokens, each `#rrggbb`: the TUI is drawn in them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Theme {
    pub background: String,
    pub surface: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
}

/// What the page asks of the running TUI: any of these keys, applied in the TUI's fixed order.
/// Send only keys `tui_state.capabilities` lists. Paths: data paths, through `process.page`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(optional_fields))]
pub struct PageMessage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_runs: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer: Option<ViewerState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<SetFields>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_config: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_pipeline: Option<String>,
    /// The run filter: exactly these runs, or (null) every run.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "present")]
    pub include: Option<Option<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_mask: Option<MaskRecipe>,
    /// `input`, `pipeline`, `reconstruction`, `variants`, `execution` or `methods`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_pipeline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_draft: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard_draft: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convert: Option<ConvertRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_stats: Option<MaskStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previews: Option<bool>,
}

impl PageMessage {
    /// Every path in it passed through `f` (the Input tab's fields, settings files, a
    /// conversion's inputs and output).
    pub fn map_paths(&mut self, f: &dyn Fn(&str) -> String) {
        let opt = |s: &mut Option<String>| {
            if let Some(s) = s.as_mut() {
                *s = f(s);
            }
        };
        if let Some(set) = self.set.as_mut() {
            for field in [&mut set.bids_dir, &mut set.output_dir, &mut set.config_file] {
                if let Some(Some(s)) = field.as_mut() {
                    *s = f(s);
                }
            }
        }
        opt(&mut self.load_config);
        opt(&mut self.save_config);
        if let Some(c) = self.convert.as_mut() {
            c.inputs.iter_mut().for_each(|i| *i = f(i));
            opt(&mut c.output);
        }
    }
}
