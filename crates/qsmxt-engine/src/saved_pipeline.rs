//! Saved pipelines: a name and a settings file. The file is an ordinary `pipeline_config.toml`
//! with one `[saved_pipeline]` table (the name, a description and dates), which is removed before
//! the rest is read as `--config` reads it. Where the files live is the front end's business
//! (`qsmxt_io::library` keeps them in `~/.qsmxt/pipelines/` and `<bids>/code/qsmxt/pipelines/`);
//! the names, the format and what a saved pipeline holds are decided here, so every front end
//! agrees.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::PipelineConfig;
use crate::schema::{self, ViewFacts};

/// The table a saved pipeline's file starts its settings with.
pub const HEADER: &str = "saved_pipeline";

/// The longest slug.
const MAX_SLUG: usize = 64;

/// A saved pipeline's `[saved_pipeline]` table. The name is a label: it is never part of the
/// pipeline's identity (`cache::config_hash`), so renaming changes nothing a run computes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    /// "RTS, PDF, 7T".
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// When it was first saved and last changed (RFC 3339).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub modified: String,
    /// The QSMxT that saved it. Informational only: the settings are read as written.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub qsmxt_version: String,
}

/// A name's slug, the file and folder name: lower case, with every character but `a-z`, `0-9`,
/// `.`, `_` and `-` replaced by `-` (runs of them as one), starting with a letter or digit and at
/// most 64 characters. "RTS, PDF, 7T" is `rts-pdf-7t`.
pub fn slug(name: &str) -> Result<String, String> {
    let mut s = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' };
        if !(c == '-' && s.ends_with('-')) {
            s.push(c);
        }
    }
    let s = s.trim_start_matches(|c: char| !c.is_ascii_alphanumeric()).trim_end_matches('-');
    let s: String = s.chars().take(MAX_SLUG).collect();
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() {
        return Err(format!("'{name}' cannot name a pipeline: give a name with a letter or a digit in it"));
    }
    Ok(s)
}

/// Whether `slug` is a built-in pipeline's id ([`crate::pipelines::ids`]): reserved, so a saved
/// pipeline cannot take it.
pub fn is_reserved(slug: &str) -> bool {
    crate::pipelines::ids().contains(&slug)
}

/// A saved pipeline's file read: its header, if it has one, and its settings, read as a settings
/// file is ([`PipelineConfig::from_toml_noting`]), with the notes and warnings that gives.
pub fn parse(text: &str) -> crate::Result<(Option<Header>, PipelineConfig, crate::migrate::Migration)> {
    let parse_err = |e: String| crate::error::ConfigError::Parse(e);
    let mut table: toml::Table = toml::from_str(text).map_err(|e| parse_err(e.to_string()))?;
    let header = match table.remove(HEADER) {
        Some(v) => Some(v.try_into::<Header>().map_err(|e| parse_err(format!("[{HEADER}]: {e}")))?),
        None => None,
    };
    let body = toml::to_string(&table).map_err(|e| parse_err(e.to_string()))?;
    let (config, notes) = PipelineConfig::from_toml_noting(&body)?;
    Ok((header, config, notes))
}

/// The file for `config` saved under `header`: the settings its pipeline uses, each pinned, as
/// `pipeline_config.toml` holds them ([`PipelineConfig::to_settings_file`]), with the
/// `[saved_pipeline]` table after its top-level values (TOML puts those before any table).
pub fn render(header: &Header, config: &PipelineConfig) -> crate::Result<String> {
    let version = if header.qsmxt_version.is_empty() { "(unknown version)" } else { &header.qsmxt_version };
    let body = config.to_settings_file(version)?;
    let head = toml::to_string(header).map_err(|e| crate::error::ConfigError::Serialize(e.to_string()))?;
    let split = body.find("\n[").map_or(body.len(), |i| i + 1);
    let (values, tables) = body.split_at(split);
    Ok(format!("{}\n[{HEADER}]\n{}\n{}", values.trim_end(), head.trim_end(), tables))
}

/// The settings that belong to a dataset rather than to a pipeline, which a saved pipeline leaves
/// out: the orientation groups (they name the dataset's runs) and the tools whose derivatives are
/// used in place of QSMxT's own maps.
pub const DATASET_SETTINGS: [&str; 7] = [
    "multi_orientation.group_by", "multi_orientation.reference", "masking.custom_mask_tool",
    "segmentation.custom_dseg_tool", "separation.custom_qsm_tool", "separation.custom_r2_tool",
    "separation.custom_r2prime_tool",
];

/// `config` as a saved pipeline holds it: [`DATASET_SETTINGS`] back to their defaults, and no record
/// of a run's own required changes (provenance, not settings). Returns it with the labels of the
/// dataset settings that were set, for the front end to say they were left out.
pub fn for_library(config: &PipelineConfig) -> (PipelineConfig, Vec<&'static str>) {
    let defaults = PipelineConfig::default();
    let mut out = config.clone();
    out.required_changes.clear();
    // The sets a results set builds on are the dataset's, not the pipeline's.
    out.sources.clear();
    let mut dropped = Vec::new();
    for path in DATASET_SETTINGS {
        let default = schema::get(&defaults, path).unwrap_or(Value::Null);
        if schema::get(config, path).unwrap_or(Value::Null) != default && schema::set(&mut out, path, default).is_ok() {
            dropped.push(schema::setting(path).map_or(path, |s| s.label));
        }
    }
    (out, dropped)
}

