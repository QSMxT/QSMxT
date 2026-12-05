//! Key handling: the tab bar, dispatch to the focused tab, and resets.

use super::*;

mod methods;
mod rows;
mod variants;

pub use variants::{SweepRun, VRow};

impl App {
    /// Main-tab switching, the same in every tab's key handler: the digits `1`..=`N` (one per
    /// tab of the task), Tab and Shift-Tab. Returns whether `key` switched tabs.
    pub fn switch_tab(&mut self, key: KeyEvent) -> bool {
        // The task's tabs only, numbered in its order ([`crate::task::Task`]).
        let tabs = self.task.tabs;
        let n = tabs.len();
        let at = self.task.position(self.active_tab).unwrap_or(0);
        let target = match key.code {
            KeyCode::Char(c) => match c.to_digit(10) {
                Some(d) if (1..=n as u32).contains(&d) => d as usize - 1,
                _ => return false,
            },
            KeyCode::Tab => (at + 1) % n,
            KeyCode::BackTab => (at + n - 1) % n,
            _ => return false,
        };
        self.active_tab = tabs[target];
        self.reset_view();
        self.sync_pipeline_mode();
        // A stage with sub-tabs opens on its sub-tab strip: ←/→ choose one, ↓ enters it.
        self.subtab_focus = self.has_subtabs();
        true
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        // The pop-up on top has the keys (`top_modal`). The pipeline preview takes them on the
        // Pipeline tab, below.
        match self.top_modal() {
            Some(ModalKind::Update) => return self.handle_update_modal_key(key),
            Some(ModalKind::News) => return self.handle_news_modal_key(key),
            Some(ModalKind::Choice) => return self.handle_choice_modal_key(key),
            Some(ModalKind::Axis) => return self.handle_axis_modal_key(key),
            Some(ModalKind::Tip) => return self.handle_tip_modal_key(key),
            Some(ModalKind::Recommendations) => return self.handle_rec_modal_key(key),
            Some(ModalKind::References) => return self.handle_ref_modal_key(key),
            Some(ModalKind::Options) => return self.handle_algo_modal_key(key),
            Some(ModalKind::PipelinePreview) | None => {}
        }
        if key.code == KeyCode::Char('!') && !self.is_typing() && Self::is_rows_tab(self.active_tab) {
            self.review_recommendations();
            return;
        }
        // v: sweep the focused setting (the Variants tab lists what that runs), where the task has it.
        if key.code == KeyCode::Char('v') && !self.is_typing() && self.task.has(TAB_VARIANTS) && self.active_tab == TAB_RECONSTRUCTION && !self.tab_focus && !self.on_subtabs() {
            self.sweep_focused_row();
            return;
        }
        // A: Basic or Advanced mode, on the Reconstruction tab (its sidebar or a section).
        if key.code == KeyCode::Char('A') && !self.is_typing() && self.active_tab == TAB_RECONSTRUCTION && !self.tab_focus {
            self.toggle_advanced();
            return;
        }
        // P: the Pipeline tab, from any settings page.
        if key.code == KeyCode::Char('P') && !self.is_typing() && Self::is_rows_tab(self.active_tab) && !self.tab_focus {
            self.active_tab = TAB_PIPELINE;
            self.reset_view();
            return;
        }
        self.handle_key_unchecked(key);
    }

    fn handle_key_unchecked(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('?') && !self.is_typing() {
            self.open_tip();
            return;
        }

        // Clear error on any non-F5 key press
        if key.code != KeyCode::F(5) {
            self.error_message = None;
        }
        self.status_message = None;

        if self.tab_focus {
            self.handle_tab_bar_key(key);
            return;
        }

        // A Convert task's own tabs (crate::convert_task).
        if self.convert.is_some() && matches!(self.active_tab, TAB_SOURCE | TAB_SERIES | TAB_IMAGES | TAB_SUBJECTS) {
            self.handle_convert_key(key);
            return;
        }
        // Route tab 0 (Input) to its combined IO + filter handler
        if self.active_tab == TAB_INPUT {
            self.handle_input_tab_key(key);
            return;
        }
        if self.active_tab == TAB_PIPELINE {
            self.handle_pipeline_tab_key(key);
            return;
        }
        if self.active_tab == TAB_VARIANTS {
            self.handle_variants_tab_key(key);
            return;
        }
        // The row-based tabs share one handler (the page is synced first).
        if Self::is_rows_tab(self.active_tab) {
            self.sync_pipeline_mode();
            self.handle_rows_key(key);
            return;
        }

        if self.active_tab == TAB_METHODS {
            self.handle_methods_tab_key(key);
        }
    }

