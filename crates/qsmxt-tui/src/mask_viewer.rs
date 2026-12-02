//! The browser build's mask viewer: the page's Mask preview panel follows the Masking section,
//! and the TUI stays where the mask is edited ([`crate::browser`] carries the messages).
//!
//! The page says it has a viewer (`"viewer": true`); from then on the Masking section starts with
//! a Preview mask button, which opens the page's Mask preview on this mask, and under it what the
//! last preview found (volume, voxels, pieces, holes, the threshold used). Live preview is the
//! panel's (its Live box, on by default, mirrored here). Each change of the mask's settings, of
//! focus, of live preview or a press of the button is told to the page as a `tui_mask` event
//! ([`event`]); the page previews and answers with `mask_stats` or `mask_error`. Native builds
//! have no page: the viewer is never linked, so nothing here shows or is sent.

use std::hash::{Hash, Hasher};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::app::{App, Page, TAB_RECONSTRUCTION};

/// The viewer as the TUI knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskViewer {
    /// The page has a mask viewer (it said so): the keys and the statistics show.
    pub linked: bool,
    /// Live preview: while its panel is open, the page previews every change of the mask's
    /// settings. The panel's Live box sets it; on by default.
    pub live: bool,
    /// Bumped by the Preview mask button: the page previews when the number changes.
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
    /// The run the preview is of (a key, `sub-1_MEGRE`).
    #[serde(default)]
    pub run: Option<String>,
}

/// What a `viewer` message sets: `true`/`false`, or `{"live": …, "busy": …, "preview": true}`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewerSet {
    pub linked: bool,
    pub live: Option<bool>,
    pub busy: Option<bool>,
    /// Ask for a preview, as the Preview mask button does.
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

    /// The Preview mask button: asks the page to show this mask now (nothing without a dataset).
    pub fn preview_mask(&mut self) {
        if self.viewer.linked && !self.form.bids_dir.trim().is_empty() {
            self.viewer.request += 1;
        }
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
    json!({ "masking": config.masking, "bet": config.bet })
}

/// What a key was last worked out for, and the key: drawing asks for it every frame, and the
/// settings seldom change between frames (a comparison instead of serialising and hashing).
type KeyCache = Option<(String, qsmxt_engine::config::MaskingConfig, qsmxt_engine::config::BetConfig, String)>;
thread_local! {
    static KEY_CACHE: std::cell::RefCell<KeyCache> = const { std::cell::RefCell::new(None) };
}

/// The fingerprint of `config`'s mask settings on `bids_dir`, from the cache when they are the same.
fn cached_key(bids_dir: &str, config: &qsmxt_engine::PipelineConfig) -> String {
    KEY_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((dir, masking, bet, key)) = cache.as_ref() {
            if dir == bids_dir && *masking == config.masking && *bet == config.bet {
                return key.clone();
            }
        }
        let key = key_of(bids_dir, &mask_settings(config));
        *cache = Some((bids_dir.to_string(), config.masking.clone(), config.bet.clone(), key.clone()));
        key
    })
}

/// A short fingerprint of the mask's settings and dataset, which the page echoes in `mask_stats`.
fn key_of(bids_dir: &str, settings: &Value) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (bids_dir, settings.to_string()).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// The fingerprint of the mask the form holds now.
pub fn current_key(app: &App) -> Option<String> {
    let config = app.current_config();
    let config = config.as_ref().as_ref().ok()?;
    Some(cached_key(&app.form.bids_dir, config))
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
    // The runs the TUI's run selection includes (its Input tab's tree or patterns), as `qsmxt run`
    // takes them: the preview offers only those.
    let (include, exclude) = app.filter_state.get_include_exclude();
    e["include"] = include.map_or(Value::Null, |p| p.into());
    e["exclude"] = exclude.map_or(Value::Null, |p| p.into());
    match config {
        Ok(c) => {
            let m = &c.masking;
            e["mask"] = m.sections.iter().map(|s| s.compact_spec()).collect();
            e["combine"] = m.combine.to_string().into();
            e["refine"] = m.refinements.iter().map(|op| op.compact_spec()).collect();
            e["key"] = cached_key(&app.form.bids_dir, c).into();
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
        return ("No preview yet: Preview mask shows this mask beside the terminal".into(), Tone::Hint);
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
    let of = s.run.as_deref().map_or(String::new(), |r| format!(" of {}", r.replace('_', " · ")));
    let mut text = format!("{}{of}: {}", if s.edited { "Edited mask" } else { "Mask" }, parts.join(" · "));
    if current_key(app).as_deref() != Some(s.key.as_str()) {
        text.push_str(if v.live { " (updating)" } else { " (changed since: Preview mask updates it)" });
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
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
    fn the_button_heads_the_masking_section_and_asks_for_a_preview() {
        let mut a = App::new_for_trial();
        on_mask(&mut a);
        assert!(!a.rows().contains(&crate::app::PipelineRow::PreviewMaskButton), "no viewer (native): no button");
        a.viewer.linked = true;
        assert_eq!(a.rows()[..2], [crate::app::PipelineRow::PreviewMaskButton, crate::app::PipelineRow::MaskPreviewStats]);
        assert_eq!(a.focused_row(), Some(crate::app::PipelineRow::PreviewMaskButton));
        a.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.viewer.request, 0, "no dataset: nothing to preview");
        a.form.bids_dir = "/data/x".into();
        a.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.viewer.request, 1);
        for c in ['p', 'l'] {
            a.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!((a.viewer.request, a.viewer.live), (1, true), "p and l are not keys of the viewer");
        // One click presses it, wherever focus was (another row, or the sections).
        a.set_focus(3);
        a.subtab_focus = true;
        a.hits.add(ratatui::layout::Rect::new(0, 5, 40, 10), crate::mouse::Hit::Rows { scroll: 0 });
        a.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), column: 4, row: 5,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(a.viewer.request, 2, "the first click previews");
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
                                     key, edited: false, run: None });
        let (text, tone) = summary(&a);
        assert_eq!(tone, Tone::Info);
        assert_eq!(text, "Mask: 1234.6 mL · 160,000 voxels · 1 piece · 2 holes · Otsu threshold 0.1180");
        a.apply_page_message(crate::browser::parse(r#"{"set_mask": "magnitude,threshold:fixed:0.3"}"#).unwrap());
        assert!(summary(&a).0.ends_with("(updating)"), "live preview is on: {}", summary(&a).0);
        a.viewer.live = false;
        assert!(summary(&a).0.ends_with("(changed since: Preview mask updates it)"), "{}", summary(&a).0);
        a.set_mask_error("no such run".into());
        assert_eq!(summary(&a).1, Tone::Failed);
        assert!(a.error_message.as_deref().unwrap().contains("no such run"));
        a.set_mask_stats(a.viewer.stats.clone().unwrap());
        assert!(a.error_message.is_none(), "a preview that works clears its error");
    }
}
