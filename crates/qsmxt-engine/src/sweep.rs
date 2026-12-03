//! Sweeps: one base pipeline expanded into named variants, one for each combination of the values
//! given for some of its settings (the axes), plus any variants given outright.
//!
//! A sweep is given as a sweep file ([`SweepSpec::parse`]) or as `qsmxt run --sweep flag=a,b`
//! ([`axis_from_flag`]). [`expand`] applies each combination to the base configuration, exactly as
//! the settings would be applied by hand: a `pipeline` axis (or a variant's `pipeline`) chooses a
//! built-in pipeline as `--pipeline` does ([`crate::pipelines::choose`]), and every other value is
//! set through the registry ([`crate::schema::set`]), which refuses what a config file would. No
//! other setting is changed: nothing is corrected or completed for a variant (P3).
//!
//! An axis can be a map: each of its values carries axes of its own, crossed with that value only
//! (`tv = { "inversion.tv.lambda" = [1e-3, 2e-3] }`). That is how one algorithm's parameters are
//! swept without crossing them with the other algorithms.
//!
//! Two variants that would compute the same thing ([`fingerprint`]) are one: [`dedupe`] keeps the
//! first and says which were dropped. What the front end checks before the first run (a variant
//! the scan cannot run, the number of variants, memory) is the front end's, as for a single run.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::config::PipelineConfig;
use crate::plan::Stage;
use crate::schema::{self, ValueType, ViewFacts};

/// More variants than this is warned about, with what the sweep would take.
pub const WARN_VARIANTS: usize = 16;

/// More variants than this is refused unless the sweep raises its `max_variants`.
pub const MAX_VARIANTS: usize = 32;

/// The key of an axis that chooses a built-in or saved pipeline instead of a setting.
pub const PIPELINE_AXIS: &str = "pipeline";

/// A sweep: its name, the pipeline it starts from, its axes, the variants given outright and the
/// combinations left out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SweepSpec {
    /// The sweep's name: the variants' slug prefix and its folder (`sweeps/<name>/`).
    pub name: String,
    /// The pipeline it starts from (a name or a file), or `None` for QSMxT's defaults and the
    /// command line's settings.
    pub base: Option<String>,
    pub axes: Vec<Axis>,
    pub variants: Vec<ExplicitVariant>,
    /// Combinations left out: each entry drops every variant whose axis values match all of it.
    pub exclude: Vec<BTreeMap<String, Value>>,
    /// Drop the variants the scan cannot run (listed) rather than refuse the sweep.
    pub skip_invalid: bool,
    /// The most variants the sweep may have ([`MAX_VARIANTS`] unless raised).
    pub max_variants: usize,
}

/// One axis: a setting (by registry path) or [`PIPELINE_AXIS`], and its values.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub key: String,
    pub values: Vec<AxisValue>,
}

/// One value of an axis, with the axes crossed with it alone (a map axis).
#[derive(Debug, Clone, PartialEq)]
pub struct AxisValue {
    pub value: Value,
    pub axes: Vec<Axis>,
}

/// A variant given outright (`[[variant]]`): a label, a pipeline to start from, and settings on
/// top of it, all on the base.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExplicitVariant {
    pub label: Option<String>,
    pub pipeline: Option<String>,
    /// Settings by registry path.
    pub settings: BTreeMap<String, Value>,
}

/// One variant of an expanded sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct SweepVariant {
    /// Its slug: `<sweep>.<axis values>`, or the label given.
    pub slug: String,
    /// The values it took, by axis key, in axis order (for an explicit variant, its pipeline and
    /// settings).
    pub axis_values: Vec<(String, Value)>,
    pub config: PipelineConfig,
}

/// What [`expand`] made of a sweep.
#[derive(Debug, Clone, Default)]
pub struct Expansion {
    pub variants: Vec<SweepVariant>,
    /// The slugs the `exclude` entries dropped.
    pub excluded: Vec<String>,
    /// What could not be applied, each naming the variant and the setting. A sweep with any is
    /// refused.
    pub problems: Vec<String>,
}

