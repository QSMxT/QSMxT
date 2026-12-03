//! The methods text of a sweep ([`crate::sweep`]): the base pipeline's text once, then what the
//! variants varied, one sentence for each setting, and what was left out.

use serde_json::Value;

use crate::config::PipelineConfig;
use crate::sweep::{SweepVariant, PIPELINE_AXIS};

/// How `value` of the axis `key` reads in the text: the setting's value as the methods text
/// names it ("RTS", "PDF"), a pipeline by its name.
fn value_words(key: &str, value: &Value) -> String {
    match key {
        PIPELINE_AXIS => value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string()),
        path => crate::pipelines::value_text(path, value),
    }
}

/// What a setting is called in the text ("QSM algorithm", "Lambda (TV)").
fn setting_words(key: &str) -> String {
    match crate::schema::setting(key) {
        Some(s) => match s.context {
            Some(c) if !s.full_label.contains(c) => format!("{} ({c})", s.full_label),
            _ => s.full_label.to_string(),
        },
        None if key == PIPELINE_AXIS => "Pipeline".to_string(),
        None => key.to_string(),
    }
}

/// "a", "a or b", "a, b or c".
fn either(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// A sweep's methods text: `base`'s own text, then a paragraph saying each varied setting and
/// its values, how many reconstructions that gave per run, and the variants that were left out
/// (`excluded`, `refused`) or merged as duplicates (`duplicates`: dropped, kept).
pub fn sweep_methods(
    base: &PipelineConfig, variants: &[SweepVariant], excluded: &[String], refused: &[String],
    duplicates: &[(String, String)], tool: &str,
) -> String {
    let mut out = super::generate_methods_for(base, tool);
    // The values each setting took, in the order they first appear.
    let mut axes: Vec<(String, Vec<String>)> = Vec::new();
    for v in variants {
        for (k, val) in &v.axis_values {
            let words = value_words(k, val);
            match axes.iter_mut().find(|(key, _)| key == k) {
                Some((_, values)) => {
                    if !values.contains(&words) {
                        values.push(words);
                    }
                }
                None => axes.push((k.clone(), vec![words])),
            }
        }
    }
    let mut text = String::new();
    for (k, values) in &axes {
        text.push_str(&format!("{} was {}. ", setting_words(k), either(values)));
    }
    text.push_str(&format!("This gave {} reconstruction{} of each run.",
        variants.len(), if variants.len() == 1 { "" } else { "s" }));
    let left_out: Vec<&String> = excluded.iter().chain(refused).collect();
    if !left_out.is_empty() {
        let names: Vec<String> = left_out.iter().map(|s| format!("`{s}`")).collect();
        text.push_str(&format!(" Not run: {}.", names.join(", ")));
    }
    if !duplicates.is_empty() {
        let pairs: Vec<String> = duplicates.iter().map(|(d, k)| format!("`{d}` (as `{k}`)")).collect();
        text.push_str(&format!(" Run once, as they compute the same: {}.", pairs.join(", ")));
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("\n## Variants\n\n");
    out.push_str(&text);
    out.push('\n');
    out
}
