//! The Variants tab's keys ([`crate::variants`]): the name, the axes (`a`, Enter, `x`, and `v` on
//! a Reconstruction row), the pipelines also run (`Space` or Enter ticks one), the variants
//! (`Space` leaves one out, `!` its advice, Enter its methods), saving (`s`/`S`) and the run's
//! summary (F5); and the mouse, a click doing what a row's key does.

use super::*;
use crate::variants::{axis_label, sweepable, value_name, Listed, Listing};
use serde_json::Value;

/// A row of the Variants tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VRow {
    /// The sweep's name, or the variant one run is kept as.
    Name,
    Axis(usize),
    AddAxis,
    /// A pipeline of the "Also run" list, ticked or not, by its place in
    /// [`Listing::candidates`].
    Pipeline(usize),
    SkipInvalid,
    MaxVariants,
    /// A variant of the listing, by its place.
    Variant(usize),
}

/// What the F5 summary's first button does besides running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepRun {
    pub skip_invalid: bool,
    pub replace: bool,
}

impl App {
    /// The Variants tab's rows for `listing`, in order.
    pub fn variant_rows(&self, listing: &Listing) -> Vec<VRow> {
        let v = &self.variants;
        let mut rows = vec![VRow::Name];
        rows.extend((0..v.axes.len()).map(VRow::Axis));
        rows.push(VRow::AddAxis);
        rows.extend((0..listing.candidates.len()).map(VRow::Pipeline));
        if v.sweeping() {
            rows.extend([VRow::SkipInvalid, VRow::MaxVariants]);
            rows.extend((0..listing.variants.len()).map(VRow::Variant));
        }
        rows
    }

