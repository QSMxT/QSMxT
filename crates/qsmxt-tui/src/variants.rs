//! The Variants tab's sweep: the axes, the pipelines also run, and what they expand to
//! ([`qsmxt_engine::sweep`], as `qsmxt run --sweep-file` expands them).
//!
//! - **The base** is the Reconstruction form: the sweep varies only its axes' settings on it, and
//!   nothing else is changed for a variant (P3).
//! - **Axes** are list axes, crossed with each other. A setting a variant's plan does not read
//!   (TV's λ beside RTS) makes variants that compute the same thing: the list shows them dimmed as
//!   duplicates, and the run computes each once ([`qsmxt_engine::sweep::dedupe`]).
//! - **Also run** lists every pipeline, ticked or not, to run as a variant of its own
//!   ([`also`]); each is kept and passed by its id, never by the name shown.
//! - **Excluding** a variant writes an `[[exclude]]` of its axis values; a variant given its own
//!   settings in the advice pop-up becomes an explicit `[[variant]]` of its own.
//! - The state is plain data ([`VariantsState`] serialises), so the last session keeps it and a
//!   front end driving the TUI can mirror it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use qsmxt_engine::schema::{self, ValueType};
use qsmxt_engine::sweep::{self, Axis, AxisValue, ExplicitVariant, SweepSpec, SweepVariant};
use qsmxt_engine::PipelineConfig;

use super::app::App;

/// One axis: a setting by registry path, and its values as the config takes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxisEntry {
    pub key: String,
    pub values: Vec<Value>,
}

/// The Variants tab's sweep and where the user is in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VariantsState {
    /// The sweep's name (its variants' prefix and its file); with no axes, the variant the run's
    /// results are kept as (empty: as the Pipeline tab has it).
    pub name: String,
    pub axes: Vec<AxisEntry>,
    /// Saved or built-in pipelines run as variants of their own, by id (a built-in's id, a custom
    /// pipeline's slug).
    pub also_run: Vec<String>,
    /// The combinations left out, by axis values.
    pub exclude: Vec<BTreeMap<String, Value>>,
    /// A variant's own settings on top of its axis values (from its advice pop-up), by slug.
    pub overrides: BTreeMap<String, BTreeMap<String, Value>>,
    /// Drop the variants the data cannot run rather than refuse the sweep (`--skip-invalid`).
    pub skip_invalid: bool,
    /// The most variants the sweep may have (`--max-variants`; none: 32).
    pub max_variants: Option<usize>,
    /// Replace results made with other settings (`--replace-variants`, or `--replace` for one
    /// variant): set by the run's question.
    #[serde(skip)]
    pub replace: bool,
    /// The focused row ([`App::variant_rows`]).
    #[serde(skip)]
    pub focus: usize,
    /// The row's text being typed (the name, or the most variants), with its cursor.
    #[serde(skip)]
    pub editing: Option<(String, usize)>,
    /// The sweep shown on the Methods tab: 0 the base, 1 the sweep, then each variant run.
    #[serde(skip)]
    pub methods_pick: usize,
    /// The F5 summary was accepted: the next F5 runs.
    #[serde(skip)]
    pub confirmed: bool,
    /// `S`: the name being typed is saved under once it is entered.
    #[serde(skip)]
    pub save_after: bool,
    /// What the F5 summary's first button does besides running.
    #[serde(skip)]
    pub pending: Option<crate::app::SweepRun>,
    /// Where saved sweeps go, when not the user's folder (tests).
    #[serde(skip)]
    pub dir: Option<PathBuf>,
    /// The last listing, by what it was worked out from.
    #[serde(skip)]
    cache: RefCell<Option<(String, std::rc::Rc<Listing>)>>,
}

/// Where a variant of the listing stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Listed {
    /// It runs.
    Run,
    /// Left out (`Space`).
    Excluded,
    /// Computes the same as the variant named: run once, as that one.
    Duplicate(String),
    /// The scan cannot run it: why.
    Refused(String),
}

/// One variant of the listing.
#[derive(Debug, Clone)]
pub struct ListedVariant {
    pub slug: String,
    pub axis_values: Vec<(String, Value)>,
    /// Which "Also run" pipeline it is, if one.
    pub also: Option<usize>,
    pub config: PipelineConfig,
    /// What it changes from the base, most telling first: the pipeline it runs, or its axis
    /// values, then its other differences.
    pub differs: Vec<String>,
    /// Its estimated peak memory on the scan the tab plans on.
    pub peak: u64,
    /// planned, done, running, failed…, or "other settings" (results to replace).
    pub status: String,
    pub state: Listed,
    /// The rules it departs from that offer a change (⚑).
    pub advice: usize,
}