    /// Reset the focused field on a generic form tab to its default.
    pub(super) fn reset_current_field(&mut self) {
        let defaults = RunForm::default();
        match (self.active_tab, self.active_field) {
            // Tab 0 (Input) IO fields
            (0, 0) => self.input_mode = InputMode::Bids,
            (0, 1) => match self.input_mode {
                InputMode::Bids => self.form.bids_dir = defaults.bids_dir.clone(),
                InputMode::NIfTI => {
                    self.nifti_state.input_dir = String::new();
                    self.nifti_state.scan_input_directory();
                }
                InputMode::DicomToBids => {
                    self.dicom_state.dicom_dir = String::new();
                    self.dicom_state.scanned_dir = None;
                    self.dicom_state.session = None;
                }
                InputMode::Example => self.example_state.output_dir = String::new(),
            },
            (0, 2) => match self.input_mode {
                InputMode::Bids => self.form.output_dir = defaults.output_dir.clone(),
                InputMode::NIfTI => self.nifti_state.output_dir = String::new(),
                InputMode::DicomToBids => self.dicom_state.output_dir = String::new(),
                InputMode::Example => self.form.output_dir = defaults.output_dir.clone(),
            },
            (0, 3) => self.form.config_file = defaults.config_file.clone(),
            _ => {}
        }
    }

    /// Reset all fields on the current generic form tab to defaults.
    pub(super) fn reset_current_tab(&mut self) {
        let defaults = RunForm::default();
        match self.active_tab {
            TAB_INPUT => {
                self.input_mode = InputMode::Bids;
                self.form.bids_dir = defaults.bids_dir.clone();
                self.form.output_dir = defaults.output_dir.clone();
                self.form.config_file = defaults.config_file.clone();
                self.dicom_state = DicomConvertState::default();
                self.nifti_state = NiftiState::default();
                self.example_state = ExampleState::default();
            }
            tab if Self::is_rows_tab(tab) => self.reset_current_page(),
            _ => {}
        }
    }

    /// Is a text field taking keystrokes? Then `?` is typed rather than opening a tip.
    pub(crate) fn is_typing(&self) -> bool {
        let fs = &self.filter_state;
        self.editing
            || self.pipeline_state.editing
            || self.pipeline_state.mask_value_editing
            || fs.include_editing
            || fs.exclude_editing
            || fs.num_echoes_editing
            || fs.orientation_editing
            || self.nifti_state.editing
            || self.dicom_state.label_editing
            || self.variants.editing.is_some()
            || self.convert_typing()
    }

    /// Keys while the main tab bar has focus: ←/→ switch tabs (wrapping), ↓ or Enter go into
    /// the tab (onto its sub-tab strip, if it has one). Digits, Tab, F5 and quitting work as
    /// anywhere else.
    fn handle_tab_bar_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Left => {
                self.switch_tab(KeyEvent::from(KeyCode::BackTab));
            }
            KeyCode::Right => {
                self.switch_tab(KeyEvent::from(KeyCode::Tab));
            }
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Enter => self.tab_focus = false,
            KeyCode::Char('q') | KeyCode::Esc => self.quit(),
            KeyCode::F(5) => self.finish(),
            KeyCode::Char('n') => self.open_news_history(),
            KeyCode::Char('u') => self.open_update_window(None),
            _ => {
                self.switch_tab(key);
            }
        }
    }
}