/// How a pipeline named by a sweep becomes a configuration: given the base and the name, the
/// configuration (a built-in pipeline chosen on the base, or a saved pipeline's settings). The
/// front end that knows the pipeline library passes its own; [`builtin_only`] knows the built-ins.
pub type PipelineLookup<'a> = &'a dyn Fn(&PipelineConfig, &str) -> Result<PipelineConfig, String>;

/// A [`PipelineLookup`] that knows only the built-in pipelines, by id or display name, chosen as
/// `--pipeline` chooses them.
pub fn builtin_only(base: &PipelineConfig, name: &str) -> Result<PipelineConfig, String> {
    let mut c = base.clone();
    let id = crate::pipelines::id_of(name).unwrap_or(name);
    crate::pipelines::choose(&mut c, id, &ViewFacts::default())?;
    Ok(c)
}

fn err<T>(msg: impl Into<String>) -> Result<T, String> {
    Err(msg.into())
}

impl SweepSpec {
    /// A sweep file (`qsmxt run --sweep-file`; the format is in `reference/sweep-file.md`).
    pub fn parse(text: &str) -> Result<SweepSpec, String> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| format!("sweep file: {e}"))?;
        let mut spec = SweepSpec { max_variants: MAX_VARIANTS, ..Default::default() };
        for (key, value) in &table {
            match key.as_str() {
                "name" => spec.name = text_of(value, "name")?,
                "base" => spec.base = Some(text_of(value, "base")?),
                "mode" => {
                    let mode = text_of(value, "mode")?;
                    if mode != "product" {
                        return err(format!("sweep file: mode '{mode}' is not known: the one mode is \"product\""));
                    }
                }
                "axes" => spec.axes = axes_of(value)?,
                "variant" => {
                    let list = value.as_array().ok_or("sweep file: [[variant]] must be a list of tables")?;
                    spec.variants = list.iter().map(explicit_of).collect::<Result<_, _>>()?;
                }
                "exclude" => {
                    let list = value.as_array().ok_or("sweep file: [[exclude]] must be a list of tables")?;
                    spec.exclude = list.iter().map(|e| {
                        let t = e.as_table().ok_or("sweep file: each [[exclude]] is a table of axis = value")?;
                        t.iter().map(|(k, v)| Ok((resolve_key(k)?, json_of(v)))).collect::<Result<_, String>>()
                    }).collect::<Result<_, _>>()?;
                }
                "skip_invalid" => spec.skip_invalid = value.as_bool().ok_or("sweep file: skip_invalid is true or false")?,
                "max_variants" => {
                    let n = value.as_integer().filter(|n| *n > 0).ok_or("sweep file: max_variants is a positive whole number")?;
                    spec.max_variants = n as usize;
                }
                other => return err(format!("sweep file: '{other}' is not a sweep setting (name, base, mode, axes, variant, exclude, skip_invalid, max_variants)")),
            }
        }
        if spec.name.trim().is_empty() {
            return err("sweep file: give the sweep a name (name = \"...\")");
        }
        crate::saved_pipeline::slug(&spec.name)?;
        if spec.axes.is_empty() && spec.variants.is_empty() {
            return err("sweep file: give at least one axis ([axes]) or variant ([[variant]])");
        }
        Ok(spec)
    }
}

