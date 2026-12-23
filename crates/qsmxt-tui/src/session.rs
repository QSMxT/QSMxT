//! The last session: the form's settings and Input paths, kept in `~/.qsmxt/last-session.toml`
//! while the TUI runs (a second after each change, and on exit), so closing the TUI never loses
//! them. The next launch offers them back; it never applies them unasked (no setting changes
//! silently).
//!
//! The file is a `pipeline_config.toml` (the settings the pipeline uses) with a `[last_session]`
//! table: when it was written and the Input paths, which are session state rather than settings.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use qsmxt_engine::PipelineConfig;

use crate::app::App;

/// The table that holds the session state.
const TABLE: &str = "last_session";

/// How long the form stays unchanged before it is written.
const DEBOUNCE: Duration = Duration::from_secs(1);

/// The session state kept beside the settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paths {
    /// When it was written (RFC 3339).
    pub saved: String,
    pub bids_dir: String,
    pub output_dir: String,
    pub config_file: String,
    /// The pipeline open on the Pipeline tab: `builtin:<id>`, `draft`, `saved:<file>`, or empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub open: String,
    /// The untitled draft, when there is one: the built-in it started from, its settings and its
    /// settings when it started (TOML), so it survives closing the TUI.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub draft_from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub draft_config: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub draft_start: String,
    /// The Variants tab's sweep or variant name (JSON), when one is set.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub variants: String,
}

/// A last session as read back.
#[derive(Debug, Clone)]
pub struct Session {
    pub paths: Paths,
    pub config: PipelineConfig,
}

/// The file: `$QSMXT_SESSION_FILE`, else `~/.qsmxt/last-session.toml`.
fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("QSMXT_SESSION_FILE") {
        return Some(PathBuf::from(p));
    }
    qsmxt_io::home::qsmxt_dir().map(|d| d.join("last-session.toml"))
}

/// The file's text for `config` and the Input paths `paths` (without the time, so that an
/// unchanged form is recognised as unchanged).
fn render(paths: &Paths, config: &PipelineConfig) -> Option<String> {
    let mut table = config.used_table().ok()?;
    table.insert(TABLE.into(), toml::Value::try_from(paths).ok()?);
    let header = qsmxt_engine::config::settings_file_header(qsmxt_io::version::describe_version());
    Some(format!("{header}{}", toml::to_string(&table).ok()?))
}

/// The last session, if there is one that can be read.
pub fn load() -> Option<Session> {
    let text = fs_err::read_to_string(path()?).ok()?;
    let mut table: toml::Table = toml::from_str(&text).ok()?;
    let paths: Paths = table.remove(TABLE)?.try_into().ok()?;
    let (config, _) = PipelineConfig::from_toml_noting(&toml::to_string(&table).ok()?).ok()?;
    Some(Session { paths, config })
}

/// What a session would write for the form as it is, without the time; `None` while the form
/// builds no config.
fn current(app: &App) -> Option<(Paths, PipelineConfig)> {
    let config = crate::command::config_from_app(app).ok()?;
    let f = &app.form;
    let lib = &app.pipelines.library;
    use crate::custom_pipelines::Opened;
    let open = match &lib.open {
        Some(Opened::BuiltIn(id)) => format!("builtin:{id}"),
        Some(Opened::Draft) => "draft".into(),
        Some(Opened::Saved(p)) => format!("saved:{}", p.display()),
        None => String::new(),
    };
    let toml = |c: &PipelineConfig| c.to_toml().unwrap_or_default();
    let paths = Paths {
        saved: String::new(), bids_dir: f.bids_dir.clone(), output_dir: f.output_dir.clone(), config_file: f.config_file.clone(),
        open,
        draft_from: lib.draft.as_ref().map(|d| d.from.to_string()).unwrap_or_default(),
        draft_config: lib.draft.as_ref().map(|d| toml(&d.config)).unwrap_or_default(),
        draft_start: lib.draft.as_ref().map(|d| toml(&d.start)).unwrap_or_default(),
        variants: if app.variants.sweeping() || !app.variants.name.trim().is_empty() {
            serde_json::to_string(&app.variants).unwrap_or_default()
        } else {
            String::new()
        },
    };
    Some((paths, config))
}

/// Write the session now. Best effort: a read-only home just means it is not kept.
fn write(paths: &Paths, config: &PipelineConfig) {
    let Some(path) = path() else { return };
    let paths = Paths { saved: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), ..paths.clone() };
    let Some(text) = render(&paths, config) else { return };
    if let Some(dir) = path.parent() {
        if fs_err::create_dir_all(dir).is_err() {
            return;
        }
    }
    let tmp = path.with_extension("toml.tmp");
    if fs_err::write(&tmp, text).is_ok() {
        let _ = fs_err::rename(&tmp, &path);
    }
}

