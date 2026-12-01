//! A description of every user-facing setting, for front ends that render settings rather than
//! restate them.
//!
//! [`schema`] lists each setting of [`PipelineConfig`] a user can change: its config path (e.g.
//! `bg_removal.vsharp.max_radius`), labels and help, value type, units and range, QSMxT's default
//! and the browser's ([`PipelineConfig::browser`]), level (basic or advanced), where it sits (the
//! TUI's tabs and sub-tabs, in the TUI's order), the setting it belongs under, and its
//! `qsmxt run` option. [`settings_view`] says which settings apply to a given config, which of
//! them another setting forces on, and what is wrong with each value. [`mask_schema`] describes
//! the parts of a mask recipe.
//!
//! Each setting has the TUI's short label (`label`) and a full one for front ends with more room
//! (`full_label`), plus a `context` (the method it belongs to) where the label alone could be
//! another setting's. `help` is worded for any front end: it does not name the default or repeat
//! the units, which the schema carries. The TUI's own help and visibility are checked against the
//! schema by the TUI's tests.
//!
//! The schema is static data plus two functions of a config, so it serialises to JSON
//! ([`schema_json`]) for front ends in other languages. Values are read and written by path with
//! [`get`] and [`set`], through the config's own serde form, so a path that round-trips here is
//! one the TOML config accepts.

pub mod aliases;
pub mod cli;
pub mod cli_apply;
pub mod mask;
mod ranges;
mod regular;
mod table;
mod types;
mod view;
#[cfg(test)]
mod default_wording_tests;

use serde::Serialize;
use serde_json::Value;

use crate::config::PipelineConfig;
use crate::store::Item;

pub use mask::{mask_schema, MaskSchema};
pub use ranges::check_ranges;
pub(crate) use ranges::{out_of_range, range_words};
pub use regular::{baseline, regular_view};
pub use types::{Browser, EchoKind, EchoOption, EnumOption, Level, Section, Setting, Tab, ValueType};
pub use view::{prune_hidden, settings_view, visible_settings, SettingView, ViewFacts};

/// The derivatives "tool" a browser run names its supplied files by, so the generated command
/// reads them from `<bids>/derivatives/qsmbly/` when the run is repeated with QSMxT.
pub const BROWSER_SUPPLIED_TOOL: &str = "qsmbly";

/// Config leaves that are deliberately not in the schema, with why.
pub const NOT_IN_SCHEMA: &[(&str, &str)] = &[
    ("description", "a free-text note saved with the config, not a setting"),
    ("schema_version", "the settings-file layout the config was written with (crate::migrate), not a setting"),
    ("bet.fractional_intensity", "set per BET step in the mask recipe (masking.sections); this is the --bet-fractional-intensity override applied to every step"),
    ("bet.voxel_scale", "set per BET step in the mask recipe (masking.sections); this is the --bet-voxel-scale override applied to every step"),
    ("inversion.tikhonov.reg", "config file only: no qsmxt run option or TUI row"),
    ("inversion.amp_pe.b0", "config file only: no qsmxt run option or TUI row"),
    ("inversion.amp_pe.gyro_ratio", "config file only: no qsmxt run option or TUI row"),
];

// ─── The table's building blocks ───

/// How a table entry's value is typed: [`ValueType`] before defaults are filled in.
pub(crate) enum Ty {
    Bool,
    Int,
    Float,
    IntVec3,
    FloatVec3,
    IntList,
    Text,
    Enum(Vec<Opt>),
    EchoReference(Vec<Opt>),
    /// The named echo times, then a time of the user's ([`EchoKind::Time`]).
    EchoTime,
    /// A number, or one of these named choices ([`ValueType::NumberOrChoice`]).
    NumberOr(Vec<Opt>),
    /// The SynthSeg regions ([`crate::regions::REGIONS`]).
    Regions,
    MaskSections,
    MaskOps,
}

