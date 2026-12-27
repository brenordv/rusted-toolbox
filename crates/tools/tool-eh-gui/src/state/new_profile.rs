//! The connection sheet's Save as profile row in the app state: where the profile would send,
//! what its line says about the form, the press that saves the form into a new profile folder,
//! and what its answer does. A save that lands opens the new profile through the same load a
//! pick starts.

use super::profiles::ProfileNote;
use super::{AppState, Effect, Outcome, SaveStatus, SaveTo, ToastKind};
use crate::form::{AuthChoice, RecalledFields, SecretKind};
use crate::send::run::Names;
use crate::services::CreateRequest;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileName, Workspace};
use common_gui_capture::new_profile::{
    NewProfileRow, PressGate, PressOutcome, RowIssue, RowLine, RowState, new_profile_data_folder,
};
use common_utils::string_utils::display_line;
use eh_persistence::DEFAULT_DATA_FOLDER;
use eh_persistence::config::{SensitiveValues, ToolConfig, with_typed_names};
use std::borrow::Cow;
use tracing::{debug, info, warn};

/// What a namespace or event hub field says while the Save as profile row is open and the field
/// holds, unedited, what the launch folder's `config.json` gave.
pub const RECALLED_FIELD: &str = "Came from the launch folder's config.json.";
const FORM_ISSUES: &str = "Not saved: fix the fields marked below.";
const TRUSTED_WITHOUT_ASKING: &str = "A profile is trusted by eh send without asking.";
const NO_WORKSPACE: &str = "there is no workspace";
const LOADING: &str = "a profile is loading";

/// Where the profile a press saves now would send, as the row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileDestination {
    /// Both names are in the form.
    Typed(Names),
    /// The typed connection string gives the names the form leaves blank.
    FromString(Names),
    /// The typed connection string cannot give the names the form leaves blank.
    Invalid,
    /// The profile would name no destination, or the form has issues.
    None,
}

/// A config whose blank names a typed connection string filled, and the names it now has.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Filled {
    pub(super) config: ToolConfig,
    pub(super) names: Names,
}

impl AppState {
    /// The Save as profile row.
    pub fn new_profile_row(&self) -> &NewProfileRow {
        &self.new_profile
    }

    /// The Save as profile row, for its name field's edits and its focus request.
    pub(crate) fn new_profile_row_mut(&mut self) -> &mut NewProfileRow {
        &mut self.new_profile
    }

    /// The row's line as the form stands now; `None` while the row is closed or holds no row
    /// issue, and once the issue's cause is gone.
    pub fn new_profile_line(&self) -> Option<RowLine> {
        let issue = match self.new_profile.state() {
            RowState::Open {
                row_issue: Some(issue),
                ..
            } => *issue,
            RowState::Open {
                row_issue: None, ..
            }
            | RowState::Closed => return None,
        };
        match issue {
            RowIssue::FormIssues => {
                (!self.form.issues().is_empty()).then(|| RowLine::Issue(FORM_ISSUES.to_owned()))
            }
            RowIssue::RecalledNames => {
                confirm_line(self.form.recalled_fields()).map(RowLine::Confirm)
            }
        }
    }

    /// The names the sheet marks as recalled from the launch folder: those the form still
    /// holds unedited, while the row is open; none while it is closed.
    pub fn recall_marks(&self) -> RecalledFields {
        match self.new_profile.state() {
            RowState::Open { .. } => self.form.recalled_fields(),
            RowState::Closed => RecalledFields::default(),
        }
    }

    /// Where a profile saved now would send: the form's names, else those the typed connection
    /// string fills in; nothing while the form has issues. Logs nothing, so it can run each
    /// frame.
    pub fn new_profile_destination(&self) -> ProfileDestination {
        if !self.form.issues().is_empty() {
            return ProfileDestination::None;
        }
        let namespace = self.form.namespace.text.trim();
        let event_hub = self.form.event_hub.text.trim();
        if !namespace.is_empty() && !event_hub.is_empty() {
            return ProfileDestination::Typed(Names {
                namespace: namespace.to_owned(),
                event_hub: event_hub.to_owned(),
            });
        }
        // Without issues, connection-string auth holds a stored or a non-empty typed string.
        let fills = self.form.auth == AuthChoice::ConnectionString
            && !self.form.connection_string.is_stored();
        if !fills {
            return ProfileDestination::None;
        }
        let (config, given) = self.form.to_config();
        match filled_names(&config, &given) {
            Ok(Some(filled)) => ProfileDestination::FromString(filled.names),
            Ok(None) => ProfileDestination::None,
            Err(_) => ProfileDestination::Invalid,
        }
    }

    /// The stored secret a profile saved now gets a copy of from the form's data folder; `None`
    /// when the chosen method's secret is typed or the method uses none.
    pub fn new_profile_secret(&self) -> Option<SecretKind> {
        self.form.stored_secret()
    }

