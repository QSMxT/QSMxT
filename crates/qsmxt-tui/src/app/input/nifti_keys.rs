//! The NIfTI → BIDS section's keys ([`super::nifti_to_bids`]).
//!
//! In the image table: ↑/↓ rows, ←/→ columns, Enter changes the column (the role steps through
//! magnitude, phase, left out) for the image or, when it is marked, for every marked image;
//! Space marks an image (or opens and closes a subject); `a` marks all shown, `m` a subject's
//! images, `/` filters, `d` leaves out; `n` renumbers the subjects, `f` and `x` take their labels
//! from folders or file names, `s` strips the start they share; `r` asks QSMxT again.

use super::*;
use qsmxt_io::nifti::batch;
use qsmxt_io::nifti::mapping::Role;

/// The field strengths `p` steps through.
const FIELD_PRESETS: [&str; 3] = ["1.5", "3", "7"];

impl App {
    pub(super) fn handle_nifti_tab_key(&mut self, key: KeyEvent) {
        if self.nifti_state.editing {
            self.handle_nifti_editing(key);
            return;
        }
        if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            self.should_quit = true;
            return;
        }
        // 1..=N, Tab, Shift-Tab: one rule for every tab (see `switch_tab`).
        if self.switch_tab(key) {
            return;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if !self.nifti_state.focus_prev() {
                    // At top of NIfTI section, go back to IO fields
                    self.active_field = Self::INPUT_IO_FIELDS - 1;
                }
            }
            KeyCode::F(5) => self.try_run(),
            KeyCode::Enter => self.activate_nifti_focus(),
            KeyCode::Char(' ') => self.space_nifti_focus(),
            _ => {
                if let Err(e) = self.nifti_batch_key(key.code) {
                    self.error_message = Some(e);
                }
            }
        }
    }

    /// The keys that change many images at once, and moving around.
    fn nifti_batch_key(&mut self, code: KeyCode) -> Result<(), String> {
        let ns = &mut self.nifti_state;
        let in_table = matches!(ns.focus, NiftiFocus::File(_) | NiftiFocus::Subject(_) | NiftiFocus::Filter);
        match code {
            KeyCode::Down | KeyCode::Char('j') => ns.focus_next(),
            KeyCode::Left | KeyCode::Char('h') if matches!(ns.focus, NiftiFocus::File(_)) => {
                let i = NiftiCol::ALL.iter().position(|c| *c == ns.col).unwrap_or(0);
                ns.col = NiftiCol::ALL[i.saturating_sub(1)];
            }
            KeyCode::Right | KeyCode::Char('l') if matches!(ns.focus, NiftiFocus::File(_)) => {
                let i = NiftiCol::ALL.iter().position(|c| *c == ns.col).unwrap_or(0);
                ns.col = NiftiCol::ALL[(i + 1).min(NiftiCol::ALL.len() - 1)];
            }
            // Leave out the image, the marked ones, or a subject's.
            KeyCode::Delete | KeyCode::Char('d') if in_table => {
                let targets = ns.targets();
                ns.set_role(&targets, Role::Other);
                ns.refresh();
            }
            // Mark every image shown (or, when they all are, none).
            KeyCode::Char('a') if in_table => {
                let shown: Vec<usize> = (0..ns.subjects().len()).flat_map(|k| ns.images_of(k)).collect();
                if shown.iter().all(|i| ns.marked.contains(i)) {
                    ns.marked.clear();
                } else {
                    ns.marked.extend(shown);
                }
            }
            // Mark the images of the focused image's subject.
            KeyCode::Char('m') if in_table => {
                let sub = match ns.focus {
                    NiftiFocus::File(i) => ns.files().get(i).map(|f| f.sub.clone()),
                    NiftiFocus::Subject(k) => ns.subjects().get(k).cloned(),
                    _ => None,
                };
                if let Some(k) = sub.and_then(|s| ns.subjects().iter().position(|x| *x == s)) {
                    ns.marked.extend(ns.images_of(k));
                }
            }
            KeyCode::Char('/') if in_table => {
                ns.focus = NiftiFocus::Filter;
                ns.cell_text = ns.filter.clone();
                ns.cursor = char_len(&ns.cell_text);
                ns.editing = true;
            }
            KeyCode::Char(c @ ('n' | 'f' | 'x' | 's')) if in_table => {
                let Some(m) = ns.mapping.as_mut() else { return Ok(()) };
                match c {
                    'n' => batch::renumber_subjects(m)?,
                    'f' => batch::subjects_from_folders(m)?,
                    'x' => batch::subjects_from_prefixes(m)?,
                    _ => batch::strip_subject_prefix(m)?,
                }
                let all: Vec<String> = ns.subjects();
                ns.collapsed.retain(|s| all.contains(s));
                if all.len() > 5 && ns.collapsed.is_empty() {
                    ns.collapsed = all.into_iter().collect();
                }
                ns.refresh();
            }
            // The usual field strengths, in turn.
            KeyCode::Char('p') if ns.focus == NiftiFocus::FieldStrength => {
                let next = FIELD_PRESETS.iter().position(|p| *p == ns.field_strength.trim()).map_or(1, |i| (i + 1) % FIELD_PRESETS.len());
                ns.field_strength = FIELD_PRESETS[next].to_string();
                if let Some(m) = ns.mapping.as_mut() {
                    batch::set_field_strength(m, ns.field_strength.parse().ok());
                }
                ns.refresh();
            }
            // Ask QSMxT again, from the images (the changes made here are dropped).
            KeyCode::Char('r') => ns.scan_input_directory(),
            _ => {}
        }
        Ok(())
    }

    /// Space: mark an image, or open and close a subject; elsewhere as Enter.
    fn space_nifti_focus(&mut self) {
        let ns = &mut self.nifti_state;
        match ns.focus {
            NiftiFocus::File(i) => {
                if !ns.marked.remove(&i) {
                    ns.marked.insert(i);
                }
            }
            NiftiFocus::Subject(k) => {
                if let Some(sub) = ns.subjects().get(k).cloned() {
                    if !ns.collapsed.remove(&sub) {
                        ns.collapsed.insert(sub);
                    }
                }
            }
            _ => self.activate_nifti_focus(),
        }
    }

    /// Enter on the NIfTI section: edit a cell or field, change roles or B0's source, open or
    /// close a subject, or convert.
    fn activate_nifti_focus(&mut self) {
        let ns = &mut self.nifti_state;
        let text = match ns.focus {
            NiftiFocus::Filter => ns.filter.clone(),
            NiftiFocus::Subject(_) => {
                self.space_nifti_focus();
                return;
            }
            NiftiFocus::File(i) if ns.col == NiftiCol::Role => {
                let next = match ns.files().get(i).map(|f| f.role) {
                    Some(Role::Magnitude) => Role::Phase,
                    Some(Role::Phase) => Role::Other,
                    _ => Role::Magnitude,
                };
                let targets = ns.targets();
                ns.set_role(&targets, next);
                ns.refresh();
                return;
            }
            NiftiFocus::File(i) => match ns.files().get(i) {
                Some(f) => NiftiState::cell(f, ns.col),
                None => return,
            },
            // Unknown times start empty, not as a row of question marks.
            NiftiFocus::EchoTimes(k) => ns.echo_texts.get(k).filter(|t| !t.contains('?')).cloned().unwrap_or_default(),
            NiftiFocus::FieldStrength => ns.field_strength.clone(),
            NiftiFocus::B0Mode => {
                ns.b0_from_orientation = !ns.b0_from_orientation;
                let b0 = ns.b0();
                if let Some(m) = ns.mapping.as_mut() {
                    batch::set_b0_direction(m, b0);
                }
                ns.refresh();
                return;
            }
            NiftiFocus::B0Direction => ns.b0_direction.clone(),
            NiftiFocus::ConvertButton => {
                self.run_nifti_conversion();
                return;
            }
        };
        ns.cell_text = text;
        ns.cursor = char_len(&ns.cell_text);
        ns.editing = true;
    }

    fn handle_nifti_editing(&mut self, key: KeyEvent) {
        let ns = &mut self.nifti_state;
        match key.code {
            KeyCode::Esc => ns.editing = false,
            KeyCode::Enter => {
                ns.editing = false;
                let text = std::mem::take(&mut ns.cell_text);
                let result = ns.apply_text(&text);
                ns.refresh();
                if let Err(e) = result {
                    self.error_message = Some(e);
                }
            }
            _ => {
                edit_line(&mut ns.cell_text, &mut ns.cursor, key);
                // The filter applies as it is typed.
                if ns.focus == NiftiFocus::Filter {
                    ns.filter = ns.cell_text.clone();
                }
            }
        }
    }

    /// Write the dataset (fast: file copies, and 4D images split), then switch to it in BIDS mode.
    pub(super) fn run_nifti_conversion(&mut self) {
        self.nifti_state.refresh();
        let Some(m) = self.nifti_state.mapping.clone() else {
            self.error_message = Some("Give the NIfTI images (files or folders) first".to_string());
            return;
        };
        if let Some(first) = self.nifti_state.issues.first() {
            self.error_message = Some(format!("Not yet: {}", first.message));
            return;
        }
        let target = self.nifti_state.target();
        self.nifti_state.convert_log.clear();
        match qsmxt_io::nifti::mapping::write_bids(&m, &target) {
            Ok(written) => {
                self.nifti_state.convert_log.push(format!("Done: {} images written to {}", written.len(), target.display()));
                self.nifti_state.convert_status = ConvertStatus::Done;
                self.form.bids_dir = target.to_string_lossy().to_string();
                self.input_mode = InputMode::Bids;
                self.form_scroll_offset = 0;
                self.filter_state.scanned_bids_dir = None; // force rescan
            }
            Err(e) => {
                self.nifti_state.convert_log.push(format!("ERROR: {e}"));
                self.nifti_state.convert_status = ConvertStatus::Error;
                self.error_message = Some(format!("NIfTI conversion failed: {e}"));
            }
        }
    }
}