/// An option of a table entry: value, TUI label, display name and the TUI's help.
pub(crate) type Opt = (Value, &'static str, &'static str, &'static str);

/// A table entry.
pub(crate) struct Def {
    path: &'static str,
    section: Section,
    label: &'static str,
    help: &'static str,
    ty: Ty,
    value: Option<(&'static str, &'static str)>,
    /// The full label, where it is not `label`.
    full: Option<&'static str>,
    /// The front-end help, where it is not the TUI's `help`.
    gui_help: Option<&'static str>,
    /// The value row's front-end label and help, where they are not the TUI's.
    gui_value: Option<(&'static str, &'static str)>,
    /// Options' front-end help, by value, where it is not the TUI's ([`Def::gui_option`]).
    gui_options: Vec<(&'static str, &'static str)>,
    context: Option<&'static str>,
    item: Option<Item>,
    browser_help: Option<&'static str>,
    basic: bool,
    units: Option<&'static str>,
    min: Option<f64>,
    max: Option<f64>,
    exclusive_min: bool,
    exclusive_max: bool,
    off: Option<Value>,
    optional: bool,
    flag: Option<&'static str>,
    parent: Option<&'static str>,
    also: &'static [Section],
    browser: Browser,
    when: Option<fn(&view::Ctx) -> bool>,
    /// The method choice this is a parameter of ([`Def::of`]).
    of: Option<Of>,
    /// The flag's wording and parsing where its type does not imply them ([`cli`]).
    cli: cli::FlagSpec,
}

pub(crate) fn d(path: &'static str, section: Section, label: &'static str, help: &'static str, ty: Ty) -> Def {
    Def {
        path, section, label, help, ty, value: None, full: None, gui_help: None, gui_value: None, gui_options: Vec::new(), context: None,
        item: None, browser_help: None, basic: false, units: None, min: None, max: None, exclusive_min: false, exclusive_max: false,
        off: None, optional: false, flag: None, parent: None, also: &[], browser: Browser::Available, when: None,
        of: None, cli: Default::default(),
    }
}

/// A method choice whose methods have parameters of their own, named after the method in their
/// path: `inversion.rts.pad` is a parameter of `rts`, `bg_removal.pdf.tol` of `pdf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Of {
    /// The QSM inversion.
    Inversion,
    /// The QSM inversion, or QSMART's inner inversion.
    InversionOrQsmart,
    /// The background field removal.
    Background,
    /// The χ-separation.
    Separation,
}

impl Of {
    /// The choice's setting.
    fn choice(self) -> &'static str {
        match self {
            Of::Inversion | Of::InversionOrQsmart => "inversion.algorithm",
            Of::Background => "bg_removal.algorithm",
            Of::Separation => "separation.algorithm",
        }
    }

    /// Whether `method` is the one chosen.
    fn chosen(self, x: &view::Ctx, method: &str) -> bool {
        match self {
            Of::Inversion => x.inv(method),
            Of::InversionOrQsmart => x.inv(method) || x.qsmart_inner(method),
            Of::Background => x.bf(method),
            Of::Separation => x.sep(method),
        }
    }
}

impl Def {
    /// Whether the method this is a parameter of is the one chosen ([`Def::of`]).
    pub(crate) fn method_chosen(&self, x: &view::Ctx) -> bool {
        self.of.is_none_or(|of| of.chosen(x, &self.path.split('.').nth(1).expect("a method's parameter").replace('_', "-")))
    }
}

pub(crate) fn o(value: impl Into<Value>, label: &'static str, name: &'static str, help: &'static str) -> Opt {
    (value.into(), label, name, help)
}

