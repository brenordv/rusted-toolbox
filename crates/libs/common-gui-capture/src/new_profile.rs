//! The Save as profile row's model: the name typed, why the last press on Save profile could not
//! start or what it asks to confirm, and where focus goes next. The app tells each press what it
//! knows in a [`PressGate`], and saves the form when the press answers [`PressOutcome::Start`].

use common_capture_store::paths::plain_relative;
use common_capture_store::workspace::{ProfileEntry, ProfileName};
use common_utils::string_utils::display_line;
use rune::TextEdit;
use tracing::debug;

const EMPTY_NAME: &str = "Type a name for the new profile.";
const ROW_CLOSED: &str = "the row is closed";
const CONFIRM_SHOWS: &str = "the row asks to confirm";

/// Whether the row shows, and why its last press could not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Closed,
    /// `name_issue` is about the name (it marks the field); `row_issue` is about the rest.
    Open {
        name_issue: Option<String>,
        row_issue: Option<RowIssue>,
    },
}

/// What the last press left on the row, past the name. The app draws its line from the form as
/// it is now, so fixing the cause clears the line at the next frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowIssue {
    /// The form has field issues.
    FormIssues,
    /// The press found names recalled from the launch folder's `config.json` and asks to
    /// confirm them: the next press on Save profile saves them as shown.
    RecalledNames,
}

/// The line the row shows above its buttons, as the form stands now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowLine {
    /// Why the last press could not start.
    Issue(String),
    /// What the next press on Save profile saves, to confirm.
    Confirm(String),
}

/// A control of the row that focus moves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFocus {
    /// The profile name field.
    NameField,
    /// Save as profile…, at the end of the Saves to row.
    SaveAsButton,
    /// The row's Save profile (Save anyway while the row asks to confirm).
    SaveProfileButton,
}

/// What the app knows when Save profile is pressed.
#[derive(Debug)]
pub struct PressGate<'a, C> {
    /// Why no save can start now (one runs, a profile loads, something holds the data folder, or
    /// there is no workspace).
    pub refusal: Option<&'static str>,
    /// The profiles the workspace already has, as last listed.
    pub listed: Option<&'a [ProfileEntry<C>]>,
    pub form_has_issues: bool,
    /// Whether the form still holds a name recalled from the launch folder's `config.json`.
    pub target_recalled: bool,
}

/// What a press did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PressOutcome {
    /// Nothing the row shows changed; the text says why, for a log.
    Ignored(&'static str),
    /// The name can't be saved; its issue shows and focus goes to the field.
    NameIssue,
    /// The form has issues; the row says so.
    FormIssues,
    /// The row asks to confirm the recalled names.
    AskConfirm,
    /// Save the form as this profile, then call [`NewProfileRow::clear_issues`].
    Start(ProfileName),
}

/// The Save as profile row.
pub struct NewProfileRow {
    state: RowState,
    /// The name typed; emptied when the row opens and after a save.
    name: TextEdit,
    /// The control focus moves to once the view shows it, until taken.
    pending_focus: Option<ProfileFocus>,
}

impl Default for NewProfileRow {
    fn default() -> Self {
        Self {
            state: RowState::Closed,
            name: TextEdit::new(""),
            pending_focus: None,
        }
    }
}

impl NewProfileRow {
    pub fn state(&self) -> &RowState {
        &self.state
    }

    /// The name field.
    pub fn name(&self) -> &TextEdit {
        &self.name
    }

    /// The name field, to edit.
    pub fn name_mut(&mut self) -> &mut TextEdit {
        &mut self.name
    }

    /// Opens the row with an empty name and asks for focus in it, unless the row is open already
    /// or `refusal` says why it can't; true when it opened.
    pub fn open(&mut self, refusal: Option<&'static str>) -> bool {
        let refusal = match &self.state {
            RowState::Open { .. } => Some("the row is open already"),
            RowState::Closed => refusal,
        };
        if let Some(reason) = refusal {
            debug!(reason, "Save as profile ignored");
            return false;
        }
        self.name.clear();
        self.state = RowState::Open {
            name_issue: None,
            row_issue: None,
        };
        self.pending_focus = Some(ProfileFocus::NameField);
        true
    }

    /// Closes the row unless it is closed or saving the profile `creating` names; true when it
    /// closed. Focus then goes to Save as profile… while `lock_free` (the button is enabled
    /// then).
    pub fn cancel(&mut self, creating: Option<&ProfileName>, lock_free: bool) -> bool {
        match &self.state {
            RowState::Closed => {
                debug!("Cancel ignored: the Save as profile row is closed");
                return false;
            }
            RowState::Open { .. } => {}
        }
        if let Some(name) = creating {
            debug!(
                profile = name.as_str(),
                "Cancel ignored: the profile is saving"
            );
            return false;
        }
        self.state = RowState::Closed;
        if lock_free {
            self.pending_focus = Some(ProfileFocus::SaveAsButton);
        }
        true
    }

    /// An edit of the name drops the name's issue; true when one showed. The row's issue follows
    /// the form on its own.
    pub fn name_edited(&mut self) -> bool {
        match &mut self.state {
            RowState::Open { name_issue, .. } => name_issue.take().is_some(),
            RowState::Closed => false,
        }
    }

