//! Moving and inserting in the mask recipes: a refinement step within its list, a mask (section)
//! within its mask's list, by keys (Ctrl+↑/↓, `i`) or by dragging with the mouse. Every route ends
//! in the same edits ([`App::move_mask_step_to`], [`App::move_mask_section_to`],
//! [`App::insert_mask_step`]).

use super::*;

/// What a drag picked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// Refinement step `index` of the list `section` addresses.
    Step { section: usize, index: usize },
    /// The mask (section) `section`, by its header row.
    Section { section: usize },
}

/// A mouse drag on the Masking page: what was picked up, on which row, and where it would land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaskDrag {
    pub grip: Grip,
    /// The row the mouse went down on: released there, it is an ordinary click on it.
    pub row: usize,
    /// Where the grip would land: a step index in its list, or a section.
    pub over: Option<usize>,
}

/// The section a mask row belongs to, for the rows of a section (not the combined mask's steps).
fn section_of(row: &PipelineRow) -> Option<usize> {
    use PipelineRow as R;
    match *row {
        R::MaskSectionHeader { section } | R::MaskCombineOp { section } | R::MaskOpInput { section }
        | R::MaskOpGenerator { section } | R::MaskOpGeneratorParam { section } | R::MaskOpThresholdValue { section }
        | R::MaskOpHdBetStep { section } | R::MaskOpBetVoxelScale { section } | R::MaskOpEntry { section, .. }
        | R::MaskOpSignalErodeParam { section, .. } | R::MaskOpAddStep { section } if section != MASK_COMBINED_SECTION => Some(section),
        _ => None,
    }
}

/// The refinement step a row belongs to: its own row or one of its parameters' rows.
fn step_of(row: &PipelineRow) -> Option<(usize, usize)> {
    match *row {
        PipelineRow::MaskOpEntry { section, index } | PipelineRow::MaskOpSignalErodeParam { section, index, .. } => Some((section, index)),
        _ => None,
    }
}

/// Where `grip` would land with the mouse over `row`: a step of the same list, or a section of the
/// same mask.
fn target(grip: Grip, row: &PipelineRow) -> Option<usize> {
    match grip {
        Grip::Step { section, .. } => step_of(row).filter(|(s, _)| *s == section).map(|(_, i)| i),
        Grip::Section { section } => section_of(row).filter(|s| is_two_pass_section(*s) == is_two_pass_section(section)),
    }
}

impl Grip {
    /// Where it is now: a step index, or a section.
    fn at(self) -> usize {
        match self {
            Grip::Step { index, .. } => index,
            Grip::Section { section } => section,
        }
    }

    /// Whether `row` is part of the item at `at` of the grip's list.
    fn covers(self, row: &PipelineRow, at: usize) -> bool {
        match self {
            Grip::Step { section, .. } => step_of(row) == Some((section, at)),
            // A section's rows run from its header (or the "combined with" line before it) to its
            // Add step row.
            Grip::Section { .. } => section_of(row) == Some(at),
        }
    }
}

impl App {
    /// Move refinement step `from` of the list `section` addresses to `to`; whether it moved.
    pub(crate) fn move_mask_step_to(&mut self, section: usize, from: usize, to: usize) -> bool {
        self.edit_mask(section, |m| {
            let Some(refs) = m.mask_refinements_mut(section) else { return false };
            if from == to || from >= refs.len() || to >= refs.len() {
                return false;
            }
            let op = refs.remove(from);
            refs.insert(to, op);
            true
        })
    }

    /// Move the mask (section) `from` to `to`'s place in the same mask; whether it moved.
    pub(crate) fn move_mask_section_to(&mut self, from: usize, to: usize) -> bool {
        let ((two_pass, a), (to_two_pass, b)) = (MaskRecipe::mask_section_slot(from), MaskRecipe::mask_section_slot(to));
        if two_pass != to_two_pass || from == MASK_COMBINED_SECTION || to == MASK_COMBINED_SECTION {
            return false;
        }
        self.edit_mask(from.min(to), |m| {
            let list = if two_pass { &mut m.two_pass_sections } else { &mut m.sections };
            if a == b || a >= list.len() || b >= list.len() {
                return false;
            }
            let s = list.remove(a);
            list.insert(b, s);
            true
        })
    }

