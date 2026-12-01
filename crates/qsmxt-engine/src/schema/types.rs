//! The schema's public types: where a setting sits (tabs and sections), its level, value type,
//! options and the [`Setting`] itself, as front ends receive them.

use serde::Serialize;
use serde_json::Value;

use crate::store::Item;

/// A tab of the settings, as the TUI lays them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tab {
    Input,
    Preprocessing,
    Qsm,
    Separation,
    Outputs,
}

impl Tab {
    /// Every tab with settings, in order.
    pub const ALL: [Tab; 5] = [Tab::Input, Tab::Preprocessing, Tab::Qsm, Tab::Separation, Tab::Outputs];

    /// The tab's title.
    pub fn label(self) -> &'static str {
        match self {
            Tab::Input => "Input",
            Tab::Preprocessing => "Preprocessing",
            Tab::Qsm => "QSM",
            Tab::Separation => "χ-separation",
            Tab::Outputs => "Other outputs",
        }
    }
}

/// Where a setting is shown: a sub-tab, or the whole tab for the tabs that have no sub-tabs
/// (Input, χ-separation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Section {
    Input,
    Geometry,
    Masking,
    Motion,
    FieldMap,
    Background,
    Inversion,
    MultiOrientation,
    Reference,
    Separation,
    Magnitude,
    SwiSmwi,
    Relaxometry,
    Segmentation,
    Export,
}

impl Section {
    /// Every section, in order.
    pub const ALL: [Section; 15] = [
        Section::Input, Section::Geometry, Section::Masking, Section::Motion, Section::FieldMap,
        Section::Background, Section::Inversion, Section::MultiOrientation, Section::Reference,
        Section::Separation, Section::Magnitude, Section::SwiSmwi, Section::Relaxometry, Section::Segmentation,
        Section::Export,
    ];

    /// The tab the section is on.
    pub fn tab(self) -> Tab {
        use Section::*;
        match self {
            Input => Tab::Input,
            Geometry | Masking | Motion => Tab::Preprocessing,
            FieldMap | Background | Inversion | MultiOrientation | Reference => Tab::Qsm,
            Separation => Tab::Separation,
            Magnitude | SwiSmwi | Relaxometry | Segmentation | Export => Tab::Outputs,
        }
    }

    /// The sub-tab's title.
    pub fn label(self) -> &'static str {
        use Section::*;
        match self {
            Input => "Input",
            Geometry => "Geometry",
            Masking => "Masking",
            Motion => "Motion",
            FieldMap => "Field map",
            Background => "Background",
            Inversion => "Inversion",
            MultiOrientation => "Multi-orientation",
            Reference => "Reference",
            Separation => "χ-separation",
            Magnitude => "Magnitude",
            SwiSmwi => "SWI/SMWI",
            Relaxometry => "Relaxometry",
            Segmentation => "Segmentation",
            Export => "Export",
        }
    }
}

/// Whether a setting is shown in a basic view, or only with every setting shown.
///
/// Basic settings are the choices a user makes: whether a step runs, which method and which
/// variant of it (HEIDI, MEDI+0), the inputs supplied instead of computed, and the outputs.
/// Advanced ones tune how a method runs: iterations, tolerances, weights, radii, padding,
/// precision. A basic view still shows an advanced setting that is changed or flagged
/// ([`regular_view`](super::regular_view)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Basic,
    Advanced,
}

/// One choice of an enumerated setting.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EnumOption {
    /// The value as it is written in the config.
    pub value: Value,
    /// How the option is named in the TUI (usually the `qsmxt run` value).
    pub label: &'static str,
    /// Its display name: short, as the method is written ("V-SHARP", "iLSQR").
    pub name: String,
    /// What it does, without its link.
    pub help: String,
    /// A reference for it (a DOI link, or the method's page), when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The TUI's help for it, without its link (which also names the default).
    #[serde(skip)]
    pub tui_help: String,
}

/// One choice of an echo reference (a named echo, or any echo by its number) or of an echo time
/// (a named echo time, or a time of the user's).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EchoOption {
    #[serde(flatten)]
    pub option: EnumOption,
    #[serde(flatten)]
    pub kind: EchoKind,
}

/// What an echo-reference or echo-time choice stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum EchoKind {
    /// The option's own value (`"first"`).
    Named,
    /// Any echo by number, counted from `min`: the setting's value is the number as a string
    /// (`"3"`). The option's value is the number the choice starts at.
    EchoNumber { min: u32 },
    /// An echo time the user gives: the setting's value is `{ "seconds": s }`, edited in the
    /// value row in milliseconds (as the command line takes it). The option's value is that
    /// shape with no time, `{ "seconds": null }`.
    Time,
}

