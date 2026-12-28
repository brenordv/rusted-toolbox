//! The connection sheet's Save as profile row in the app state: the press that saves the form
//! into a new profile folder, and what its answer does. A save that lands opens the new profile
//! through the same load a pick starts.

use super::{AppState, Effect, Outcome, ProfileNote, SaveStatus, SaveTo};
use crate::services::CreateRequest;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileName, Workspace};
use common_gui_capture::new_profile::{
    NewProfileRow, PressGate, PressOutcome, RowIssue, RowLine, RowState, new_profile_data_folder,
};
use mqtt_core::config::MqttConfig;
use mqtt_core::storage::archive::DEFAULT_DATA_FOLDER;
use tracing::{debug, info};

const FORM_ISSUES: &str = "Not saved: fix the fields marked below.";
const NO_WORKSPACE: &str = "there is no workspace";
const LOADING: &str = "a profile is loading";

impl AppState {
    /// The Save as profile row.
    pub fn new_profile_row(&self) -> &NewProfileRow {
        &self.new_profile
    }

    /// The Save as profile row, for its name field's edits and its focus request.
    pub(crate) fn new_profile_row_mut(&mut self) -> &mut NewProfileRow {
        &mut self.new_profile
    }

    /// The row's line as the form stands now; `None` while the row holds no issue, and once the
    /// issue's cause is gone.
    pub fn new_profile_line(&self) -> Option<RowLine> {
        let issue = match self.new_profile.state() {
            RowState::Open { row_issue, .. } => (*row_issue)?,
            RowState::Closed => return None,
        };
        match issue {
            RowIssue::FormIssues => {
                (!self.form.issues().is_empty()).then(|| RowLine::Issue(FORM_ISSUES.to_owned()))
            }
            // No press here says its names were recalled, so the row never holds this issue.
            RowIssue::RecalledNames => None,
        }
    }

    /// The data folder a profile saved now names: the form's when it is plain relative, else the
    /// default, so the archive and the stored password sit in the profile folder.
    pub fn new_profile_data_folder(&self) -> &str {
        new_profile_data_folder(&self.form.data_folder, DEFAULT_DATA_FOLDER)
    }

    /// Opens the row with an empty name and asks for focus in it, unless the row is open
    /// already, the sheet is closed, there is no workspace, the data folder is held, or a
    /// profile loads.
    pub(super) fn new_profile_opened(&mut self, out: &mut Outcome) {
        let refusal = if self.sheet.is_some() {
            self.create_target().err()
        } else {
            Some("the sheet is closed")
        };
        out.changed = self.new_profile.open(refusal);
    }

    /// Closes the row unless a profile is saving; focus then goes to Save as profile… while
    /// nothing holds the data folder (the button is enabled then).
    pub(super) fn new_profile_cancelled(&mut self, out: &mut Outcome) {
        let lock_free = self.data_folder_lock().is_none();
        out.changed = self
            .new_profile
            .cancel(self.save_status.creating(), lock_free);
    }

    /// A press on the row's Save profile.
    pub(super) fn create_pressed(&mut self, out: &mut Outcome) {
        self.press_row(NewProfileRow::press, out);
    }

    /// Return in the profile name field.
    pub(super) fn new_profile_name_submitted(&mut self, out: &mut Outcome) {
        self.press_row(NewProfileRow::submitted, out);
    }

    /// Gives `press` what the app knows now and carries out what it answers.
    fn press_row(
        &mut self,
        press: fn(&mut NewProfileRow, PressGate<'_, MqttConfig>) -> PressOutcome,
        out: &mut Outcome,
    ) {
        let target = self.create_target();
        let gate = PressGate {
            refusal: target.as_ref().err().copied(),
            listed: self.profiles.list().entries(),
            form_has_issues: !self.form.issues().is_empty(),
            target_recalled: false,
        };
        match (press(&mut self.new_profile, gate), target) {
            (PressOutcome::Start(name), Ok(workspace)) => self.start_create(workspace, name, out),
            (PressOutcome::Ignored(_), _) | (PressOutcome::Start(_), Err(_)) => {
                out.changed = false;
            }
            (PressOutcome::NameIssue | PressOutcome::AskConfirm, _) => {}
            (PressOutcome::FormIssues, _) => self.show_issues = true,
        }
    }

    /// Starts the save: the form's config with the data folder kept inside the profile folder,
    /// and the current data folder as the source of a stored password.
    fn start_create(&mut self, workspace: Workspace, name: ProfileName, out: &mut Outcome) {
        let (mut config, given) = self.config_with_rules();
        let folder = self.new_profile_data_folder().to_owned();
        if folder != config.storage.base_data_folder {
            debug!(
                "the form's data folder is not plain relative; the new profile uses the default"
            );
        }
        config.storage.base_data_folder = folder;
        let request = self.profiles.next_request();
        info!(
            request,
            profile = name.as_str(),
            "saving the form as a new profile"
        );
        let stored_from = self.form.password_is_stored().then(|| self.data_paths());
        self.save_status = SaveStatus::Saving(SaveTo::NewProfile {
            name: name.clone(),
            request,
        });
        self.new_profile.clear_issues();
        out.effects.push(Effect::CreateProfile(CreateRequest {
            request,
            workspace,
            name,
            config,
            given,
            stored_from,
        }));
    }

    /// The workspace a save into a new profile goes to, or why none can start now.
    fn create_target(&self) -> Result<Workspace, &'static str> {
        if self.profiles.loading() {
            return Err(LOADING);
        }
        if let Some(reason) = self.data_folder_lock() {
            return Err(reason);
        }
        self.profiles.workspace().cloned().map_err(|_| NO_WORKSPACE)
    }

    /// The answer to create `request`. A stale or crossed answer changes nothing.
    pub(super) fn profile_created(
        &mut self,
        request: u64,
        result: Result<Profile, String>,
        out: &mut Outcome,
    ) {
        match std::mem::replace(&mut self.save_status, SaveStatus::Idle) {
            SaveStatus::Saving(SaveTo::NewProfile {
                request: pending, ..
            }) if pending == request => {}
            other @ (SaveStatus::Saving(SaveTo::NewProfile { .. } | SaveTo::Home(_))
            | SaveStatus::Idle
            | SaveStatus::Saved
            | SaveStatus::Failed(_)) => {
                debug!(
                    request,
                    "a new profile answered that no save waits on; dropped"
                );
                self.save_status = other;
                out.changed = false;
                return;
            }
        }
        match result {
            Ok(profile) => self.profile_saved(profile, out),
            Err(text) => self.profile_save_failed(text, out),
        }
    }

    /// A saved `profile` holds the typed password now, so it leaves the form; the row closes,
    /// the listing is read again while the sheet is open, and the profile opens through a load
    /// unless something holds the data folder.
    fn profile_saved(&mut self, profile: Profile, out: &mut Outcome) {
        self.form.clear_password();
        let lock = self.data_folder_lock();
        self.new_profile
            .saved(lock.is_none() && self.sheet.is_some());
        if self.sheet.is_some() {
            self.refresh_profiles(out);
        }
        let name = profile.name().to_owned();
        let note = match lock {
            None => {
                self.start_load(ConfigHome::Profile(profile), out);
                ProfileNote::Created(name)
            }
            Some(reason) => ProfileNote::CreatedNotSwitched { name, reason },
        };
        self.set_profile_note(note);
    }
}

#[cfg(test)]
mod tests;