    /// The data folder a profile saved now names: the form's when it is plain relative, else
    /// [`DEFAULT_DATA_FOLDER`], so the archive and the secrets file sit in the profile folder.
    pub fn new_profile_data_folder(&self) -> &str {
        new_profile_data_folder(&self.form.data_folder, DEFAULT_DATA_FOLDER)
    }

    /// Opens the row with an empty name and asks for focus in it, unless the row is open
    /// already, the sheet is closed, there is no workspace, the data folder is held, or a
    /// profile loads.
    pub(super) fn new_profile_opened(&mut self, out: &mut Outcome) {
        let refusal = self.open_refusal();
        out.changed = self.new_profile.open(refusal);
    }

    fn open_refusal(&self) -> Option<&'static str> {
        if self.sheet.is_none() {
            return Some("the sheet is closed");
        }
        if self.workspace().is_err() {
            return Some(NO_WORKSPACE);
        }
        if let Some(reason) = self.data_folder_lock() {
            return Some(reason);
        }
        self.profiles.loading().then_some(LOADING)
    }

    /// Closes the row unless a profile is saving; focus then goes to Save as profile… while
    /// nothing holds the data folder (the button is enabled then).
    pub(super) fn new_profile_cancelled(&mut self, out: &mut Outcome) {
        let lock_free = self.data_folder_lock().is_none();
        out.changed = self
            .new_profile
            .cancel(self.save_status.creating(), lock_free);
    }

    /// An edit of the name drops the name's issue; the row's issue follows the form on its own.
    pub(super) fn new_profile_name_edited(&mut self, out: &mut Outcome) {
        out.changed = self.new_profile.name_edited();
    }

    /// A press on Save profile: the row checks the name, the form, and names recalled from the
    /// launch folder; past those, it saves what Save config would write, with the names a typed
    /// connection string gives filled in and the data folder kept inside the new profile folder.
    pub(super) fn create_pressed(&mut self, out: &mut Outcome) {
        self.press_row(NewProfileRow::press, out);
    }

    /// Return in the profile name field: while the row asks to confirm names that are still
    /// recalled, nothing is saved and focus moves to Save anyway, so only a press on that
    /// button confirms; otherwise it presses Save profile.
    pub(super) fn new_profile_name_submitted(&mut self, out: &mut Outcome) {
        self.press_row(NewProfileRow::submitted, out);
    }

    /// Gives `press` what the app knows now and carries out what it answers.
    fn press_row(
        &mut self,
        press: fn(&mut NewProfileRow, PressGate<'_, ToolConfig>) -> PressOutcome,
        out: &mut Outcome,
    ) {
        let target = self.create_target();
        let recalled = self.form.recalled_fields();
        let gate = PressGate {
            refusal: target.as_ref().err().copied(),
            listed: self.profiles.list().entries(),
            form_has_issues: !self.form.issues().is_empty(),
            target_recalled: !recalled.is_empty(),
        };
        match (press(&mut self.new_profile, gate), target) {
            (PressOutcome::Start(name), Ok(workspace)) => {
                self.start_create(workspace, name, recalled, out);
            }
            (PressOutcome::Ignored(_), _) | (PressOutcome::Start(_), Err(_)) => {
                out.changed = false;
            }
            (PressOutcome::NameIssue, _) => {}
            (PressOutcome::FormIssues, _) => self.show_issues = true,
            (PressOutcome::AskConfirm, _) => debug!(
                namespace_recalled = recalled.namespace,
                event_hub_recalled = recalled.event_hub,
                "Save profile asks to confirm the names recalled from the launch folder"
            ),
        }
    }

    /// Starts the save: the form's config with the names its typed connection string gives,
    /// the data folder kept inside the profile folder, and the current data folder as the
    /// source of a stored secret. A fill that fails ends the press as a failed save.
    fn start_create(
        &mut self,
        workspace: Workspace,
        name: ProfileName,
        recalled: RecalledFields,
        out: &mut Outcome,
    ) {
        let (mut config, given) = self.config_with_rules();
        let folder = self.new_profile_data_folder().to_owned();
        if folder != config.storage.base_data_folder {
            debug!(
                "the form's data folder is not plain relative; the new profile uses the default"
            );
        }
        config.storage.base_data_folder = folder;
        let filled = match filled_names(&config, &given) {
            Ok(filled) => filled,
            Err(text) => {
                self.profile_save_failed(&name, text);
                return;
            }
        };
        let names = filled.as_ref().map(|filled| &filled.names);
        let request = self.profiles.next_request();
        info!(
            request,
            profile = name.as_str(),
            namespace_recalled = recalled.namespace,
            event_hub_recalled = recalled.event_hub,
            names_filled = filled.is_some(),
            namespace = names.map(|names| names.namespace.as_str()),
            event_hub = names.map(|names| names.event_hub.as_str()),
            "saving the form as a new profile"
        );
        let config = filled.map_or(config, |filled| filled.config);
        let stored_from = self.form.stored_secret().map(|_| self.data_paths());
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

    /// A profile save that failed with `text`: a Danger toast and the footer's "Not saved";
    /// the row, its name, and the home stay.
    fn profile_save_failed(&mut self, name: &ProfileName, text: String) {
        warn!(profile = name.as_str(), error = %text, "saving the profile failed");
        self.toast(
            ToastKind::Danger,
            format!(
                "Could not save profile {}: {}",
                name.as_str(),
                display_line(text.chars())
            ),
        );
        self.save_status = SaveStatus::Failed(text);
    }

    /// The workspace a press saves into, or why a press can't start now.
    fn create_target(&self) -> Result<Workspace, &'static str> {
        if self.save_status.is_saving() {
            return Err("a save is running");
        }
        if self.profiles.loading() {
            return Err(LOADING);
        }
        if let Some(reason) = self.data_folder_lock() {
            return Err(reason);
        }
        self.workspace().cloned().map_err(|_| NO_WORKSPACE)
    }

    /// The answer to create `request`. A stale or crossed answer changes nothing.
    pub(super) fn profile_created(
        &mut self,
        request: u64,
        result: Result<Profile, String>,
        out: &mut Outcome,
    ) {
        let name = match std::mem::replace(&mut self.save_status, SaveStatus::Idle) {
            SaveStatus::Saving(SaveTo::NewProfile {
                name,
                request: pending,
            }) if pending == request => name,
            other @ (SaveStatus::Saving(SaveTo::NewProfile { .. } | SaveTo::Home(_))
            | SaveStatus::Idle
            | SaveStatus::Saved
            | SaveStatus::Failed(_)) => {
                self.save_status = other;
                match &result {
                    Ok(profile) => debug!(
                        request,
                        profile = profile.name(),
                        "a profile save answered that no create waits on; dropped"
                    ),
                    Err(text) => debug!(
                        request,
                        error = %text,
                        "a failed profile save answered that no create waits on; dropped"
                    ),
                }
                out.changed = false;
                return;
            }
        };
        match result {
            Ok(profile) => self.profile_saved(profile, out),
            Err(text) => {
                self.profile_save_failed(&name, text);
                self.reopen_for_failure("profile save", out);
            }
        }
    }

    /// A saved `profile` holds the typed secrets now, so they leave the form; the row closes, the
    /// listing is read again while the sheet is open, and the profile opens through a load
    /// unless something holds the data folder.
    fn profile_saved(&mut self, profile: Profile, out: &mut Outcome) {
        self.form.clear_secrets();
        self.send.refresh_destination(&self.form);
        let lock = self.data_folder_lock();
        self.new_profile
            .saved(lock.is_none() && self.sheet.is_some());
        if self.sheet.is_some() {
            self.refresh_profiles(out);
        }
        let name = profile.name().to_owned();
        match lock {
            None => {
                info!(profile = profile.name(), "profile created; opening it");
                self.start_load(ConfigHome::Profile(profile), out);
                self.set_profile_note(ProfileNote::Created(name));
            }
            Some(reason) => {
                info!(
                    profile = profile.name(),
                    reason, "profile created; not switched"
                );
                self.set_profile_note(ProfileNote::CreatedNotSwitched { name, reason });
            }
        }
    }
}