impl NiftiState {
    /// The text typed into the focused cell or field, applied.
    fn apply_text(&mut self, text: &str) -> Result<(), String> {
        match self.focus {
            NiftiFocus::Filter => {
                self.filter = text.to_string();
                Ok(())
            }
            NiftiFocus::File(_) | NiftiFocus::Subject(_) => {
                let targets = self.targets();
                self.set_cell(&targets, self.col, text)
            }
            NiftiFocus::EchoTimes(k) => {
                let tes: Vec<f64> = text.split(',').map(|s| s.trim().parse::<f64>())
                    .collect::<Result<_, _>>().map_err(|_| "echo times are numbers in ms, separated by commas")?;
                // A group's row sets its scans; the last row (when there are several groups) all.
                let keys: Vec<String> = match self.echo_groups.get(k) {
                    Some(g) => g.keys.clone(),
                    None => self.echo_groups.iter().flat_map(|g| g.keys.clone()).collect(),
                };
                let Some(m) = self.mapping.as_mut() else { return Ok(()) };
                batch::set_group_echo_times(m, &keys, &tes)
            }
            NiftiFocus::FieldStrength => {
                let value = if text.trim().is_empty() { None } else { Some(text.trim().parse::<f64>().map_err(|_| "the field strength is a number, in tesla")?) };
                self.field_strength = text.trim().to_string();
                if let Some(m) = self.mapping.as_mut() {
                    batch::set_field_strength(m, value);
                }
                Ok(())
            }
            NiftiFocus::B0Direction => {
                self.b0_direction = text.to_string();
                let b0 = self.b0().ok_or("the B0 direction is three numbers: x, y, z")?;
                if let Some(m) = self.mapping.as_mut() {
                    batch::set_b0_direction(m, Some(b0));
                }
                Ok(())
            }
            NiftiFocus::B0Mode | NiftiFocus::ConvertButton => Ok(()),
        }
    }
}