/// What the sweep expands to now.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    pub variants: Vec<ListedVariant>,
    /// What cannot be expanded (a value a setting refuses, two variants of one name).
    pub problems: Vec<String>,
    /// The scan it was worked out on ("sub-1_…", or a typical scan).
    pub scan: String,
    /// The pipelines the "Also run" list offers.
    pub candidates: Vec<Candidate>,
}

impl Listing {
    /// The variants that run.
    pub fn running(&self) -> impl Iterator<Item = &ListedVariant> {
        self.variants.iter().filter(|v| v.state == Listed::Run)
    }

    /// The largest peak among the variants that run.
    pub fn peak(&self) -> u64 {
        self.running().map(|v| v.peak).max().unwrap_or(0)
    }
}

/// The text a value is shown as: an option's name, else the value.
pub fn value_name(path: &str, value: &Value) -> String {
    let option = schema::setting(path).and_then(|s| s.value_type.options().into_iter()
        .find(|o| o.value == *value).map(|o| o.name.clone()));
    option.unwrap_or_else(|| match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        other => other.to_string(),
    })
}

/// The text a value is given as on the command line (`--sweep qsm-algorithm=rts,tv`).
fn value_word(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A setting's name on the tab: its label, with its section where the label alone is ambiguous.
pub fn axis_label(path: &str) -> String {
    if path == sweep::PIPELINE_AXIS {
        return "Pipeline".into();
    }
    schema::setting(path).map_or_else(|| path.to_string(), |s| s.full_label.to_string())
}

/// Whether a setting can be an axis: a choice, a switch, a number or text.
pub fn sweepable(path: &str) -> bool {
    schema::setting(path).is_some_and(|s| matches!(s.value_type,
        ValueType::Bool | ValueType::Int | ValueType::Float | ValueType::Text | ValueType::Enum { .. } | ValueType::NumberOrChoice { .. }))
}

impl VariantsState {
    /// Whether the tab runs a sweep (any axis or pipeline also run) rather than one variant.
    pub fn sweeping(&self) -> bool {
        !self.axes.is_empty() || !self.also_run.is_empty()
    }

    /// The sweep's name: as typed, else `sweep`.
    pub fn sweep_name(&self) -> String {
        let n = self.name.trim();
        if n.is_empty() { "sweep".into() } else { n.to_string() }
    }

    /// The axis of `path`, if there is one.
    pub fn axis(&self, path: &str) -> Option<&AxisEntry> {
        self.axes.iter().find(|a| a.key == path)
    }

    /// Set the axis of `path` to `values`, where it is (or last, for a new one); no values
    /// removes it.
    pub fn set_axis(&mut self, path: &str, values: Vec<Value>) {
        match (self.axes.iter().position(|a| a.key == path), values.is_empty()) {
            (Some(i), true) => { self.axes.remove(i); }
            (Some(i), false) => self.axes[i].values = values,
            (None, false) => self.axes.push(AxisEntry { key: path.to_string(), values }),
            (None, true) => {}
        }
        self.confirmed = false;
    }

    /// The sweep as the tab lists it: the axes and the pipelines also run, nothing left out.
    fn listing_spec(&self) -> SweepSpec {
        SweepSpec {
            name: self.sweep_name(),
            axes: self.axes.iter().map(|a| Axis {
                key: a.key.clone(), values: a.values.iter().map(|v| AxisValue { value: v.clone(), axes: vec![] }).collect(),
            }).collect(),
            variants: self.also_run.iter().map(|p| ExplicitVariant { pipeline: Some(p.clone()), ..Default::default() }).collect(),
            max_variants: self.max_variants.unwrap_or(sweep::MAX_VARIANTS),
            skip_invalid: self.skip_invalid,
            ..Default::default()
        }
    }

    /// The sweep as it is run and saved: the listing's, with the combinations left out, and each
    /// variant with settings of its own given as an explicit variant under its own name (its
    /// combination left out).
    pub fn spec(&self, listing: &Listing) -> SweepSpec {
        let mut spec = self.listing_spec();
        spec.exclude = self.exclude.clone();
        for v in &listing.variants {
            let Some(own) = self.overrides.get(&v.slug).filter(|o| !o.is_empty()) else { continue };
            let mut explicit = ExplicitVariant { label: Some(v.slug.clone()), ..Default::default() };
            for (k, val) in &v.axis_values {
                if k == sweep::PIPELINE_AXIS {
                    explicit.pipeline = val.as_str().map(str::to_string);
                } else {
                    explicit.settings.insert(k.clone(), val.clone());
                }
            }
            explicit.settings.extend(own.iter().map(|(k, v)| (k.clone(), v.clone())));
            match v.also.and_then(|i| spec.variants.get_mut(i)) {
                Some(slot) => *slot = explicit,
                None => {
                    spec.exclude.push(v.axis_values.iter().cloned().collect());
                    spec.variants.push(explicit);
                }
            }
        }
        spec
    }

    /// Whether the sweep is said as `--sweep` flags rather than a file: axes alone, none left out
    /// and no variant with settings of its own.
    pub fn as_flags(&self) -> bool {
        self.also_run.is_empty() && self.exclude.is_empty() && self.overrides.values().all(|o| o.is_empty())
    }

    /// The `--sweep` flags' values: `setting=v1,v2`, the setting by its run option where it has one.
    pub fn flag_values(&self) -> Vec<String> {
        self.axes.iter().map(|a| {
            let key = schema::setting(&a.key).and_then(|s| s.cli_flag).map(|f| f.trim_start_matches('-').to_string())
                .unwrap_or_else(|| a.key.clone());
            format!("{key}={}", a.values.iter().map(value_word).collect::<Vec<_>>().join(","))
        }).collect()
    }

    /// The folder saved sweeps go in.
    pub fn sweeps_dir(&self) -> Option<PathBuf> {
        self.dir.clone().or_else(|| qsmxt_io::library::sweeps_dir().ok())
    }

    /// The file this sweep is saved in: `<sweeps>/<slug of its name>.toml`.
    pub fn file(&self) -> Option<PathBuf> {
        let slug = qsmxt_engine::saved_pipeline::slug(&self.sweep_name()).ok()?;
        Some(self.sweeps_dir()?.join(format!("{slug}.toml")))
    }

    /// Write the sweep to its file, in the sweep-file format; where it went.
    pub fn save(&self, listing: &Listing) -> Result<PathBuf, String> {
        let path = self.file().ok_or("No folder to save sweeps in: set QSMXT_SWEEPS_DIR")?;
        if let Some(dir) = path.parent() {
            fs_err::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = format!("# Saved from the QSMxT TUI's Variants tab. The base is the settings the run is given\n\
                            # (qsmxt run <bids> [settings] --sweep-file {}).\n{}", path.display(), self.spec(listing).to_toml());
        fs_err::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// The listing, from the cache while `key` is what it was worked out from.
    fn cached(&self, key: &str) -> Option<std::rc::Rc<Listing>> {
        self.cache.borrow().as_ref().filter(|(k, _)| k == key).map(|(_, l)| l.clone())
    }

    /// The listing last worked out, whatever it was from (the help bar's rows), or none.
    pub fn last_listing(&self) -> std::rc::Rc<Listing> {
        self.cache.borrow().as_ref().map(|(_, l)| l.clone()).unwrap_or_default()
    }
}

/// A pipeline named by the sweep, as `qsmxt run` finds it: a built-in, then the dataset's copies
/// and the library.
pub(crate) fn lookup(bids: &str) -> impl Fn(&PipelineConfig, &str) -> Result<PipelineConfig, String> + '_ {
    move |config: &PipelineConfig, name: &str| {
        let dir = (!bids.trim().is_empty()).then(|| qsmxt_io::home::expand_tilde(bids.trim()));
        match qsmxt_io::library::find(name, dir.as_deref()).map_err(|e| e.to_string())? {
            qsmxt_io::library::Found::BuiltIn(id) => sweep::builtin_only(config, id),
            qsmxt_io::library::Found::Saved(s) => Ok(s.config.clone()),
        }
    }
}

impl App {
    /// The variant the Methods tab shows (`[`/`]` while a sweep is set), if one is picked.
    pub fn methods_variant(&mut self) -> Option<ListedVariant> {
        let pick = self.variants.methods_pick;
        if !self.variants.sweeping() || pick < 2 {
            return None;
        }
        self.variant_listing().running().nth(pick - 2).cloned()
    }

    /// The methods text the Methods tab shows: the picked variant's, the sweep's, or the form's.
    pub fn methods_text_shown(&mut self) -> Result<String, String> {
        if self.variants.sweeping() && self.variants.methods_pick == 1 {
            let base = self.current_config().into_owned()?;
            let l = self.variant_listing();
            let run: Vec<SweepVariant> = l.running().map(|v| SweepVariant { slug: v.slug.clone(), axis_values: v.axis_values.clone(), config: v.config.clone() }).collect();
            let slugs = |f: &dyn Fn(&Listed) -> bool| l.variants.iter().filter(|v| f(&v.state)).map(|v| v.slug.clone()).collect::<Vec<_>>();
            let excluded = slugs(&|s| *s == Listed::Excluded);
            let refused = slugs(&|s| matches!(s, Listed::Refused(_)));
            let dups: Vec<(String, String)> = l.variants.iter().filter_map(|v| match &v.state {
                Listed::Duplicate(of) => Some((v.slug.clone(), of.clone())),
                _ => None,
            }).collect();
            return Ok(qsmxt_engine::methods::sweep::sweep_methods(&base, &run, &excluded, &refused, &dups, "qsmxt"));
        }
        match self.methods_variant() {
            Some(v) => Ok(qsmxt_engine::methods::generate_methods(&v.config)),
            None => crate::command::methods_text(self),
        }
    }

    /// The plan the Methods tab's graph shows: the picked variant's, else the form's.
    pub fn methods_planned(&mut self) -> Result<crate::pipeline_view::Planned, String> {
        match self.methods_variant() {
            Some(v) => self.planned_for(v.config),
            None => self.planned(),
        }
    }

    /// The folder a run keeps its variants under: the output folder, else the dataset's.
    pub fn variants_base(&self) -> PathBuf {
        let base = if self.form.output_dir.trim().is_empty() { &self.form.bids_dir } else { &self.form.output_dir };
        qsmxt_io::home::expand_tilde(base.trim())
    }

    /// What the sweep expands to on the scan the Methods tab plans on: every combination (those
    /// left out marked), the pipelines also run, duplicates and what the scan cannot run marked,
    /// each with its peak memory, its advice and the results its name already holds.
    pub fn variant_listing(&mut self) -> std::rc::Rc<Listing> {
        let Ok(base) = self.current_config().into_owned() else { return Default::default() };
        self.refresh_custom(false);
        let (source, facts) = self.plan_scan(&base);
        let custom: Vec<String> = self.pipelines.library.saved.iter()
            .map(|s| format!("{}={}", s.slug, qsmxt_engine::cache::config_hash(&s.config))).collect();
        let key = format!("{}|{}|{:?}|{}|{}", serde_json::to_string(&self.variants).unwrap_or_default(),
            qsmxt_engine::cache::config_hash(&base), source, self.variants_base().display(), custom.join(","));
        if let Some(l) = self.variants.cached(&key) {
            return l;
        }
        let listing = std::rc::Rc::new(self.list_variants(&base, &facts, &source));
        *self.variants.cache.borrow_mut() = Some((key, listing.clone()));
        listing
    }

    fn list_variants(&self, base: &PipelineConfig, facts: &qsmxt_engine::scan::ScanFacts, source: &crate::pipeline_view::ScanSource) -> Listing {
        let st = &self.variants;
        let mut out = Listing {
            scan: match source {
                crate::pipeline_view::ScanSource::Run { key, .. } => key.clone(),
                crate::pipeline_view::ScanSource::Typical { .. } => "a typical scan".into(),
            },
            ..Default::default()
        };
        let run = self.first_run_read(source);
        let facts_of = |c: &PipelineConfig| run.map_or_else(|| facts.clone(), |r| qsmxt_io::pipeline::requirements::scan_facts(r, c));
        out.candidates = self.also_candidates(base, &facts_of);
        if !st.sweeping() {
            return out;
        }
        // The combinations, then the pipelines also run: expanded apart, so each is known as which.
        let spec = st.listing_spec();
        let combos = SweepSpec { variants: vec![], ..spec.clone() };
        let also = SweepSpec { axes: vec![], ..spec };
        let find = lookup(&self.form.bids_dir);
        let (a, b) = (sweep::expand(&combos, base, &find), sweep::expand(&also, base, &find));
        out.problems = a.problems.into_iter().chain(b.problems).collect();
        let n_combos = a.variants.len();
        let mut all: Vec<SweepVariant> = a.variants;
        all.extend(b.variants);
        let mut seen = std::collections::HashSet::new();
        for v in &all {
            if !seen.insert(v.slug.clone()) {
                out.problems.push(format!("two variants are named '{}': remove one", v.slug));
            }
        }
        let excluded = |v: &SweepVariant| st.exclude.iter().any(|ex| !ex.is_empty() && ex.iter().all(|(k, x)| v.axis_values.iter().any(|(vk, vx)| vk == k && vx == x)));
        let rule_facts = self.rule_facts();
        let vbase = self.variants_base();
        let mut runnable = Vec::new();
        let mut info: Vec<ListedVariant> = Vec::new();
        for (i, mut v) in all.into_iter().enumerate() {
            let also = (i >= n_combos).then(|| i - n_combos);
            if let Some(own) = st.overrides.get(&v.slug) {
                for (k, val) in own {
                    let _ = schema::set(&mut v.config, k, val.clone());
                }
            }
            let f = facts_of(&v.config);
            let errors = qsmxt_engine::requirements::scan_check(&f, &v.config).errors;
            let state = if also.is_none() && excluded(&v) {
                Listed::Excluded
            } else if let Some(e) = errors.first() {
                Listed::Refused(e.replace('\n', " "))
            } else {
                Listed::Run
            };
            let differs = differs(base, &v, &out.candidates);
            let status = match qsmxt_io::variants::Variant::new(&v.slug).ok().and_then(|x| qsmxt_io::variants::read(&x.dir(&vbase))) {
                None => "planned".to_string(),
                Some(r) if r.config_hash != qsmxt_engine::cache::config_hash(&v.config) => "other settings".to_string(),
                Some(r) => r.status,
            };
            let advice = qsmxt_engine::recommendations::reference_values(&v.config, &rule_facts).iter()
                .filter(|r| r.departs && !r.dismissed && r.strength != qsmxt_engine::recommendations::Strength::Reference).count();
            let peak = qsmxt_engine::plan::plan(&v.config, &f).peak_memory_bytes;
            if state == Listed::Run {
                runnable.push(v.clone());
            }
            info.push(ListedVariant {
                slug: v.slug, axis_values: v.axis_values, also, config: v.config,
                differs, peak, status, state, advice,
            });
        }
        let (_, dropped) = sweep::dedupe(runnable, facts);
        for (slug, kept) in dropped {
            if let Some(v) = info.iter_mut().find(|v| v.slug == slug) {
                v.state = Listed::Duplicate(kept);
            }
        }
        out.variants = info;
        out
    }
}

/// What variant `v` changes from `base`, most telling first: the pipeline it runs (with how many
/// settings that changes), its axis values, then any other difference (its own settings).
fn differs(base: &PipelineConfig, v: &SweepVariant, candidates: &[Candidate]) -> Vec<String> {
    let d = qsmxt_engine::saved_pipeline::differences(base, &v.config);
    let mut parts = Vec::new();
    let mut covered: Vec<&str> = Vec::new();
    let mut pipeline = false;
    for (k, value) in &v.axis_values {
        if k == sweep::PIPELINE_AXIS {
            let id = value.as_str().unwrap_or_default();
            let name = candidates.iter().find(|c| c.id == id).map_or(id, |c| c.name.as_str());
            let n = d.len();
            parts.push(format!("{name} ({n} setting{} changed)", if n == 1 { "" } else { "s" }));
            pipeline = true;
            continue;
        }
        // The short label, as the other differences are named.
        let label = schema::setting(k).map_or_else(|| axis_label(k), |s| s.label.to_string());
        parts.push(format!("{label} {}", value_name(k, value)));
        covered.push(k);
    }
    // A pipeline's own changes are summed up in its count.
    if !pipeline {
        parts.extend(d.iter().filter(|d| !covered.contains(&d.path)).map(|d| format!("{} {}", d.label, d.to)));
    }
    parts
}

mod also;
pub use also::{Candidate, Group};

#[cfg(test)]
mod tests;