/// What kind of value a setting holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ValueType {
    Bool,
    Int,
    Float,
    /// Three integers, `[x, y, z]`.
    IntVec3,
    /// Three numbers, `[x, y, z]`.
    FloatVec3,
    /// One integer or more, `[a, b, ...]` (N4's iterations at each fitting level).
    IntList,
    Text,
    Enum { options: Vec<EnumOption> },
    /// An echo to align onto: a named echo, or any echo by its number (see [`EchoKind`]).
    EchoReference { options: Vec<EchoOption> },
    /// The echo time a method converts the field to phase at: a named echo time (`"first"`,
    /// `"sum"`), or a time the user gives (see [`EchoKind::Time`]).
    EchoTime { options: Vec<EchoOption> },
    /// A number (in the setting's `units`, within its range), or one of the named `options`
    /// (`"echo-spacing"`): DECOMPOSE's χ bound.
    NumberOrChoice { options: Vec<EnumOption> },
    /// A mask recipe: a list of mask sections (`masking.sections` in the config). Edited with a
    /// mask builder rather than a field.
    MaskSections,
    /// A list of mask refinement steps.
    MaskOps,
}

impl ValueType {
    /// The choices of an enum, echo-reference, echo-time or number-or-choice setting (none for
    /// other types).
    pub fn options(&self) -> Vec<&EnumOption> {
        match self {
            ValueType::Enum { options } | ValueType::NumberOrChoice { options } => options.iter().collect(),
            ValueType::EchoReference { options } | ValueType::EchoTime { options } => {
                options.iter().map(|o| &o.option).collect()
            }
            _ => vec![],
        }
    }
}

/// One user-facing setting.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Setting {
    /// Where the value lives in the config, dot-separated (`bg_removal.vsharp.max_radius`).
    pub path: &'static str,
    /// The TUI's label: short, to fit its column.
    pub label: &'static str,
    /// The label in full, without units, for a front end with room for it.
    pub full_label: &'static str,
    /// What the setting belongs to, for telling apart settings with the same label in one
    /// section: the method whose parameter it is ("PDF", "LBV"). Absent for a setting that is
    /// not one method's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<&'static str>,
    /// What it does. It does not name the default or the units, which are given separately.
    pub help: &'static str,
    /// For a setting shown as a checkbox with a value under it (`off` is set): the value's own
    /// label and help.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_label: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_help: Option<&'static str>,
    /// The TUI's help for the setting (its row's), and its value row's label and help.
    #[serde(skip)]
    pub tui_help: &'static str,
    #[serde(skip)]
    pub tui_value: Option<(&'static str, &'static str)>,
    #[serde(flatten)]
    pub value_type: ValueType,
    /// Whether the value may be `null` (unset: the setting's own fallback, given in its help).
    pub optional: bool,
    /// The value that turns the setting off, for a setting shown as a checkbox with a value.
    /// Absent for other settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub units: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// Whether `min` itself is outside the range (the value must be greater than it).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub exclusive_min: bool,
    /// Whether `max` itself is outside the range.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub exclusive_max: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// QSMxT's default.
    pub default: Value,
    /// The default in the browser: QSMxT's, except where the browser profile
    /// ([`PipelineConfig::browser`](crate::config::PipelineConfig::browser)) changes it to fit the browser's memory.
    pub browser_default: Value,
    pub level: Level,
    pub tab: Tab,
    /// The setting's own section: where a front end that shows each setting once shows it.
    pub section: Section,
    /// Other sections the setting also bears on, where the TUI repeats it. It is one value
    /// wherever it shows, so a front end may show a reference to it there instead.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also_in: Vec<Section>,
    /// Position in the TUI's order, across all settings.
    pub order: usize,
    /// The setting this one is listed under (whose value decides whether it applies).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<&'static str>,
    /// The `qsmxt run` option that sets it, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_flag: Option<&'static str>,
    /// How a browser front end offers it.
    pub browser: Browser,
    /// For a [`Browser::SuppliedFile`] setting: the item the supplied file fills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    /// For a [`Browser::SuppliedFile`] setting: its help, for the file input a browser shows in
    /// place of the setting's text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_help: Option<&'static str>,
}

/// How a browser front end offers a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Browser {
    /// As any other setting.
    Available,
    /// A map the user supplies instead of one the run computes or finds in a BIDS derivatives
    /// directory: the front end shows a file input, adds the file to the run's store, and sets
    /// the setting to [`BROWSER_SUPPLIED_TOOL`](super::BROWSER_SUPPLIED_TOOL).
    SuppliedFile,
    /// Not offered in the browser yet.
    Unavailable,
}