impl SweepSpec {
    /// The sweep as a sweep file, which [`SweepSpec::parse`] reads back as the same sweep: what a
    /// front end saves (the TUI's Variants tab).
    pub fn to_toml(&self) -> String {
        let mut t = toml::Table::new();
        t.insert("name".into(), self.name.clone().into());
        if let Some(base) = &self.base {
            t.insert("base".into(), base.clone().into());
        }
        t.insert("mode".into(), "product".into());
        if self.skip_invalid {
            t.insert("skip_invalid".into(), true.into());
        }
        if self.max_variants != MAX_VARIANTS {
            t.insert("max_variants".into(), (self.max_variants as i64).into());
        }
        if !self.axes.is_empty() {
            t.insert("axes".into(), toml::Value::Table(axes_table(&self.axes)));
        }
        if !self.variants.is_empty() {
            t.insert("variant".into(), toml::Value::Array(self.variants.iter().map(|v| {
                let mut e = toml::Table::new();
                if let Some(label) = &v.label {
                    e.insert("label".into(), label.clone().into());
                }
                if let Some(p) = &v.pipeline {
                    e.insert("pipeline".into(), p.clone().into());
                }
                e.extend(v.settings.iter().filter_map(|(k, v)| Some((k.clone(), toml_of(v)?))));
                toml::Value::Table(e)
            }).collect()));
        }
        if !self.exclude.is_empty() {
            t.insert("exclude".into(), toml::Value::Array(self.exclude.iter().map(|ex| {
                toml::Value::Table(ex.iter().filter_map(|(k, v)| Some((k.clone(), toml_of(v)?))).collect())
            }).collect()));
        }
        toml::to_string(&t).unwrap_or_default()
    }
}

/// A setting's value as TOML (none for JSON's null, which TOML has no word for).
fn toml_of(value: &Value) -> Option<toml::Value> {
    toml::Value::try_from(value).ok()
}

/// `[axes]` as [`axes_of`] reads it: a list of values, or a map of value → sub-axes where any
/// value has sub-axes.
fn axes_table(axes: &[Axis]) -> toml::Table {
    axes.iter().map(|a| {
        let value = if a.values.iter().all(|v| v.axes.is_empty()) {
            toml::Value::Array(a.values.iter().filter_map(|v| toml_of(&v.value)).collect())
        } else {
            toml::Value::Table(a.values.iter().map(|v| (value_word(&v.value), toml::Value::Table(axes_table(&v.axes)))).collect())
        };
        (a.key.clone(), value)
    }).collect()
}

fn text_of(value: &toml::Value, what: &str) -> Result<String, String> {
    value.as_str().map(str::to_string).ok_or_else(|| format!("sweep file: {what} is text"))
}

fn json_of(value: &toml::Value) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// `[axes]`: each key an axis, its value a list of values or a map of value → sub-axes.
fn axes_of(value: &toml::Value) -> Result<Vec<Axis>, String> {
    let table = value.as_table().ok_or("sweep file: [axes] is a table of setting = values")?;
    table.iter().map(|(key, values)| {
        let key = resolve_key(key)?;
        let values = match values {
            toml::Value::Array(list) => list.iter().map(|v| AxisValue { value: typed(&key, json_of(v)), axes: vec![] }).collect(),
            toml::Value::Table(map) => map.iter().map(|(v, sub)| {
                let axes = if sub.as_table().is_some_and(|t| t.is_empty()) { vec![] } else { axes_of(sub)? };
                Ok(AxisValue { value: typed(&key, Value::String(v.clone())), axes })
            }).collect::<Result<_, String>>()?,
            _ => return err(format!("sweep file: axis {key} takes a list of values, or a table of value = {{ sub-axes }}")),
        };
        Ok(Axis { key, values })
    }).collect()
}

/// `[[variant]]`: `label`, `pipeline`, and settings.
fn explicit_of(value: &toml::Value) -> Result<ExplicitVariant, String> {
    let t = value.as_table().ok_or("sweep file: each [[variant]] is a table")?;
    let mut v = ExplicitVariant::default();
    for (key, value) in t {
        match key.as_str() {
            "label" => v.label = Some(text_of(value, "a variant's label")?),
            "pipeline" => v.pipeline = Some(text_of(value, "a variant's pipeline")?),
            k => {
                let path = resolve_key(k)?;
                let value = typed(&path, json_of(value));
                v.settings.insert(path, value);
            }
        }
    }
    Ok(v)
}