impl Def {
    fn value(mut self, label: &'static str, help: &'static str) -> Self { self.value = Some((label, help)); self }
    /// The label in full (default: the TUI's label).
    fn full(mut self, label: &'static str) -> Self { self.full = Some(label); self }
    /// Help for any front end, where the TUI's names the default, repeats the units, or is
    /// missing.
    fn gui(mut self, help: &'static str) -> Self { self.gui_help = Some(help); self }
    /// The value row's label and help for any front end, where the TUI's differ.
    fn gui_value(mut self, label: &'static str, help: &'static str) -> Self { self.gui_value = Some((label, help)); self }
    /// An option's help for any front end, where the TUI's carries what a front end shows
    /// elsewhere: a citation (the option's link, the docs' citation column and the methods text
    /// give it), or that a network's weights are downloaded. Its link, if any, is kept.
    fn gui_option(mut self, value: &'static str, help: &'static str) -> Self { self.gui_options.push((value, help)); self }
    /// What the setting belongs to, where it is not the method its path names (see
    /// [`context_of`]).
    fn context(mut self, c: &'static str) -> Self { self.context = Some(c); self }
    fn basic(mut self) -> Self { self.basic = true; self }
    fn units(mut self, u: &'static str) -> Self { self.units = Some(u); self }
    fn min(mut self, v: f64) -> Self { self.min = Some(v); self }
    fn max(mut self, v: f64) -> Self { self.max = Some(v); self }
    /// Greater than `v` (exclusive minimum).
    fn above(mut self, v: f64) -> Self { self.min = Some(v); self.exclusive_min = true; self }
    /// Less than `v` (exclusive maximum).
    fn below(mut self, v: f64) -> Self { self.max = Some(v); self.exclusive_max = true; self }
    fn off(mut self, v: Value) -> Self { self.optional |= v.is_null(); self.off = Some(v); self }
    fn optional(mut self) -> Self { self.optional = true; self }
    fn flag(mut self, f: &'static str) -> Self { self.flag = Some(f); self }
    fn parent(mut self, p: &'static str) -> Self { self.parent = Some(p); self }
    fn also(mut self, s: &'static [Section]) -> Self { self.also = s; self }
    /// Supplied as a file in the browser, filling `item`, with the file input's help.
    fn supplied_file(mut self, item: Item, help: &'static str) -> Self {
        self.browser = Browser::SuppliedFile;
        self.item = Some(item);
        self.browser_help = Some(help);
        self
    }
    fn unavailable_in_browser(mut self) -> Self { self.browser = Browser::Unavailable; self }
    fn when(mut self, f: fn(&view::Ctx) -> bool) -> Self { self.when = Some(f); self }
    /// A parameter of the method its path names, under `of`'s choice: listed under that choice
    /// and shown while the method is chosen.
    fn of(mut self, of: Of) -> Self { self.parent = Some(of.choice()); self.of = Some(of); self }
}

/// Split a trailing link off an option's help: "… — https://doi.org/x" → ("…", link).
fn split_link(help: &str) -> (String, Option<String>) {
    match help.find("https://") {
        Some(i) => {
            let url = help[i..].trim().trim_end_matches('.').to_string();
            let text = help[..i].trim_end().trim_end_matches(['—', '-', ':']).trim_end().to_string();
            (text, Some(url))
        }
        None => (help.to_string(), None),
    }
}

fn options(opts: &[Opt], gui: &[(&'static str, &'static str)]) -> Vec<EnumOption> {
    for (v, _) in gui {
        assert!(opts.iter().any(|(value, ..)| value.as_str() == Some(v)), "front-end help for {v:?}, which is not an option");
    }
    opts.iter()
        .map(|(value, label, name, help)| {
            let (tui_help, url) = split_link(help);
            let help = match gui.iter().find(|(v, _)| value.as_str() == Some(v)) {
                Some((_, h)) => h.to_string(),
                // The schema carries the default; an option's help need not say it is one.
                None => tui_help.replace(" (default)", ""),
            };
            EnumOption { value: value.clone(), label, name: name.to_string(), help, url, tui_help }
        })
        .collect()
}

/// An echo reference's options: the one whose value is a number stands for any echo number.
fn echo_options(opts: &[Opt]) -> Vec<EchoOption> {
    options(opts, &[])
        .into_iter()
        .map(|option| {
            let kind = match option.value.as_str().and_then(|v| v.parse::<u32>().ok()) {
                Some(min) => EchoKind::EchoNumber { min },
                None => EchoKind::Named,
            };
            EchoOption { option, kind }
        })
        .collect()
}

/// An echo time's options: the named echo times ([`crate::EchoTimeChoice::NAMED`]), then a time
/// the user gives.
fn echo_time_options() -> Vec<EchoOption> {
    use crate::EchoTimeChoice as E;
    let named = E::NAMED.map(|c| {
        let (label, name, help) = match c {
            E::First => ("first", "First echo time", "The first echo time, TE1"),
            E::Last => ("last", "Last echo time", "The last echo time"),
            E::Spacing => ("spacing", "Echo spacing", "The echo spacing, TE2 − TE1 (the echo time for one echo)"),
            E::Sum => ("sum", "Sum of echo times", "The sum of the echo times: the phase summed over the echoes"),
            E::Seconds(_) => unreachable!("not a named echo time"),
        };
        (serde_json::to_value(c).expect("an echo time serialises"), label, name, help)
    });
    let time = (serde_json::json!({ "seconds": null }), "ms", "Echo time", "A given echo time (Echo time)");
    options(&[named.as_slice(), &[time]].concat(), &[])
        .into_iter()
        .map(|option| {
            let kind = if option.value.is_object() { EchoKind::Time } else { EchoKind::Named };
            EchoOption { option, kind }
        })
        .collect()
}

/// The method a setting's path names, as its parent's option names it: `bg_removal.pdf.tol`
/// under `bg_removal.algorithm` is PDF's. Walks up the parents to the first choice with an
/// option named like the path's middle part.
fn context_of(d: &Def, defs: &[Def]) -> Option<&'static str> {
    let parts: Vec<&str> = d.path.split('.').collect();
    let [_, method, _] = parts[..] else { return None };
    let method = method.replace('_', "-");
    let mut parent = d.parent;
    while let Some(p) = parent {
        let pd = defs.iter().find(|x| x.path == p)?;
        if let Ty::Enum(opts) = &pd.ty {
            if let Some((_, _, name, _)) = opts.iter().find(|(v, ..)| v.as_str() == Some(&method)) {
                return Some(name);
            }
        }
        parent = pd.parent;
    }
    None
}

/// The reference regions as options: the same help the TUI's reference picker gives them.
fn region_options() -> Vec<EnumOption> {
    crate::regions::REGIONS
        .iter()
        .map(|r| {
            let ids = r.ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            let help = region_help(&r.label, r.ids.len(), &ids, r.v2_only);
            let mut name = r.label.clone();
            if let Some(first) = name.get(..1) {
                name = first.to_uppercase() + &name[1..];
            }
            EnumOption { value: Value::from(r.slug), label: r.slug, name, tui_help: help.clone(), help, url: None }
        })
        .collect()
}

/// The help of a reference region, as the TUI's reference picker words it.
pub fn region_help(label: &str, n_ids: usize, ids: &str, v2_only: bool) -> String {
    format!(
        "Reference χ to the mean of the {} (FreeSurfer {} {}){}. Requires Segmentation",
        label,
        if n_ids == 1 { "label" } else { "labels" },
        ids,
        if v2_only { " — needs --synthseg-version v2" } else { "" },
    )
}

/// The settings table, built once. It is a constant of the build: nothing in it reads the
/// environment, the files on disk or anything else that can change while the program runs.
pub(crate) fn defs() -> &'static [Def] {
    static DEFS: std::sync::LazyLock<Vec<Def>> = std::sync::LazyLock::new(table::table);
    &DEFS
}

/// Every user-facing setting, in the TUI's order, built once: like [`defs`], it is a constant of
/// the build (its defaults are those of [`PipelineConfig::default`] and
/// [`PipelineConfig::browser`], which read nothing at run time). Command generation, the settings
/// view and range checks read it on every call, and rebuilding it each time was most of their cost.
pub fn settings() -> &'static [Setting] {
    static SETTINGS: std::sync::LazyLock<Vec<Setting>> = std::sync::LazyLock::new(build_schema);
    &SETTINGS
}

/// Every user-facing setting, in the TUI's order: an owned copy of [`settings`].
pub fn schema() -> Vec<Setting> {
    settings().to_vec()
}

fn build_schema() -> Vec<Setting> {
    let native = serde_json::to_value(PipelineConfig::default()).expect("the default config serialises");
    let browser = serde_json::to_value(PipelineConfig::browser()).expect("the browser config serialises");
    let defs = defs();
    let contexts: Vec<Option<&'static str>> = defs.iter().map(|d| d.context.or_else(|| context_of(d, defs))).collect();
    defs.iter()
        .zip(contexts)
        .enumerate()
        .map(|(order, (d, context))| {
            let value_type = match &d.ty {
                Ty::Bool => ValueType::Bool,
                Ty::Int => ValueType::Int,
                Ty::Float => ValueType::Float,
                Ty::IntVec3 => ValueType::IntVec3,
                Ty::IntList => ValueType::IntList,
                Ty::FloatVec3 => ValueType::FloatVec3,
                Ty::Text => ValueType::Text,
                Ty::Enum(o) => ValueType::Enum { options: options(o, &d.gui_options) },
                Ty::EchoReference(o) => ValueType::EchoReference { options: echo_options(o) },
                Ty::EchoTime => ValueType::EchoTime { options: echo_time_options() },
                Ty::NumberOr(o) => ValueType::NumberOrChoice { options: options(o, &d.gui_options) },
                Ty::Regions => ValueType::Enum { options: region_options() },
                Ty::MaskSections => ValueType::MaskSections,
                Ty::MaskOps => ValueType::MaskOps,
            };
            assert!(d.gui_options.is_empty() || matches!(d.ty, Ty::Enum(_) | Ty::NumberOr(_)), "{}: front-end option help for a setting without options", d.path);
            let step = matches!(d.ty, Ty::Int | Ty::IntVec3 | Ty::IntList).then_some(1.0);
            Setting {
                path: d.path,
                label: d.label,
                full_label: d.full.unwrap_or(d.label),
                context,
                help: d.gui_help.unwrap_or(d.help),
                value_label: d.gui_value.or(d.value).map(|v| v.0),
                value_help: d.gui_value.or(d.value).map(|v| v.1),
                tui_help: d.help,
                tui_value: d.value,
                value_type,
                optional: d.optional,
                off: d.off.clone(),
                units: d.units,
                min: d.min,
                max: d.max,
                exclusive_min: d.exclusive_min,
                exclusive_max: d.exclusive_max,
                step,
                default: lookup(&native, d.path).cloned().unwrap_or(Value::Null),
                browser_default: lookup(&browser, d.path).cloned().unwrap_or(Value::Null),
                level: if d.basic { Level::Basic } else { Level::Advanced },
                tab: d.section.tab(),
                section: d.section,
                also_in: d.also.to_vec(),
                order,
                parent: d.parent,
                cli_flag: d.flag,
                browser: d.browser,
                item: d.item,
                browser_help: d.browser_help,
            }
        })
        .collect()
}

/// [`schema`] as JSON: `{ "tabs": [...], "sections": [...], "settings": [...], "mask": {...} }`,
/// the tab and section entries giving each one's id, title and (for sections) tab, and `mask`
/// the parts of a mask recipe ([`mask_schema`]).
pub fn schema_json() -> String {
    #[derive(Serialize)]
    struct TabEntry { id: Tab, label: &'static str }
    #[derive(Serialize)]
    struct SectionEntry { id: Section, label: &'static str, tab: Tab }
    #[derive(Serialize)]
    struct Doc { tabs: Vec<TabEntry>, sections: Vec<SectionEntry>, settings: Vec<Setting>, mask: MaskSchema }
    let doc = Doc {
        tabs: Tab::ALL.iter().map(|&t| TabEntry { id: t, label: t.label() }).collect(),
        sections: Section::ALL.iter().map(|&s| SectionEntry { id: s, label: s.label(), tab: s.tab() }).collect(),
        settings: settings().to_vec(),
        mask: mask_schema(),
    };
    serde_json::to_string(&doc).expect("the schema serialises")
}

/// The setting at `path`.
pub fn setting(path: &str) -> Option<Setting> {
    settings().iter().find(|s| s.path == path).cloned()
}

fn lookup<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |v, k| v.get(k))
}

/// The value at `path` in `config`, as it is written in the config (`null` for an unset
/// optional value); `None` if the config has no such path.
pub fn get(config: &PipelineConfig, path: &str) -> Option<Value> {
    let v = serde_json::to_value(config).ok()?;
    let (parent, key) = path.rsplit_once('.').unwrap_or(("", path));
    let obj = if parent.is_empty() { Some(&v) } else { lookup(&v, parent) }?;
    match obj.as_object()?.get(key) {
        Some(value) => Some(value.clone()),
        // An unset optional value is left out of the serialised config: a setting the schema
        // knows reads as unset, any other name as no setting (a typo in the last part).
        None => defs().iter().any(|d| d.path == path).then_some(Value::Null),
    }
}

/// Set the value at `path` in `config`. The change goes through the config's own
/// deserialisation, so a value the config file would reject is rejected here, and `config` is
/// left as it was.
pub fn set(config: &mut PipelineConfig, path: &str, value: Value) -> Result<(), String> {
    let mut v = serde_json::to_value(&*config).map_err(|e| e.to_string())?;
    let (parent, key) = path.rsplit_once('.').unwrap_or(("", path));
    let mut obj = &mut v;
    for k in parent.split('.').filter(|k| !k.is_empty()) {
        obj = obj.get_mut(k).ok_or_else(|| format!("no setting {path}"))?;
    }
    let map = obj.as_object_mut().ok_or_else(|| format!("no setting {path}"))?;
    // An unset optional value is left out of the serialised config, so a missing key is only an
    // unknown one when the schema does not know it either (serde would ignore it silently).
    if !map.contains_key(key) && !defs().iter().any(|d| d.path == path) {
        return Err(format!("no setting {path}"));
    }
    map.insert(key.to_string(), value);
    *config = serde_json::from_value(v).map_err(|e| format!("{path}: {e}"))?;
    Ok(())
}