    /// Drops both issues, once the form they judged is gone or its save started.
    pub fn clear_issues(&mut self) {
        match &mut self.state {
            RowState::Open {
                name_issue,
                row_issue,
            } => {
                *name_issue = None;
                *row_issue = None;
            }
            RowState::Closed => {}
        }
    }

    /// Closes the row and drops any focus request for it.
    pub fn close(&mut self) {
        self.state = RowState::Closed;
        self.pending_focus = None;
    }

    /// The profile was saved: the row closes with its name emptied. When the row was open, focus
    /// goes to Save as profile… while `button_enabled`.
    pub fn saved(&mut self, button_enabled: bool) {
        match std::mem::replace(&mut self.state, RowState::Closed) {
            RowState::Open { .. } if button_enabled => {
                self.pending_focus = Some(ProfileFocus::SaveAsButton);
            }
            RowState::Open { .. } | RowState::Closed => {}
        }
        self.name.clear();
    }

    /// A press on Save profile: checks the name and the form, stopping at the first that fails
    /// with its issue on the row; then, with recalled names and no confirm showing yet, asks to
    /// confirm them; else says to save.
    pub fn press<C>(&mut self, gate: PressGate<'_, C>) -> PressOutcome {
        if let Some(reason) = self.refusal(gate.refusal) {
            return PressOutcome::Ignored(reason);
        }
        let name = match checked_name(&self.name.text, gate.listed) {
            Ok(name) => name,
            Err(issue) => {
                debug!(issue = %issue, "Save profile refused: the name");
                self.state = RowState::Open {
                    name_issue: Some(issue),
                    // Its line follows the form, so it shows only while its cause does.
                    row_issue: self.row_issue(),
                };
                self.pending_focus = Some(ProfileFocus::NameField);
                return PressOutcome::NameIssue;
            }
        };
        if gate.form_has_issues {
            debug!(
                profile = name.as_str(),
                "Save profile refused: the form has issues"
            );
            self.state = RowState::Open {
                name_issue: None,
                row_issue: Some(RowIssue::FormIssues),
            };
            return PressOutcome::FormIssues;
        }
        if gate.target_recalled && !self.confirm_asked() {
            self.state = RowState::Open {
                name_issue: None,
                row_issue: Some(RowIssue::RecalledNames),
            };
            return PressOutcome::AskConfirm;
        }
        PressOutcome::Start(name)
    }

    /// Return in the name field: while the row asks to confirm names that are still recalled,
    /// nothing is saved and focus moves to Save anyway, so only a press on that button
    /// confirms; otherwise it presses Save profile.
    pub fn submitted<C>(&mut self, gate: PressGate<'_, C>) -> PressOutcome {
        if let Some(reason) = self.refusal(gate.refusal) {
            return PressOutcome::Ignored(reason);
        }
        if gate.target_recalled && self.confirm_asked() {
            debug!("Save profile not pressed: Return while the confirm shows");
            self.pending_focus = Some(ProfileFocus::SaveProfileButton);
            return PressOutcome::Ignored(CONFIRM_SHOWS);
        }
        self.press(gate)
    }

    /// The control focus should move to, once.
    pub fn take_focus(&mut self) -> Option<ProfileFocus> {
        self.pending_focus.take()
    }

    /// Why a press can't start now: the row is closed, or `refusal`.
    fn refusal(&self, refusal: Option<&'static str>) -> Option<&'static str> {
        let reason = match &self.state {
            RowState::Closed => Some(ROW_CLOSED),
            RowState::Open { .. } => refusal,
        };
        if let Some(reason) = reason {
            debug!(reason, "Save profile ignored");
        }
        reason
    }

    fn row_issue(&self) -> Option<RowIssue> {
        match &self.state {
            RowState::Open { row_issue, .. } => *row_issue,
            RowState::Closed => None,
        }
    }

    /// Whether the row's last press asked to confirm recalled names.
    fn confirm_asked(&self) -> bool {
        match self.row_issue() {
            Some(RowIssue::RecalledNames) => true,
            Some(RowIssue::FormIssues) | None => false,
        }
    }
}

/// `typed` as a profile name.
///
/// # Errors
/// What the name field says about it: empty, against the name rules, or the name of a `listed`
/// profile (ignoring ASCII case).
pub fn checked_name<C>(
    typed: &str,
    listed: Option<&[ProfileEntry<C>]>,
) -> Result<ProfileName, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(EMPTY_NAME.to_owned());
    }
    let name = ProfileName::parse(typed).map_err(|error| format!("{error:#}"))?;
    let taken = listed
        .unwrap_or_default()
        .iter()
        .find(|entry| entry.profile.name().eq_ignore_ascii_case(name.as_str()));
    let Some(entry) = taken else {
        return Ok(name);
    };
    let shown = display_line(entry.profile.name().chars());
    if entry.state.is_ready() {
        Err(format!(
            "A profile named {shown} already exists; pick it above."
        ))
    } else {
        Err(format!(
            "A profile named {shown} already exists but can't load; choose another name."
        ))
    }
}

/// The data folder a profile saved now names: the form's when it is plain relative, else
/// `default`, so the archive and the stored secrets sit in the profile folder.
pub fn new_profile_data_folder<'a>(form_folder: &'a str, default: &'a str) -> &'a str {
    let folder = form_folder.trim();
    if plain_relative(folder) {
        folder
    } else {
        default
    }
}

#[cfg(test)]
mod tests;
