//! The browser build's mask viewer: the page's Mask preview panel follows the Masking section,
//! and the TUI stays where the mask is edited ([`crate::browser`] carries the messages).
//!
//! The page says it has a viewer (`"viewer": true`); from then on the Masking section shows a
//! line of its keys (`p` preview the mask in the viewer, `l` live preview on or off; on by
//! default, and the page previews live only while the Masking section is open) and what the
//! last preview found (volume, voxels, pieces, holes, the threshold used). Each change of the
//! mask's settings, of focus, of live preview or a `p` is told to the page as a `tui_mask` event
//! ([`event`]); the page previews and answers with `mask_stats` or `mask_error`. Native builds
//! have no page: the viewer is never linked, so nothing here shows or is sent.

use std::hash::{Hash, Hasher};

use crossterm::event::{KeyCode, KeyEvent};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::{App, Page, TAB_RECONSTRUCTION};

/// The viewer as the TUI knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskViewer {
    /// The page has a mask viewer (it said so): the keys and the statistics show.
    pub linked: bool,
    /// Live preview: while the Masking section is open, the page previews every change of the
    /// mask's settings. On unless turned off (`l`).
    pub live: bool,
    /// Bumped by `p`: the page previews when the number changes.
    pub request: u64,
    /// The page is previewing.
    pub busy: bool,
    /// What the last preview found.
    pub stats: Option<MaskStats>,
    /// Why the last preview failed.
    pub error: Option<String>,
}

impl Default for MaskViewer {
    fn default() -> Self {
        MaskViewer { linked: false, live: true, request: 0, busy: false, stats: None, error: None }
    }
}

/// What the page found in a preview (`mask_stats`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MaskStats {
    pub voxels: u64,
    pub volume_ml: f64,
    /// Connected pieces; absent for a mask edited by hand.
    #[serde(default)]
    pub pieces: Option<u64>,
    /// Enclosed holes; absent for a mask edited by hand.
    #[serde(default)]
    pub holes: Option<u64>,
    /// The threshold the first section's method used (Otsu's computed value, a percentile's).
    #[serde(default)]
    pub threshold: Option<f64>,
    /// The `key` of the `tui_mask` previewed: stats for an older recipe are marked as such.
    #[serde(default)]
    pub key: String,
    /// The mask shown is the one edited by hand.
    #[serde(default)]
    pub edited: bool,
}

/// What a `viewer` message sets: `true`/`false`, or `{"live": …, "busy": …, "preview": true}`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewerSet {
    pub linked: bool,
    pub live: Option<bool>,
    pub busy: Option<bool>,
    /// Ask for a preview, as `p` does.
    pub preview: bool,
}

/// Reads a `viewer` message's value.
pub fn viewer_set(v: &Value) -> Result<ViewerSet, String> {
    let bad = || "viewer: give true, false or {\"live\": true|false, \"busy\": true|false, \"preview\": true}".to_string();
    match v {
        Value::Bool(b) => Ok(ViewerSet { linked: *b, ..Default::default() }),
        Value::Object(o) => {
            if let Some(k) = o.keys().find(|k| !["live", "busy", "preview"].contains(&k.as_str())) {
                return Err(format!("viewer: unknown key {k}"));
            }
            let flag = |k: &str| o.get(k).map(|v| v.as_bool().ok_or_else(bad)).transpose();
            Ok(ViewerSet { linked: true, live: flag("live")?, busy: flag("busy")?, preview: flag("preview")?.unwrap_or(false) })
        }
        _ => Err(bad()),
    }
}

impl App {
    /// Whether the Masking section is open (its rows, or its entry in the sidebar).
    pub fn mask_in_focus(&self) -> bool {
        self.active_tab == TAB_RECONSTRUCTION && !self.tab_focus && self.page() == Some(Page::Masking)
    }

    /// Whether the viewer's keys work now: linked, on the Masking section's rows, not typing.
    pub fn viewer_keys_on(&self) -> bool {
        self.viewer.linked && self.mask_in_focus() && !self.on_subtabs() && !self.is_typing() && self.top_modal().is_none()
    }

    /// The viewer's keys: `p` previews now, `l` turns live preview on or off. Whether `key` was one.
    pub fn handle_viewer_key(&mut self, key: KeyEvent) -> bool {
        if !self.viewer_keys_on() {
            return false;
        }
        match key.code {
            KeyCode::Char('p') => self.viewer.request += 1,
            KeyCode::Char('l') => {
                self.viewer.live = !self.viewer.live;
                if self.viewer.live {
                    self.viewer.request += 1;
                }
            }
            _ => return false,
        }
        self.error_message = None;
        self.status_message = None;
        true
    }

    /// A `viewer` message from the page.
    pub(crate) fn set_viewer(&mut self, set: ViewerSet) {
        self.viewer.linked = set.linked;
        if let Some(live) = set.live {
            self.viewer.live = live;
        }
        if let Some(busy) = set.busy {
            self.viewer.busy = busy;
        }
        if set.preview {
            self.viewer.request += 1;
        }
    }

