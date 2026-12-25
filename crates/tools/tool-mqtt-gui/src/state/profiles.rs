//! Profiles in the app state: what a load that the shared
//! [`Profiles`](common_gui_capture::profiles::Profiles) model accepts changes in this app.
//!
//! "No profile" reads no file and gives the defaults: a `config.json` in the launch folder is
//! never read, and only a profile can be saved to.

use super::{AppState, ConnectionState, Effect, Outcome, SaveStatus};
use crate::form::ConnectForm;
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_gui_capture::profiles::{
    HomeChange, LoadOutcome, PickOutcome, SecretLabel, home_label, log_label,
};
use common_gui_capture::views::profiles::PickerWords;
use mqtt_core::config::MqttConfig;
use std::path::PathBuf;
use tracing::info;

/// The profile model over mqtt's config and its one secret.
pub(crate) type Profiles = common_gui_capture::profiles::Profiles<MqttConfig, PasswordLabel>;
/// What a pick's outcome has to say.
pub type ProfileNote = common_gui_capture::profiles::ProfileNote<PasswordLabel>;

/// The profile picker's words.
pub const PICKER_WORDS: PickerWords = PickerWords {
    launch: "No profile",
    list_command: "mqtt profile list",
    launch_saves: false,
};

/// The one secret the form can hold as typed text: the password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordLabel;

impl SecretLabel for PasswordLabel {
    fn cleared(&self) -> &'static str {
        "The password you typed was cleared; it wasn't saved."
    }
}

impl AppState {
    /// The home, the picker's list, the pending load, and its note.
    pub(crate) fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// Where the settings come from: the open profile, or the launch folder for "No profile".
    pub fn home(&self) -> &ConfigHome {
        self.profiles.home()
    }

    /// The open profile's name as one safe line, or "No profile".
    pub fn profile_label(&self) -> String {
        home_label(self.home(), &PICKER_WORDS)
    }

    /// Starts on `launch_folder` with `workspace`, or why there is none. Call it before the
    /// first frame: it moves the home without the lock check or a data folder switch.
    pub fn set_launch(&mut self, launch_folder: PathBuf, workspace: Result<Workspace, String>) {
        self.profiles.set_launch(launch_folder, workspace);
    }

    /// Lists the workspace again, keeping the entries shown meanwhile; nothing without one.
    pub(super) fn refresh_profiles(&mut self, out: &mut Outcome) {
        if let Some((request, workspace)) = self.profiles.refresh() {
            out.effects
                .push(Effect::ListProfiles { request, workspace });
        }
    }

    /// Starts loading `to`, unless something holds the data folder; picking the current home
    /// drops a pending load.
    pub(super) fn profile_picked(&mut self, to: ConfigHome, out: &mut Outcome) {
        let lock = self.data_folder_lock();
        match self.profiles.picked(to, lock) {
            PickOutcome::Refused(_) | PickOutcome::NoChange => out.changed = false,
            PickOutcome::DroppedPending => {}
            PickOutcome::Load { request, home } => {
                out.effects.push(Effect::LoadProfile { request, home });
            }
        }
    }

    /// Starts loading `to`, even when it is the current home, in place of any pending load; the
    /// answer changes the home only through `apply_load`.
    pub(super) fn start_load(&mut self, to: ConfigHome, out: &mut Outcome) {
        let (request, home) = self.profiles.start_load(to);
        out.effects.push(Effect::LoadProfile { request, home });
    }

    pub(super) fn profile_loaded(
        &mut self,
        request: u64,
        result: Result<ConfigLoad<MqttConfig>, String>,
        out: &mut Outcome,
    ) {
        let lock = self.data_folder_lock();
        match self.profiles.loaded(request, result, lock) {
            LoadOutcome::Stale => out.changed = false,
            LoadOutcome::NotSwitched(reason) => {
                self.set_profile_note(ProfileNote::NotSwitched(reason));
            }
            LoadOutcome::Apply { change, result } => self.apply_load(change, result, out),
        }
    }

    /// The only place a pick changes anything: replaces the form with what the new home gives,
    /// moves the home, resets what belonged to the old form, and moves the data folder. A
    /// profile that can't be opened changes nothing but the note.
    fn apply_load(
        &mut self,
        change: HomeChange,
        result: Result<ConfigLoad<MqttConfig>, String>,
        out: &mut Outcome,
    ) {
        let defaults;
        let config = match (loaded_config(&result), change.to()) {
            (Ok(config), _) => config,
            (Err(text), ConfigHome::Profile(profile)) => {
                let name = profile.name().to_owned();
                self.set_profile_note(ProfileNote::LoadFailed { name, text });
                return;
            }
            // "No profile" has no file to fail on.
            (Err(_), ConfigHome::CurrentFolder(_)) => {
                defaults = MqttConfig::defaults();
                &defaults
            }
        };
        let typed = self.form.password_is_typed();
        self.form = ConnectForm::from_config(config, change.to());
        let export = &config.storage.export;
        self.read
            .reseed(&config.read.filters, export.format, export.include_metadata);
        self.archive.reseed(export);
        self.profiles.apply_home(change);
        self.save_status = SaveStatus::Idle;
        match &self.connection {
            ConnectionState::Failed(_) => self.connection = ConnectionState::Disconnected,
            ConnectionState::Disconnected
            | ConnectionState::Connecting { .. }
            | ConnectionState::Connected { .. }
            | ConnectionState::Stopping { .. } => {}
        }
        self.show_issues = false;
        self.new_profile.clear_issues();
        self.switch_data_folder(out);
        if typed {
            self.set_profile_note(ProfileNote::SecretCleared(PasswordLabel));
        }
        info!(profile = log_label(self.home()), "profile switched");
    }

    /// Shows `note` under the picker while the sheet is open; with the sheet closed nothing
    /// would show it, so it toasts instead.
    pub(super) fn set_profile_note(&mut self, note: ProfileNote) {
        if self.sheet.is_some() {
            self.profiles.set_note(Some(note));
            return;
        }
        let (kind, title) = note.toast();
        self.notices.toast_titled(kind, title, note.text());
    }
}

/// The config a load gave, or why a profile gives none.
pub(crate) fn loaded_config(
    result: &Result<ConfigLoad<MqttConfig>, String>,
) -> Result<&MqttConfig, String> {
    match result {
        Ok(ConfigLoad::Loaded(config)) => Ok(config),
        Ok(ConfigLoad::Missing) => Err("its config.json is gone".to_owned()),
        Ok(ConfigLoad::Foreign) => Err("its config.json belongs to another tool".to_owned()),
        Err(text) => Err(text.clone()),
    }
}

#[cfg(test)]
mod tests;