/// The registry path a sweep names a setting by: its path (`inversion.algorithm`), its `qsmxt run`
/// option with or without the dashes (`qsm-algorithm`, `--qsm-algorithm`), or [`PIPELINE_AXIS`].
pub fn resolve_key(key: &str) -> Result<String, String> {
    let key = key.trim();
    if key == PIPELINE_AXIS {
        return Ok(key.to_string());
    }
    if schema::setting(key).is_some() {
        return Ok(key.to_string());
    }
    let flag = format!("--{}", key.trim_start_matches('-'));
    schema::settings().iter().find(|s| s.cli_flag == Some(flag.as_str())).map(|s| s.path.to_string())
        .ok_or_else(|| format!("'{key}' is neither a setting nor a qsmxt run option that sets one"))
}

/// `value` as the setting at `path` takes it: text that is a number, for a number setting, as that
/// number; `true`/`false` for a boolean one; any other value as given (the registry checks it).
fn typed(path: &str, value: Value) -> Value {
    let Some(text) = value.as_str() else { return value };
    let Some(s) = schema::setting(path) else { return value };
    match s.value_type {
        ValueType::Int => text.trim().parse::<i64>().map(Value::from).unwrap_or(value),
        ValueType::Float => text.trim().parse::<f64>().ok().and_then(|f| serde_json::Number::from_f64(f).map(Value::Number)).unwrap_or(value),
        ValueType::NumberOrChoice { .. } => text.trim().parse::<f64>().ok()
            .and_then(|f| serde_json::Number::from_f64(f).map(Value::Number)).unwrap_or(value),
        ValueType::Bool => match text.trim() {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => value,
        },
        ValueType::Enum { ref options } => options.iter()
            .find(|o| o.value.as_str().is_some_and(|v| v.eq_ignore_ascii_case(text.trim())) || o.label.eq_ignore_ascii_case(text.trim()))
            .map(|o| o.value.clone()).unwrap_or(value),
        _ => value,
    }
}

/// An axis from `qsmxt run --sweep <setting>=<v1>,<v2>,…`: the setting by option or path, each
/// value as the setting takes it.
pub fn axis_from_flag(arg: &str) -> Result<Axis, String> {
    let (key, values) = arg.split_once('=')
        .ok_or_else(|| format!("--sweep {arg}: give a setting and its values, as --sweep qsm-algorithm=rts,tv"))?;
    let key = resolve_key(key)?;
    let values: Vec<AxisValue> = values.split(',').map(str::trim).filter(|v| !v.is_empty())
        .map(|v| AxisValue { value: typed(&key, Value::String(v.to_string())), axes: vec![] }).collect();
    if values.is_empty() {
        return err(format!("--sweep {arg}: give at least one value"));
    }
    Ok(Axis { key, values })
}

/// Every combination of `axes`: their product, each map value's own axes crossed with it alone.
fn combinations(axes: &[Axis]) -> Vec<Vec<(String, Value)>> {
    let mut out: Vec<Vec<(String, Value)>> = vec![vec![]];
    for axis in axes {
        let mut next = Vec::new();
        for c in &out {
            for v in &axis.values {
                for sub in combinations(&v.axes) {
                    let mut combo = c.clone();
                    combo.push((axis.key.clone(), v.value.clone()));
                    combo.extend(sub);
                    next.push(combo);
                }
            }
        }
        out = next;
    }
    out
}

/// How an axis is named in a slug: its `qsmxt run` option without the dashes and an
/// `-algorithm` ending (`qsm`, `bf`, `tv-lambda`), else its path's last part.
fn short_name(key: &str) -> String {
    let base = schema::setting(key).and_then(|s| s.cli_flag).map(|f| f.trim_start_matches('-').to_string())
        .unwrap_or_else(|| key.rsplit('.').next().unwrap_or(key).replace('_', "-"));
    base.strip_suffix("-algorithm").map(str::to_string).unwrap_or(base)
}