    pub(crate) fn set_mask_stats(&mut self, stats: MaskStats) {
        self.viewer.busy = false;
        if self.viewer.error.take().is_some() && self.error_message.as_deref().is_some_and(|e| e.starts_with("Mask preview:")) {
            self.error_message = None;
        }
        self.viewer.stats = Some(stats);
    }

    pub(crate) fn set_mask_error(&mut self, error: String) {
        self.viewer.busy = false;
        self.error_message = Some(format!("Mask preview: {error}"));
        self.viewer.error = Some(error);
    }
}

/// The mask's settings as one value: what a preview depends on (`masking`, BET's surface).
fn mask_settings(config: &qsmxt_engine::PipelineConfig) -> Value {
    let c = serde_json::to_value(config).unwrap_or_default();
    json!({ "masking": c["masking"], "bet": c["bet"] })
}

/// A short fingerprint of the mask's settings and dataset, which the page echoes in `mask_stats`.
fn key_of(bids_dir: &str, settings: &Value) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (bids_dir, settings.to_string()).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The fingerprint of the mask the form holds now.
pub fn current_key(app: &App) -> Option<String> {
    let config = app.current_config().into_owned().ok()?;
    Some(key_of(&app.form.bids_dir, &mask_settings(&config)))
}

/// The `tui_mask` event: the recipe as `--mask` sections (and `--mask-combine`, `--mask-refine`),
/// the whole configuration for `qsmxt mask preview` (`config`), the dataset, and the viewer's state.
pub fn event(app: &App, config: &Result<qsmxt_engine::PipelineConfig, String>) -> Value {
    let mut e = json!({
        "event": "tui_mask",
        "focus": app.mask_in_focus(),
        "live": app.viewer.live,
        "request": app.viewer.request,
        "bids_dir": app.form.bids_dir,
        "config_file": app.form.config_file,
    });
    match config {
        Ok(c) => {
            let m = &c.masking;
            e["mask"] = m.sections.iter().map(|s| s.compact_spec()).collect();
            e["combine"] = m.combine.to_string().into();
            e["refine"] = m.refinements.iter().map(|op| op.compact_spec()).collect();
            e["key"] = key_of(&app.form.bids_dir, &mask_settings(c)).into();
            e["config"] = serde_json::to_value(c).unwrap_or_default();
        }
        Err(why) => e["error"] = why.clone().into(),
    }
    e
}

/// How the line under the keys reads: the preview's numbers, a quiet hint, or a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Hint,
    Failed,
}

/// What the viewer says while there is no dataset: a normal state, not an error.
pub const NEEDS_DATASET: &str = "Preview needs a dataset · set the BIDS directory on Input (or open one from the Files panel)";

/// The line under the keys: what the last preview found, or where it stands.
pub fn summary(app: &App) -> (String, Tone) {
    let v = &app.viewer;
    if app.form.bids_dir.trim().is_empty() {
        return (NEEDS_DATASET.into(), Tone::Hint);
    }
    if v.busy {
        return ("Previewing the mask…".into(), Tone::Info);
    }
    if let Some(e) = &v.error {
        return (format!("Preview failed: {e}"), Tone::Failed);
    }
    let Some(s) = &v.stats else {
        return ("No preview yet: p shows this mask in the viewer beside the terminal".into(), Tone::Hint);
    };
    let plural = |n: u64, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let mut parts = vec![format!("{:.1} mL", s.volume_ml), format!("{} voxels", thousands(s.voxels))];
    if let Some(p) = s.pieces {
        parts.push(plural(p, "piece", "pieces"));
    }
    if let Some(h) = s.holes {
        parts.push(plural(h, "hole", "holes"));
    }
    if let (Some(t), Ok(c)) = (s.threshold, app.current_config().as_ref()) {
        parts.push(threshold_text(c, t));
    }
    let mut text = format!("{}: {}", if s.edited { "Edited mask" } else { "Mask" }, parts.join(" · "));
    if current_key(app).as_deref() != Some(s.key.as_str()) {
        text.push_str(if v.live { " (updating)" } else { " (changed since: p to update)" });
    }
    (text, Tone::Info)
}

