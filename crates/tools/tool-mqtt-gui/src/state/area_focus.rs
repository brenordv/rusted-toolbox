//! Where the keyboard focus was in each section, so a section that comes back into the window
//! gives it back.

use super::{AppState, Section};
use rune::TextEdit;

/// What holds the focus when a switch to another section is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Focused {
    /// A text field.
    Field,
    /// The section's control with this element key.
    Control(String),
    /// Something outside the section, such as the toolbar, or nothing.
    Outside,
}

/// A control of a section that can get the focus back.
#[derive(Clone, Debug, PartialEq, Eq)]
enum AreaControl {
    /// The text field at this place of the section's [`AppState::area_edits`]. A text field
    /// takes the focus through its model.
    Field(usize),
    /// The control with this element key.
    Key(String),
}

/// The control each section last had the focus on when the window left it. No slot is ever
/// cleared: a control that is gone or disabled later loses to the section's first field.
#[derive(Debug, Default)]
pub(super) struct AreaFocus {
    slots: [Option<AreaControl>; Section::ALL.len()],
    /// Whether the section in view was just entered and has not been laid out since.
    entering: bool,
}

impl AppState {
    /// Every text field of `section`.
    fn area_edits(&mut self, section: Section) -> Vec<&mut TextEdit> {
        match section {
            Section::Read => vec![&mut self.read.list.search_edit, &mut self.read.rules.text],
            Section::Export => {
                let form = &mut self.archive.form;
                vec![
                    &mut form.time_start,
                    &mut form.time_end,
                    &mut form.text,
                    &mut self.topic_search,
                ]
            }
            Section::Publish => {
                let composer = &mut self.publish.composer;
                vec![
                    &mut composer.topic,
                    &mut composer.common.count,
                    &mut composer.common.interval,
                    &mut composer.common.body,
                ]
            }
        }
    }

    /// Lets go of the focus in every text field of the section in view and returns the field
    /// that had it. A field that is not mounted keeps its focus mark and would take the focus
    /// back whenever it mounts again.
    fn release_fields(&mut self) -> Option<usize> {
        let mut held = None;
        for (index, edit) in self.area_edits(self.section).into_iter().enumerate() {
            if std::mem::replace(&mut edit.focused, false) {
                held = Some(index);
            }
        }
        held
    }

    /// Remembers `focused`, a control of the section in view, before the window leaves it.
    pub(crate) fn leave_area(&mut self, focused: Focused) {
        let field = self.release_fields();
        let control = match focused {
            Focused::Field => field.map(AreaControl::Field),
            Focused::Control(key) => Some(AreaControl::Key(key)),
            Focused::Outside => None,
        };
        if let Some(control) = control {
            self.area_focus.slots[self.section.index()] = Some(control);
        }
    }

    /// Gives the focus back to what the section in view last had it on: a text field takes it
    /// through its model, and any other control is returned as the key to focus.
    pub(crate) fn enter_area(&mut self) -> Option<String> {
        self.area_focus.entering = true;
        match self.area_focus.slots[self.section.index()].clone()? {
            AreaControl::Key(key) => Some(key),
            AreaControl::Field(index) => {
                if let Some(edit) = self.area_edits(self.section).into_iter().nth(index) {
                    edit.focused = true;
                }
                None
            }
        }
    }

    /// The section in view was laid out. Returns whether its first field must take the focus:
    /// once after a switch, when no control of the section took it (`landed`).
    pub(crate) fn area_laid_out(&mut self, landed: bool) -> bool {
        let entered = std::mem::replace(&mut self.area_focus.entering, false);
        if !entered || landed {
            return false;
        }
        self.release_fields();
        true
    }
}

#[cfg(test)]
mod tests;