    pub(super) fn handle_variants_tab_key(&mut self, key: KeyEvent) {
        if self.variants.editing.is_some() {
            return self.variants_edit_key(key);
        }
        let listing = self.variant_listing();
        let rows = self.variant_rows(&listing);
        let n = rows.len();
        self.variants.focus = self.variants.focus.min(n.saturating_sub(1));
        let row = rows[self.variants.focus];
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            _ if self.switch_tab(key) => {}
            KeyCode::F(5) => self.try_run(),
            KeyCode::Up | KeyCode::Char('k') if self.variants.focus == 0 => self.tab_focus = true,
            KeyCode::Up | KeyCode::Char('k') => self.variants.focus -= 1,
            KeyCode::Down | KeyCode::Char('j') => self.variants.focus = (self.variants.focus + 1).min(n - 1),
            KeyCode::Home => self.variants.focus = 0,
            KeyCode::End => self.variants.focus = n - 1,
            KeyCode::Char('a') => self.open_axis_picker(),
            KeyCode::Char('s') => self.save_sweep(),
            KeyCode::Char('S') => {
                self.variants.focus = 0;
                self.variants.editing = Some((self.variants.name.clone(), crate::app::char_len(&self.variants.name)));
                self.variants.save_after = true;
            }
            KeyCode::Char('!') => match row {
                VRow::Variant(i) => self.variant_advice(&listing.variants[i].slug),
                _ => self.status_message = Some("! on a variant shows the advice for its settings".into()),
            },
            KeyCode::Char('x') | KeyCode::Delete => match row {
                VRow::Axis(i) => {
                    let key = self.variants.axes[i].key.clone();
                    self.variants.set_axis(&key, vec![]);
                    self.status_message = Some(format!("{} is no longer swept", axis_label(&key)));
                }
                VRow::Pipeline(i) if self.variants.also_run.contains(&listing.candidates[i].id) => {
                    self.toggle_also(&listing.candidates[i].id);
                }
                _ => {}
            },
            KeyCode::Char(' ') => match row {
                VRow::Variant(i) => self.toggle_excluded(&listing, i),
                VRow::Pipeline(i) => self.toggle_also(&listing.candidates[i].id),
                VRow::SkipInvalid => self.variants.skip_invalid = !self.variants.skip_invalid,
                _ => {}
            },
            KeyCode::Enter => match row {
                VRow::Name | VRow::MaxVariants => {
                    let text = if row == VRow::Name { self.variants.name.clone() } else { self.variants.max_variants.map(|m| m.to_string()).unwrap_or_default() };
                    let cursor = crate::app::char_len(&text);
                    self.variants.editing = Some((text, cursor));
                }
                VRow::Axis(i) => {
                    let key = self.variants.axes[i].key.clone();
                    self.open_axis_modal(&key);
                }
                VRow::AddAxis => self.open_axis_picker(),
                VRow::Pipeline(i) => self.toggle_also(&listing.candidates[i].id),
                VRow::SkipInvalid => self.variants.skip_invalid = !self.variants.skip_invalid,
                VRow::Variant(i) => {
                    // Its methods and graph, on the Methods tab.
                    match listing.running().position(|v| v.slug == listing.variants[i].slug) {
                        Some(p) => {
                            self.variants.methods_pick = p + 2;
                            self.active_tab = TAB_METHODS;
                            self.reset_view();
                        }
                        None => self.status_message = Some("This variant does not run: nothing to show".into()),
                    }
                }
            },
            _ => {}
        }
    }

    /// Keys while the name or the most variants is typed: Enter keeps it, Esc leaves it.
    fn variants_edit_key(&mut self, key: KeyEvent) {
        let Some((text, cursor)) = self.variants.editing.as_mut() else { return };
        match key.code {
            KeyCode::Esc => {
                self.variants.editing = None;
                self.variants.save_after = false;
            }
            KeyCode::Enter => {
                let (text, _) = self.variants.editing.take().expect("checked above");
                let text = text.trim().to_string();
                if self.variants.focus == 0 {
                    if !text.is_empty() {
                        if let Err(e) = qsmxt_engine::saved_pipeline::slug(&text) {
                            self.variants.save_after = false;
                            return self.error_message = Some(e);
                        }
                    }
                    self.variants.name = text;
                    self.variants.confirmed = false;
                    if std::mem::take(&mut self.variants.save_after) {
                        self.save_sweep();
                    }
                } else if text.is_empty() {
                    self.variants.max_variants = None;
                } else {
                    match text.parse::<usize>() {
                        Ok(n) if n > 0 => self.variants.max_variants = Some(n),
                        _ => self.error_message = Some(format!("Most variants: {text} is not a whole number above 0")),
                    }
                }
            }
            _ => edit_line(text, cursor, key),
        }
    }

    /// `s`: write the sweep to the saved sweeps.
    fn save_sweep(&mut self) {
        if !self.variants.sweeping() {
            self.error_message = Some("Nothing to save: add an axis (a) or tick a pipeline under Also run first".into());
            return;
        }
        let listing = self.variant_listing();
        match self.variants.save(&listing) {
            Ok(p) => self.status_message = Some(format!("Sweep saved to {}", p.display())),
            Err(e) => self.error_message = Some(e),
        }
    }

    /// `Space` on a variant: leave its combination out, or back in. A pipeline also run is
    /// unticked under Also run instead.
    fn toggle_excluded(&mut self, listing: &Listing, i: usize) {
        let v = &listing.variants[i];
        if v.also.is_some() {
            self.status_message = Some("Untick it under Also run to stop running a pipeline".into());
            return;
        }
        let combo: std::collections::BTreeMap<String, Value> = v.axis_values.iter().cloned().collect();
        let st = &mut self.variants;
        if v.state == Listed::Excluded {
            st.exclude.retain(|ex| !ex.iter().all(|(k, x)| combo.get(k) == Some(x)));
        } else {
            st.exclude.push(combo);
        }
        st.confirmed = false;
    }

    /// `v` on a Reconstruction row: sweep its setting.
    pub(crate) fn sweep_focused_row(&mut self) {
        let Some(path) = self.focused_row().and_then(|r| crate::recommend::row_path(&r)) else { return };
        if !sweepable(path) {
            self.status_message = Some(format!("{} cannot be swept here: use a sweep file (qsmxt sweep init)", axis_label(path)));
            return;
        }
        self.open_axis_modal(path);
    }

    /// The pop-up that chooses an axis's values: ticks for a choice or a switch, a list for the rest.
    pub(crate) fn open_axis_modal(&mut self, path: &str) {
        let Some(setting) = qsmxt_engine::schema::setting(path) else { return };
        let current = self.current_config().as_ref().as_ref().ok().and_then(|c| qsmxt_engine::schema::get(c, path));
        let chosen: Vec<Value> = self.variants.axis(path).map(|a| a.values.clone())
            .unwrap_or_else(|| current.into_iter().collect());
        let options: Vec<Value> = match &setting.value_type {
            qsmxt_engine::schema::ValueType::Bool => vec![Value::Bool(true), Value::Bool(false)],
            qsmxt_engine::schema::ValueType::Enum { options } => options.iter().map(|o| o.value.clone()).collect(),
            _ => vec![],
        };
        let choices = options.into_iter().map(|v| {
            let on = chosen.contains(&v);
            (value_name(path, &v), v, on)
        }).collect();
        let text = chosen.iter().map(|v| match v { Value::String(s) => s.clone(), o => o.to_string() }).collect::<Vec<_>>().join(", ");
        let cursor = crate::app::char_len(&text);
        self.axis_modal = Some(AxisModal { path: path.to_string(), title: format!("Sweep {}", setting.full_label), choices, text, cursor, at: 0 });
    }

    pub(super) fn handle_axis_modal_key(&mut self, key: KeyEvent) {
        let Some(m) = self.axis_modal.as_mut() else { return };
        match key.code {
            KeyCode::Esc => self.axis_modal = None,
            KeyCode::Enter => {
                let m = self.axis_modal.take().expect("checked above");
                if let Err(e) = self.apply_axis_modal(&m) {
                    self.error_message = Some(e);
                    self.axis_modal = Some(m);
                }
            }
            KeyCode::Up | KeyCode::Char('k') if !m.choices.is_empty() => m.at = m.at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') if !m.choices.is_empty() => m.at = (m.at + 1).min(m.choices.len() - 1),
            KeyCode::Char(' ') | KeyCode::Char('x') if !m.choices.is_empty() => {
                let at = m.at;
                m.choices[at].2 = !m.choices[at].2;
            }
            _ if m.choices.is_empty() => edit_line(&mut m.text, &mut m.cursor, key),
            _ => {}
        }
    }

    /// The axis the pop-up chose: each value checked as a config file's would be; none removes it.
    fn apply_axis_modal(&mut self, m: &AxisModal) -> Result<(), String> {
        let values: Vec<Value> = if m.choices.is_empty() {
            if m.text.trim().is_empty() {
                vec![]
            } else {
                qsmxt_engine::sweep::axis_from_flag(&format!("{}={}", m.path, m.text))?.values.into_iter().map(|v| v.value).collect()
            }
        } else {
            m.choices.iter().filter(|c| c.2).map(|c| c.1.clone()).collect()
        };
        let base = self.current_config().into_owned()?;
        for v in &values {
            let mut c = base.clone();
            qsmxt_engine::schema::set(&mut c, &m.path, v.clone()).map_err(|e| format!("{}: {e}", axis_label(&m.path)))?;
        }
        let n = values.len();
        self.variants.set_axis(&m.path, values);
        self.status_message = Some(match n {
            0 => format!("{} is no longer swept", axis_label(&m.path)),
            n => format!("Sweeping {} over {n} value(s): the Variants tab lists the variants", axis_label(&m.path)),
        });
        Ok(())
    }

    /// `a`: choose a setting to sweep, among those that apply to the base and are not swept yet.
    fn open_axis_picker(&mut self) {
        let Ok(config) = self.current_config().into_owned() else { return };
        let visible = self.visible_settings(&config);
        let paths: Vec<String> = qsmxt_engine::schema::settings().iter()
            .filter(|s| visible.contains(s.path) && sweepable(s.path) && self.variants.axis(s.path).is_none())
            .map(|s| s.path.to_string()).collect();
        let options = paths.iter().map(|p| axis_label(p)).collect();
        let help = paths.iter().map(|p| qsmxt_engine::schema::setting(p).map(|s| s.help.to_string()).unwrap_or_default()).collect();
        self.algo_modal = Some(AlgoModal {
            target: AlgoModalTarget::AddAxis(paths), title: "Sweep a setting".into(), options, help, cursor: 0, offset: Default::default(),
        });
    }

    /// A click on row `i` of the tab: focus it, then do what its key does. A tick box ticks and
    /// a value to edit opens on the first click; anything else (adding an axis, a variant's
    /// methods) needs a second click, on the row already focused.
    pub(crate) fn click_variant_row(&mut self, i: usize) {
        if self.variants.editing.is_some() {
            if self.variants.focus == i {
                return;
            }
            // Typing elsewhere ends as Enter ends it, keeping the text.
            self.handle_variants_tab_key(KeyEvent::from(KeyCode::Enter));
        }
        let listing = self.variant_listing();
        let Some(&row) = self.variant_rows(&listing).get(i) else { return };
        let again = self.variants.focus == i && !self.tab_focus;
        self.tab_focus = false;
        self.variants.focus = i;
        let code = match row {
            VRow::Pipeline(_) | VRow::SkipInvalid => Some(KeyCode::Char(' ')),
            VRow::Name | VRow::MaxVariants | VRow::Axis(_) => Some(KeyCode::Enter),
            VRow::AddAxis | VRow::Variant(_) => again.then_some(KeyCode::Enter),
        };
        if let Some(code) = code {
            self.handle_variants_tab_key(KeyEvent::from(code));
        }
    }

    /// A click on choice `i` of the axis pop-up: it ticks, as `Space` on it does.
    pub(crate) fn click_axis_choice(&mut self, i: usize) {
        let Some(m) = self.axis_modal.as_mut() else { return };
        if let Some(c) = m.choices.get_mut(i) {
            c.2 = !c.2;
            m.at = i;
        }
    }

    /// `!` on a variant: the advice pop-up for that variant's settings (every rule they depart
    /// from). Applying it gives the variant settings of its own; the base is not changed.
    pub(crate) fn variant_advice(&mut self, slug: &str) {
        let listing = self.variant_listing();
        let Some(v) = listing.variants.iter().find(|v| v.slug == slug) else { return };
        let view = qsmxt_engine::recommendations::reference_values(&v.config, &self.rule_facts());
        let mut here: Vec<_> = view.iter().filter(|r| r.departs && !r.dismissed).cloned().collect();
        if here.is_empty() {
            self.status_message = Some(format!("{slug}: its settings follow every rule"));
            return;
        }
        here.sort_by_key(|r| std::cmp::Reverse(r.strength));
        let offer = qsmxt_engine::advice::Offer::details(here).with_authors(&view);
        let mut modal: crate::recommend::AdviceModal = offer.into();
        modal.variant = Some(slug.to_string());
        self.rec_modal = Some(modal);
    }

    /// A variant's advice pop-up applied: the ticked changes become that variant's own settings.
    pub(crate) fn apply_variant_advice(&mut self, slug: &str, offer: &qsmxt_engine::advice::Offer) {
        let listing = self.variant_listing();
        let Some(v) = listing.variants.iter().find(|v| v.slug == slug) else { return };
        let (off, items) = qsmxt_engine::advice::decide::items(offer, false);
        let facts = self.rule_facts();
        let mut c = v.config.clone();
        for (setting, _) in &off {
            let _ = qsmxt_engine::schema::set(&mut c, setting, Value::Bool(false));
        }
        for item in &items {
            if let Some((value, _)) = &item.pick {
                let _ = qsmxt_engine::recommendations::apply(&mut c, &item.finding.rule, value.as_ref(), &facts);
            }
        }
        let changed = qsmxt_engine::saved_pipeline::differences(&v.config, &c);
        if changed.is_empty() {
            self.status_message = Some(format!("{slug}: nothing changed"));
            return;
        }
        let own = self.variants.overrides.entry(slug.to_string()).or_default();
        for d in &changed {
            if let Some(value) = qsmxt_engine::schema::get(&c, d.path) {
                own.insert(d.path.to_string(), value);
            }
        }
        self.variants.confirmed = false;
        let what: Vec<String> = changed.iter().map(|d| format!("{} {}", d.label, d.to)).collect();
        self.status_message = Some(format!("{slug} now has settings of its own: {}", what.join(", ")));
    }

    /// F5 with a sweep: the in-page summary first (what runs, its peak, the steps shared), with
    /// the run's own questions as its first button (skip the variants the scan cannot run,
    /// replace results made with other settings). `true` when it asked.
    pub(crate) fn ask_sweep(&mut self) -> bool {
        if !self.variants.sweeping() || std::mem::take(&mut self.variants.confirmed) {
            return false;
        }
        let listing = self.variant_listing();
        if !listing.problems.is_empty() {
            self.error_message = Some(format!("The sweep cannot be expanded: {}", listing.problems.join("; ")));
            return true;
        }
        let run: Vec<_> = listing.running().collect();
        let refused: Vec<_> = listing.variants.iter().filter(|v| matches!(v.state, Listed::Refused(_))).collect();
        let skip = self.variants.skip_invalid;
        if run.is_empty() && (skip || refused.is_empty()) {
            self.error_message = Some("No variant to run: every one is left out".into());
            return true;
        }
        let max = self.variants.max_variants.unwrap_or(qsmxt_engine::sweep::MAX_VARIANTS);
        if run.len() > max {
            self.error_message = Some(format!("{} variants, more than the limit of {max}: raise Most variants on the Variants tab", run.len()));
            return true;
        }
        let runs = self.filter_state.tree.as_ref().map_or(1, |t| t.selected_runs().max(1));
        let mut text = format!("Sweep '{}': {} variant(s) × {runs} run(s), peak about {} per run.",
            self.variants.sweep_name(), run.len(), qsmxt_engine::memory::format_bytes(listing.peak()));
        text.push_str(&format!(" {}", self.sweep_steps(&listing)));
        if run.len() > qsmxt_engine::sweep::WARN_VARIANTS {
            text.push_str(&format!(" That is {} runs to compute.", run.len() * runs));
        }
        let dups = listing.variants.iter().filter(|v| matches!(v.state, Listed::Duplicate(_))).count();
        if dups > 0 {
            text.push_str(&format!(" {dups} variant(s) compute the same as another and run once."));
        }
        let replace = listing.running().any(|v| v.status == "other settings");
        if replace {
            text.push_str(" Some variants hold results made with other settings.");
        }
        let ask_skip = !refused.is_empty() && !skip;
        if ask_skip {
            let names: Vec<&str> = refused.iter().map(|v| v.slug.as_str()).collect();
            text.push_str(&format!(" {} cannot run on {}.", names.join(", "), listing.scan));
        }
        let buttons: &[&'static str] = match (ask_skip, replace) {
            (false, false) => &["Run", "Cancel"],
            (true, false) => &["Skip those and run", "Cancel"],
            (false, true) => &["Replace results and run", "Cancel"],
            (true, true) => &["Skip those, replace results and run", "Cancel"],
        };
        self.variants.pending = Some(SweepRun { skip_invalid: ask_skip, replace });
        self.choice_modal = Some(ChoiceModal::new(Choice::RunSweep, "Run the sweep", text, buttons));
        true
    }

    /// The steps the variants compute per run, and how many fewer than run alone, on the run read.
    fn sweep_steps(&self, listing: &Listing) -> String {
        let Some(run) = self.pipeline_view_run() else {
            return "Choose a run on the Input tab to count the steps the variants share.".into();
        };
        let configs: Vec<&qsmxt_engine::PipelineConfig> = listing.running().map(|v| &v.config).collect();
        let variants: Vec<qsmxt_io::executor::sweep::VariantRun> = configs.iter().zip(listing.running()).map(|(c, v)| qsmxt_io::executor::sweep::VariantRun {
            config: c, output: qsmxt_io::bids::derivatives::DerivativeOutputs::new(std::path::Path::new(".")), name: v.slug.clone(), applied: Default::default(),
        }).collect();
        let segments = qsmxt_io::executor::sweep::plan(std::slice::from_ref(run), &variants);
        let computed: usize = segments.iter().map(|s| s.steps.len()).sum();
        let alone: usize = segments.iter().map(|s| s.steps.len() * s.variants.len()).sum();
        format!("{computed} steps to compute per run, {} fewer than running each variant alone.", alone - computed)
    }

    /// The summary answered: the first button runs (with what it said).
    pub(crate) fn answer_sweep(&mut self, answer: usize) {
        let Some(p) = self.variants.pending.take() else { return };
        if answer != 0 {
            return;
        }
        self.variants.skip_invalid |= p.skip_invalid;
        self.variants.replace |= p.replace;
        if !self.variants.as_flags() {
            let listing = self.variant_listing();
            if let Err(e) = self.variants.save(&listing) {
                self.error_message = Some(format!("The sweep file could not be written: {e}"));
                return;
            }
        }
        self.variants.confirmed = true;
        self.try_run();
    }

    /// F5 with a variant named on the Variants tab whose results were made with other settings:
    /// ask to replace them. `true` when it asked.
    pub(crate) fn ask_named_variant(&mut self) -> bool {
        let name = self.variants.name.trim().to_string();
        if self.variants.replace || name.is_empty() {
            return false;
        }
        let (Ok(variant), Ok(config)) = (qsmxt_io::variants::Variant::new(&name), crate::command::run_config(self)) else { return false };
        let Some(differs) = qsmxt_io::variants::conflict(&self.variants_base(), &variant, &config) else { return false };
        let what = if differs.is_empty() { String::new() } else { format!(" ({differs})") };
        self.choice_modal = Some(ChoiceModal::new(Choice::NamedVariant, "Variant",
            format!("{name}'s results were made with different settings{what}."), &["Replace results", "Cancel"]));
        true
    }

    pub(crate) fn answer_named_variant(&mut self, answer: usize) {
        if answer == 0 {
            self.variants.replace = true;
            self.try_run();
        }
    }

    /// The Methods tab's `[`/`]` while a sweep is set: the base, the sweep, then each variant run.
    pub(super) fn cycle_methods_variant(&mut self, delta: isize) {
        let n = self.variant_listing().running().count() + 2;
        self.variants.methods_pick = (self.variants.methods_pick as isize + delta).rem_euclid(n as isize) as usize;
        self.methods_scroll_offset = 0;
        self.pipeline_view.scroll = 0;
    }
}