/// The threshold the first section's method used, named for the method.
fn threshold_text(config: &qsmxt_engine::PipelineConfig, t: f64) -> String {
    use qsmxt_engine::{MaskOp, MaskThresholdMethod as M};
    let t = if t.abs() >= 1e4 || (t != 0.0 && t.abs() < 1e-3) { format!("{t:.3e}") } else { format!("{t:.4}") };
    match config.masking.sections.first().map(|s| &s.generator) {
        Some(MaskOp::Threshold { method: M::Otsu, .. }) => format!("Otsu threshold {t}"),
        Some(MaskOp::Threshold { method: M::Percentile, value }) => format!("percentile {:.1} = {t}", value.unwrap_or_default()),
        _ => format!("threshold {t}"),
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn on_mask(app: &mut App) {
        app.active_tab = TAB_RECONSTRUCTION;
        app.sub_page[TAB_RECONSTRUCTION] = Some(Page::Masking);
        app.subtab_focus = false;
        app.tip_modal = None;
    }

    #[test]
    fn viewer_messages_are_read() {
        assert_eq!(viewer_set(&json!(true)).unwrap(), ViewerSet { linked: true, ..Default::default() });
        assert_eq!(viewer_set(&json!({"live": true})).unwrap(), ViewerSet { linked: true, live: Some(true), ..Default::default() });
        let mut a = App::new_for_trial();
        a.viewer.live = false;
        a.set_viewer(viewer_set(&json!({"live": true, "preview": true})).unwrap());
        assert_eq!((a.viewer.linked, a.viewer.live, a.viewer.request), (true, true, 1));
        assert!(viewer_set(&json!({"zoom": 1})).is_err());
        assert!(viewer_set(&json!(3)).is_err());
    }

    #[test]
    fn the_keys_work_only_when_linked_and_on_the_masking_rows() {
        let mut a = App::new_for_trial();
        on_mask(&mut a);
        let p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE);
        assert!(!a.handle_viewer_key(p), "not linked: native builds have no viewer");
        a.viewer.linked = true;
        assert!(a.viewer.live, "live preview is on by default");
        assert!(a.handle_viewer_key(p));
        assert_eq!(a.viewer.request, 1);
        let l = KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE);
        assert!(a.handle_viewer_key(l));
        assert!(!a.viewer.live);
        assert!(a.handle_viewer_key(l));
        assert!(a.viewer.live);
        assert_eq!(a.viewer.request, 2, "turning live preview on previews at once");
        a.subtab_focus = true;
        assert!(!a.handle_viewer_key(p), "on the sidebar, l moves");
        a.subtab_focus = false;
        a.active_tab = 0;
        assert!(!a.handle_viewer_key(p));
    }

    #[test]
    fn the_event_carries_the_recipe_and_a_config_the_preview_reads() {
        let mut a = App::new_for_trial();
        on_mask(&mut a);
        a.form.bids_dir = "/data/x".into();
        let config = crate::command::config_from_app(&a).map_err(|e| e.to_string());
        let e = event(&a, &config);
        assert_eq!(e["event"], "tui_mask");
        assert_eq!(e["focus"], true);
        assert!(e["mask"][0].as_str().unwrap().starts_with("phase-quality,threshold:otsu"), "{e}");
        let back: qsmxt_engine::PipelineConfig = serde_json::from_value(e["config"].clone()).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), e["config"]);
        assert_eq!(current_key(&a).as_deref(), e["key"].as_str());
        // The page's "use the mask edited by hand" and back, as flags.
        a.apply_page_message(crate::browser::parse(r#"{"flags": ["--use-custom-masks", "qsmxt-mask"]}"#).unwrap());
        assert_eq!(crate::command::config_from_app(&a).unwrap().masking.custom_mask_tool.as_deref(), Some("qsmxt-mask"));
        assert_ne!(current_key(&a).as_deref(), e["key"].as_str(), "the key follows the custom mask");
        a.apply_page_message(crate::browser::parse(r#"{"flags": ["--use-custom-masks="]}"#).unwrap());
        assert!(a.error_message.is_none(), "{:?}", a.error_message);
        assert_eq!(crate::command::config_from_app(&a).unwrap().masking.custom_mask_tool, None);
    }

    #[test]
    fn stats_show_with_the_threshold_and_go_stale_when_the_recipe_changes() {
        let mut a = App::new_for_trial();
        on_mask(&mut a);
        a.viewer.linked = true;
        assert_eq!(summary(&a), (NEEDS_DATASET.to_string(), Tone::Hint), "no dataset yet: a hint, not a failure");
        a.form.bids_dir = "/data/x".into();
        let key = current_key(&a).unwrap();
        a.set_mask_stats(MaskStats { voxels: 160_000, volume_ml: 1234.56, pieces: Some(1), holes: Some(2), threshold: Some(0.118),
                                     key, edited: false });
        let (text, tone) = summary(&a);
        assert_eq!(tone, Tone::Info);
        assert_eq!(text, "Mask: 1234.6 mL · 160,000 voxels · 1 piece · 2 holes · Otsu threshold 0.1180");
        a.apply_page_message(crate::browser::parse(r#"{"set_mask": "magnitude,threshold:fixed:0.3"}"#).unwrap());
        assert!(summary(&a).0.ends_with("(updating)"), "live preview is on: {}", summary(&a).0);
        a.viewer.live = false;
        assert!(summary(&a).0.ends_with("(changed since: p to update)"), "{}", summary(&a).0);
        a.set_mask_error("no such run".into());
        assert_eq!(summary(&a).1, Tone::Failed);
        assert!(a.error_message.as_deref().unwrap().contains("no such run"));
        a.set_mask_stats(a.viewer.stats.clone().unwrap());
        assert!(a.error_message.is_none(), "a preview that works clears its error");
    }
}