/// `config` with the names the connection string in `given` fills in, and those names: `Some`
/// when it filled a name, `None` when nothing was missing or no string was typed.
///
/// # Errors
/// The fill's error text, which never holds the connection string.
pub(super) fn filled_names(
    config: &ToolConfig,
    given: &SensitiveValues,
) -> Result<Option<Filled>, String> {
    match with_typed_names(config, given) {
        Ok(Cow::Owned(named)) => {
            let target = &named.target;
            let names = target.namespace.clone().zip(target.event_hub.clone());
            Ok(names.map(|(namespace, event_hub)| Filled {
                names: Names {
                    namespace,
                    event_hub,
                },
                config: named,
            }))
        }
        Ok(Cow::Borrowed(_)) => Ok(None),
        Err(error) => Err(format!("{error:#}")),
    }
}

/// The confirm line for the names still recalled; `None` once neither is.
fn confirm_line(fields: RecalledFields) -> Option<String> {
    let names = match (fields.namespace, fields.event_hub) {
        (true, true) => "The namespace and event hub",
        (true, false) => "The namespace",
        (false, true) => "The event hub",
        (false, false) => return None,
    };
    Some(format!(
        "{names} came from the launch folder's config.json. {TRUSTED_WITHOUT_ASKING}"
    ))
}

#[cfg(test)]
mod tests;