/// The TUI's side of the last session: whether its offer is still open, and what was last
/// written.
#[derive(Debug, Default)]
pub struct SessionState {
    /// The restore offer has not been answered: nothing is written until it is, so the last
    /// session is not lost by opening the TUI.
    pub offer_open: bool,
    /// What was last written (or found at launch), less the time.
    written: Option<String>,
    /// When the form first differed from what was written.
    changed_at: Option<Instant>,
}

impl App {
    /// At launch: offer the last session back, when there is one that differs from a fresh form
    /// (settings that differ from QSMxT's defaults, or Input paths).
    pub fn offer_last_session(&mut self) {
        let Some(s) = load() else { return };
        let changed = qsmxt_engine::saved_pipeline::differences(&PipelineConfig::default(), &s.config).len();
        let p = &s.paths;
        if changed == 0 && p.bids_dir.is_empty() && p.output_dir.is_empty() && p.config_file.is_empty() && p.variants.is_empty() {
            return;
        }
        let when = chrono::DateTime::parse_from_rfc3339(&p.saved).ok()
            .map(|t| t.with_timezone(&chrono::Local).format("%-d %b %H:%M").to_string());
        let what = match changed {
            0 => "the same settings as the defaults".to_string(),
            1 => "1 setting differs from the defaults".to_string(),
            n => format!("{n} settings differ from the defaults"),
        };
        let detail = when.map_or(what.clone(), |w| format!("{w}, {what}"));
        self.session.offer_open = true;
        self.choice_modal = Some(crate::app::ChoiceModal::new(
            crate::app::Choice::RestoreSession,
            "Last session",
            format!("Restore the settings from your last session ({detail})?"),
            &["Restore", "Start fresh"],
        ));
    }

    /// The restore offer answered: Restore sets the form to the last session's settings and Input
    /// paths; Start fresh leaves the form as it is. Either way the session is kept from now on.
    pub fn answer_last_session(&mut self, restore: bool) {
        self.session.offer_open = false;
        if !restore {
            return;
        }
        let Some(s) = load() else { return };
        self.set_form_from_config(&s.config);
        self.form.bids_dir = s.paths.bids_dir.clone();
        self.form.output_dir = s.paths.output_dir.clone();
        self.form.config_file = s.paths.config_file.clone();
        // The restored form already has the file's settings and any changes made since.
        self.settings_file_tried = self.form.config_file.trim().to_string();
        self.settings_file_loaded = self.settings_file_tried.clone();
        self.restore_pipeline(&s.paths);
        if let Ok(v) = serde_json::from_str::<crate::variants::VariantsState>(&s.paths.variants) {
            let dir = self.variants.dir.take();
            self.variants = v;
            self.variants.dir = dir;
            self.variants.normalise();
        }
        self.status_message = Some("Settings from your last session restored".into());
    }

    /// The Pipeline tab's open pipeline and draft, as the session left them.
    fn restore_pipeline(&mut self, p: &Paths) {
        use crate::custom_pipelines::{Draft, Opened};
        let builtin = |id: &str| qsmxt_engine::pipelines::ids().into_iter().find(|i| *i == id);
        let read = |t: &str| PipelineConfig::from_toml(t).ok();
        if let (Some(from), Some(config), Some(start)) = (builtin(&p.draft_from), read(&p.draft_config), read(&p.draft_start)) {
            self.pipelines.library.draft = Some(Draft { from, config, start });
        }
        let open = match p.open.split_once(':') {
            Some(("builtin", id)) => builtin(id).map(Opened::BuiltIn),
            Some(("saved", path)) => Some(Opened::Saved(PathBuf::from(path))),
            _ if p.open == "draft" && self.pipelines.library.draft.is_some() => Some(Opened::Draft),
            _ => None,
        };
        if let Some(o) = open {
            self.opened(o);
        }
        self.refresh_custom(true);
    }

    /// Keep the session: write it once the form has stayed the same for a second since it changed,
    /// or at once with `now` (on exit). Nothing is written while the restore offer is open.
    pub fn keep_session(&mut self, now: bool) {
        // Only `qsmxt tui`'s session is kept: a task's settings are not the next run's.
        if self.session.offer_open || self.design.is_some() || self.convert.is_some() {
            return;
        }
        let Some((paths, config)) = current(self) else { return };
        let Some(text) = render(&paths, &config) else { return };
        if self.session.written.as_deref() == Some(text.as_str()) {
            self.session.changed_at = None;
            return;
        }
        let since = *self.session.changed_at.get_or_insert_with(Instant::now);
        if now || since.elapsed() >= DEBOUNCE {
            write(&paths, &config);
            self.session.written = Some(text);
            self.session.changed_at = None;
        }
    }
}

#[cfg(test)]
mod tests;