    /// Insert a refinement step of type `kind` at `at` of the list `section` addresses (at its end
    /// when `at` is past it), and focus it.
    pub(crate) fn insert_mask_step(&mut self, section: usize, kind: &str, at: usize) {
        let Some(op) = MaskRecipe::default_mask_op(kind) else { return };
        let mut placed = at;
        if self.edit_mask(section, |m| {
            let Some(refs) = m.mask_refinements_mut(section) else { return false };
            placed = at.min(refs.len());
            refs.insert(placed, op);
            true
        }) {
            self.focus_row(&PipelineRow::MaskOpEntry { section, index: placed });
        }
    }

    /// Focus `row`, if it is one of the page's focusable rows.
    pub(crate) fn focus_row(&mut self, row: &PipelineRow) {
        let rows = self.rows();
        if let Some(pos) = self.focusable_rows().iter().position(|&i| rows.get(i) == Some(row)) {
            self.set_focus(pos);
        }
    }

    /// Ctrl+↑/↓ on a step moves it; on a section's input or generator (with more than one
    /// section), the section. Focus follows. Whether anything moved.
    pub(crate) fn move_focused_mask_item(&mut self, up: bool) -> bool {
        let step = |i: usize| if up { i.checked_sub(1) } else { Some(i + 1) };
        match self.focused_row() {
            Some(PipelineRow::MaskOpEntry { section, index }) => {
                let Some(to) = step(index) else { return false };
                let moved = self.move_mask_step_to(section, index, to);
                if moved {
                    self.focus_row(&PipelineRow::MaskOpEntry { section, index: to });
                }
                moved
            }
            Some(row @ (PipelineRow::MaskOpInput { .. } | PipelineRow::MaskOpGenerator { .. })) => {
                let Some(section) = section_of(&row) else { return false };
                let Some(to) = step(section) else { return false };
                let moved = self.move_mask_section_to(section, to);
                if moved {
                    let same = match row {
                        PipelineRow::MaskOpInput { .. } => PipelineRow::MaskOpInput { section: to },
                        _ => PipelineRow::MaskOpGenerator { section: to },
                    };
                    self.focus_row(&same);
                }
                moved
            }
            _ => false,
        }
    }

    /// The mouse went down on page row `row`: a step or a mask header starts a drag. Returns
    /// whether it did (the click then waits for the release).
    pub(crate) fn start_mask_drag(&mut self, row: usize) -> bool {
        let grip = match self.rows().get(row) {
            Some(PipelineRow::MaskOpEntry { section, index }) => Grip::Step { section: *section, index: *index },
            Some(PipelineRow::MaskSectionHeader { section }) => Grip::Section { section: *section },
            _ => return false,
        };
        self.pipeline_state.mask_drag = Some(MaskDrag { grip, row, over: None });
        true
    }

    /// The mouse moved, held, to page row `row` (`None`: off the rows).
    pub(crate) fn drag_mask_over(&mut self, row: Option<usize>) {
        let rows = self.rows();
        let Some(d) = self.pipeline_state.mask_drag.as_mut() else { return };
        d.over = row.and_then(|r| rows.get(r)).and_then(|r| target(d.grip, r)).filter(|&t| t != d.grip.at());
    }

    /// The mouse was released: the grip lands where it is over. Released without moving it
    /// anywhere, it was a click on the row it went down on. Returns that row, for the click.
    pub(crate) fn drop_mask_drag(&mut self) -> Option<usize> {
        let d = self.pipeline_state.mask_drag.take()?;
        let Some(to) = d.over else { return Some(d.row) };
        match d.grip {
            Grip::Step { section, index } => {
                if self.move_mask_step_to(section, index, to) {
                    self.focus_row(&PipelineRow::MaskOpEntry { section, index: to });
                }
            }
            Grip::Section { section } => {
                if self.move_mask_section_to(section, to) {
                    self.focus_row(&PipelineRow::MaskOpInput { section: to });
                }
            }
        }
        None
    }

    /// The row under which a drag's drop line is drawn: below the target's last row when the grip
    /// moves down, above its first (under the row before it) when it moves up.
    pub fn mask_drop_line(&self, rows: &[PipelineRow]) -> Option<usize> {
        let d = self.pipeline_state.mask_drag?;
        let to = d.over?;
        let covered: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| d.grip.covers(r, to)).map(|(i, _)| i).collect();
        if to > d.grip.at() { covered.last().copied() } else { covered.first()?.checked_sub(1) }
    }
}