fn value_word(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// A slug from `raw`, kept within the slug's length with a hash of the whole when it is longer.
fn slug_of(raw: &str) -> Result<String, String> {
    let s = crate::saved_pipeline::slug(raw)?;
    if raw.chars().count() <= 64 {
        return Ok(s);
    }
    let hash = crate::cache::key_hash(raw);
    let head: String = s.chars().take(55).collect();
    Ok(format!("{}-{}", head.trim_end_matches(['-', '.', '_']), &hash[..8.min(hash.len())]))
}

/// The slug of the combination `combo` of sweep `name`: `<name>.<short>-<value>_…`, a pipeline
/// axis by its value alone.
pub fn combination_slug(name: &str, combo: &[(String, Value)]) -> Result<String, String> {
    let parts: Vec<String> = combo.iter().map(|(k, v)| {
        if k == PIPELINE_AXIS { value_word(v) } else { format!("{}-{}", short_name(k), value_word(v)) }
    }).collect();
    slug_of(&format!("{name}.{}", parts.join("_")))
}

/// Apply one setting of a variant to `config`: a pipeline through `lookup`, anything else through
/// the registry.
fn apply(config: &mut PipelineConfig, key: &str, value: &Value, lookup: PipelineLookup) -> Result<(), String> {
    if key == PIPELINE_AXIS {
        let name = value.as_str().ok_or("a pipeline is named by text")?;
        *config = lookup(config, name)?;
        return Ok(());
    }
    schema::set(config, key, value.clone())
}

/// Whether two values match for an `exclude` entry: equal, or the same text whatever its case.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_str(), b.as_str()) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b || a.as_f64().zip(b.as_f64()).is_some_and(|(x, y)| x == y),
    }
}

/// Expand `spec` on `base`: every combination of its axes (in order: a pipeline axis first, as
/// `--pipeline` resets the stages it covers, then the other axes in the order given), less the
/// excluded ones, then the explicit variants. Nothing else is changed in any variant.
pub fn expand(spec: &SweepSpec, base: &PipelineConfig, lookup: PipelineLookup) -> Expansion {
    let mut out = Expansion::default();
    let mut combos = if spec.axes.is_empty() { vec![] } else { combinations(&spec.axes) };
    for combo in &mut combos {
        combo.sort_by_key(|(k, _)| k != PIPELINE_AXIS);
    }
    for combo in combos {
        let slug = match combination_slug(&spec.name, &combo) {
            Ok(s) => s,
            Err(e) => { out.problems.push(e); continue; }
        };
        if spec.exclude.iter().any(|ex| !ex.is_empty() && ex.iter().all(|(k, v)| combo.iter().any(|(ck, cv)| ck == k && same(cv, v)))) {
            out.excluded.push(slug);
            continue;
        }
        let mut config = base.clone();
        match combo.iter().try_for_each(|(k, v)| apply(&mut config, k, v, lookup).map_err(|e| format!("{slug}: {k} = {}: {e}", value_word(v)))) {
            Ok(()) => out.variants.push(SweepVariant { slug, axis_values: combo, config }),
            Err(e) => out.problems.push(e),
        }
    }
    for (i, v) in spec.variants.iter().enumerate() {
        let raw = v.label.clone().or_else(|| v.pipeline.as_ref().map(|p| format!("{}.{p}", spec.name)))
            .unwrap_or_else(|| format!("{}.variant-{}", spec.name, i + 1));
        let slug = match slug_of(&raw) {
            Ok(s) => s,
            Err(e) => { out.problems.push(e); continue; }
        };
        let mut config = base.clone();
        let mut values: Vec<(String, Value)> = v.pipeline.iter().map(|p| (PIPELINE_AXIS.to_string(), Value::String(p.clone()))).collect();
        values.extend(v.settings.iter().map(|(k, v)| (k.clone(), v.clone())));
        match values.iter().try_for_each(|(k, val)| apply(&mut config, k, val, lookup).map_err(|e| format!("{slug}: {k} = {}: {e}", value_word(val)))) {
            Ok(()) => out.variants.push(SweepVariant { slug, axis_values: values, config }),
            Err(e) => out.problems.push(e),
        }
    }
    let mut seen = std::collections::HashSet::new();
    for v in &out.variants {
        if !seen.insert(v.slug.clone()) {
            out.problems.push(format!("two variants are named '{}': give the explicit ones labels of their own", v.slug));
        }
    }
    out
}