/// One setting two configs differ in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    pub path: &'static str,
    /// Its display name ("Background removal").
    pub label: &'static str,
    /// How it reads in the first config and in the second ("V-SHARP", "PDF").
    pub from: String,
    pub to: String,
}

/// Every registry setting `base` and `config` differ in, among those that apply to either, in
/// settings order: what a front end lists as a saved pipeline's departures from QSMxT's defaults
/// or from another pipeline.
pub fn differences(base: &PipelineConfig, config: &PipelineConfig) -> Vec<Difference> {
    let facts = ViewFacts::default();
    let shown = |c: &PipelineConfig| -> std::collections::HashSet<&'static str> {
        schema::settings_view(c, &facts).into_iter().filter(|v| v.visible).map(|v| v.path).collect()
    };
    let (shown_a, shown_b) = (shown(base), shown(config));
    let (Ok(a), Ok(b)) = (serde_json::to_value(base), serde_json::to_value(config)) else { return vec![] };
    let get = |v: &Value, path: &str| path.split('.').try_fold(v, |v, k| v.get(k)).cloned().unwrap_or(Value::Null);
    schema::settings().iter()
        .filter(|s| shown_a.contains(s.path) || shown_b.contains(s.path))
        .filter_map(|s| {
            let (from, to) = (get(&a, s.path), get(&b, s.path));
            (from != to).then(|| Difference {
                path: s.path, label: s.label,
                from: crate::pipelines::value_text(s.path, &from), to: crate::pipelines::value_text(s.path, &to),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_a_slug() {
        assert_eq!(slug("My pipeline").unwrap(), "my-pipeline");
        assert_eq!(slug("RTS, PDF, 7T").unwrap(), "rts-pdf-7t");
        assert_eq!(slug("  --TV  λ 0.002_x ").unwrap(), "tv-0.002_x");
        assert_eq!(slug(&"a".repeat(80)).unwrap().len(), 64);
        assert!(slug("λ !").is_err());
        assert!(is_reserved(&slug("MEDI toolbox").unwrap()));
        assert!(!is_reserved("my-pipeline"));
    }

    /// The header is taken off before the settings are read, and a file written with one reads
    /// back as the same header and the same config. A file without one (an exported
    /// `pipeline_config.toml`) reads as plain settings.
    #[test]
    fn a_saved_pipeline_round_trips_and_its_header_is_not_a_setting() {
        let mut config = PipelineConfig::default();
        config.bg_removal.algorithm = crate::enums::BfAlgorithm::Pdf;
        config.reference_pipeline = Some("medi-toolbox".into());
        let header = Header { name: "RTS, PDF, 7T".into(), description: "for 7T".into(), ..Default::default() };
        let text = render(&header, &config).unwrap();
        assert!(text.starts_with("# QSMxT settings"), "the header comment first:\n{text}");
        assert!(text.find("\ndescription = ") < text.find("[saved_pipeline]"), "top-level values stay first:\n{text}");
        assert!(!text.contains("[inversion.medi]"), "only what the pipeline uses:\n{text}");
        let (h, c, notes) = parse(&text).unwrap();
        assert_eq!(h, Some(header));
        assert_eq!(c, config);
        assert!(notes.warnings.is_empty(), "{:?}", notes.warnings);
        let (h, c, _) = parse(&config.to_toml().unwrap()).unwrap();
        assert_eq!((h, c), (None, config));
    }

    #[test]
    fn dataset_settings_are_left_out_of_a_saved_pipeline() {
        let mut config = PipelineConfig::default();
        config.masking.custom_mask_tool = Some("bet".into());
        config.multi_orientation.group_by = "acq".into();
        config.required_changes = vec!["Segmentation turned on".into()];
        config.pipeline.do_swi = true;
        let (saved, dropped) = for_library(&config);
        assert_eq!(saved.masking.custom_mask_tool, None);
        assert_eq!(saved.multi_orientation.group_by, "");
        assert!(saved.required_changes.is_empty());
        assert!(saved.pipeline.do_swi, "outputs are part of a pipeline");
        assert_eq!(dropped.len(), 2, "{dropped:?}");
        assert!(for_library(&PipelineConfig::default()).1.is_empty());
    }

    #[test]
    fn differences_name_each_changed_setting() {
        let base = PipelineConfig::default();
        let mut config = base.clone();
        config.bg_removal.algorithm = crate::enums::BfAlgorithm::Pdf;
        let d = differences(&base, &config);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].path, "bg_removal.algorithm");
        assert_eq!(d[0].to, "PDF");
        assert!(differences(&base, &base).is_empty());
    }
}