/// What a run of `config` on the scan `facts` describes computes, as one string: each planned
/// step, the algorithm it runs and the part of the configuration it reads
/// ([`crate::cache::consumed_config`]). Two configurations with the same fingerprint compute the
/// same steps from the same settings, whatever else differs (a setting no planned step reads).
pub fn fingerprint(config: &PipelineConfig, facts: &crate::scan::ScanFacts) -> String {
    let plan = crate::plan::plan(config, facts);
    let config = &plan.config;
    let parts: Vec<String> = plan.steps.iter().filter(|s| s.stage != Stage::Load).map(|s| {
        format!("{}|{}|{}", s.name, s.algorithm.as_deref().unwrap_or(""), crate::cache::consumed_config(s.stage, config))
    }).collect();
    // The settings that decide the grid and what is published are not any step's to read.
    let p = &config.pipeline;
    crate::cache::key_hash(&format!("{}#{}#{}#{:?}", parts.join(";"), p.axial_resampling, p.obliquity_threshold, p.output_space))
}

/// The variants of `expansion` that compute something of their own on the scan `facts`
/// describes ([`fingerprint`]), in order, and each dropped one with the slug of the variant it
/// duplicates.
pub fn dedupe(variants: Vec<SweepVariant>, facts: &crate::scan::ScanFacts) -> (Vec<SweepVariant>, Vec<(String, String)>) {
    let mut kept: Vec<(String, SweepVariant)> = Vec::new();
    let mut dropped = Vec::new();
    for v in variants {
        let f = fingerprint(&v.config, facts);
        match kept.iter().find(|(k, _)| *k == f) {
            Some((_, first)) => dropped.push((v.slug.clone(), first.slug.clone())),
            None => kept.push((f, v)),
        }
    }
    (kept.into_iter().map(|(_, v)| v).collect(), dropped)
}

/// A commented sweep file to start from (`qsmxt sweep init`).
pub const TEMPLATE: &str = r#"# A QSMxT sweep: run one base pipeline with some settings varied.
# Run it with: qsmxt run <bids> --sweep-file this.toml [--dry]

# The sweep's name: each variant is called <name>.<what it varies>, and the sweep's files go in
# derivatives/qsmxt-variants/sweeps/<name>/.
name = "inv"

# The pipeline to start from: a saved pipeline's name, a built-in id (medi-toolbox, ...), or a
# file. Leave it out for QSMxT's defaults (and any settings given on the command line).
# base = "My pipeline"

mode = "product"

# Drop the variants the data cannot run (each is listed) instead of refusing the sweep.
skip_invalid = false

# The most variants the sweep may have.
max_variants = 32

# The tables come last: in TOML, a key after a [table] line belongs to that table.

# Every combination of these is run. A setting is named by its path or its qsmxt run option.
[axes]
"bf-algorithm" = ["vsharp", "pdf"]

# A value can carry axes of its own, crossed with that value alone: sweep one algorithm's
# parameters without crossing them with the others.
[axes."qsm-algorithm"]
rts = {}
tv = { "tv-lambda" = [1e-3, 2e-3] }

# Variants given outright, on top of the base: a pipeline to start from and settings.
# [[variant]]
# label = "medi-paper"
# pipeline = "medi-toolbox"

# Combinations to leave out.
# [[exclude]]
# "bf-algorithm" = "pdf"
# "qsm-algorithm" = "tv"
"#;

#[cfg(test)]
mod tests;
