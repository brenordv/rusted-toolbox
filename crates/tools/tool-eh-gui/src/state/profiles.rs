//! Profiles in the app state: what the home's `config.json` gives the form, and what a load the
//! shared [`Profiles`](common_gui_capture::profiles::Profiles) model accepts changes in this app.
//!
//! A pick only starts a load; the answer changes the home, and only through `apply_load`, when
//! nothing holds the data folder.

use super::{AppState, ConnectionState, Effect, Outcome, SaveStatus};
use crate::form::{ConnectForm, SecretKind};
use common_capture::filters::CaptureFilters;
use common_capture_store::config_file::{ConfigLoad, ExportSettings};
use common_capture_store::export::DiskWriteMode;
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, ProfileEntry, Workspace};
use common_gui_capture::profiles::{
    HomeChange, LoadOutcome, PickOutcome, ProfileSwitch, SecretLabel, log_label,
};
use common_gui_capture::views::profiles::PickerWords;
use common_utils::string_utils::display_line;
use eh_persistence::config::{StorageConfig, ToolConfig};
use std::path::{Path, PathBuf};
use tracing::{info, warn};

/// The profile model over eh's config and secrets.
pub(super) type Profiles = common_gui_capture::profiles::Profiles<ToolConfig, SecretKind>;
/// The workspace's profiles as last listed.
pub type ProfileList = common_gui_capture::profiles::ProfileList<ToolConfig>;
/// What a pick's outcome has to say.
pub type ProfileNote = common_gui_capture::profiles::ProfileNote<SecretKind>;

/// The picker's name for the folder eh-gui started in.
const LAUNCH_FOLDER: &str = "Launch folder";
/// The caption for a `config.json` another tool wrote.
const FOREIGN_CAPTION: &str = "A config.json here belongs to another tool; it was not loaded";
/// The profile picker's words.
pub const PICKER_WORDS: PickerWords = PickerWords {
    launch: LAUNCH_FOLDER,
    list_command: "eh profile list",
    launch_saves: true,
};
// The names the sheet's sentences use for the three folder settings of a `config.json`.
const DATA_FOLDER: &str = "data folder";
const EXPORT_FOLDER: &str = "export folder";
const RECEIVED_PATH: &str = "received message path";

impl SecretLabel for SecretKind {
    fn cleared(&self) -> &'static str {
        match self {
            Self::ConnectionString => {
                "The connection string you typed was cleared; it wasn't saved."
            }
            Self::ClientSecret => "The client secret you typed was cleared; it wasn't saved.",
        }
    }
}

/// What a `config.json` gives a home: the form, the capture rules, the export settings, the
/// caption saying what happened to the file, and the caption naming the folder settings that
/// were not used. Neither caption holds a value from the file.
#[derive(Debug)]
pub struct Recalled {
    pub form: ConnectForm,
    pub rules: CaptureFilters,
    pub export: ExportSettings,
    pub caption: Option<String>,
    /// Set when the config named a folder its home does not use; the form and the export
    /// settings hold the default in its place.
    pub folders_caption: Option<String>,
}

impl Recalled {
    fn defaults(caption: Option<String>) -> Self {
        Self {
            form: ConnectForm::default(),
            rules: CaptureFilters::default(),
            export: ExportSettings::default(),
            caption,
            folders_caption: None,
        }
    }
}

/// The form, rules, export settings, and captions `load` (the reading of `home`'s
/// `config.json`) gives. A launch folder's config marks the form's names as recalled from it,
/// and a folder it names outside the launch folder is replaced by its default before anything
/// reads the config (see [`keep_folders_inside`]). A failed read logs once and leaves the
/// defaults.
pub fn recalled(home: &ConfigHome, load: Result<ConfigLoad<ToolConfig>, String>) -> Recalled {
    match load {
        Ok(ConfigLoad::Missing) => Recalled::defaults(None),
        Ok(ConfigLoad::Foreign) => Recalled::defaults(Some(FOREIGN_CAPTION.to_owned())),
        Ok(ConfigLoad::Loaded(mut config)) => {
            let folders_caption = keep_folders_inside(home, &mut config);
            let (mut form, loaded) = ConnectForm::from_config(&config);
            let source = match home {
                ConfigHome::CurrentFolder(_) => {
                    form.names_from_launch_folder = true;
                    "config.json".to_owned()
                }
                ConfigHome::Profile(profile) => {
                    format!("profile {}", display_line(profile.name().chars()))
                }
            };
            Recalled {
                form,
                rules: config.capture.filters.clone(),
                export: config.storage.export.clone(),
                caption: Some(format!("Loaded from {source}: {}", loaded.join(", "))),
                folders_caption,
            }
        }
        Err(error) => {
            warn!(error = %error, "config.json was not loaded");
            Recalled::defaults(Some(format!("config.json was not loaded: {error}")))
        }
    }
}

/// Replaces each folder `config` names that `home` does not use
/// ([`ConfigHome::uses_recalled_folder`]: under the launch folder, any folder that is not plain
/// relative) with its default, and returns the caption naming those settings; `None` when every
/// folder is used. A replaced received message path also turns the disk-write mode back to its
/// default, so a folder the user never chose does not start receiving files. The check reads
/// the text only, so no folder is touched. Logs the replaced settings by name once, never a
/// value.
fn keep_folders_inside(home: &ConfigHome, config: &mut ToolConfig) -> Option<String> {
    let defaults = StorageConfig::default();
    let storage = &mut config.storage;
    let mut named = Vec::new();
    let mut not_used = Vec::new();
    if !home.uses_recalled_folder(&storage.base_data_folder) {
        storage.base_data_folder = defaults.base_data_folder;
        named.push(format!("a {DATA_FOLDER}"));
        not_used.push("storage.base_data_folder");
    }
    if !home.uses_recalled_folder(&storage.export.export_folder) {
        storage.export.export_folder = defaults.export.export_folder;
        named.push(format!("an {EXPORT_FOLDER}"));
        not_used.push("storage.export.export_folder");
    }
    let message_files_off = default_unused_received_path(home, storage);
    if message_files_off {
        named.push(format!("a {RECEIVED_PATH}"));
        not_used.push("storage.disk_write.received_msg_path");
        if storage.disk_write.mode != defaults.disk_write.mode {
            storage.disk_write.mode = defaults.disk_write.mode;
            not_used.push("storage.disk_write.mode");
        }
    }
    let mut caption = match named.as_slice() {
        [] => return None,
        [one] => format!("config.json names {one} outside this folder; it was not used."),
        [first, second] => format!(
            "config.json names {first} and {second} outside this folder; they were not used."
        ),
        [first, second, third, ..] => format!(
            "config.json names {first}, {second}, and {third} outside this folder; they were not \
             used."
        ),
    };
    if message_files_off {
        caption.push_str(" Writing message files is off.");
    }
    info!(
        not_used = %not_used.join(", "),
        "the launch folder's config names folders outside it; using the defaults"
    );
    Some(caption)
}

/// Replaces the received message path of `storage` with its default when `home` does not use
/// it ([`ConfigHome::uses_recalled_folder`]); true when it did.
fn default_unused_received_path(home: &ConfigHome, storage: &mut StorageConfig) -> bool {
    let unused = !home.uses_recalled_folder(&storage.disk_write.received_msg_path);
    if unused {
        storage.disk_write.received_msg_path =
            StorageConfig::default().disk_write.received_msg_path;
    }
    unused
}

/// Makes `storage` one that `home` recalls whole from its `config.json`, or says why it cannot.
/// With message files off, a received message path `home` does not use
/// ([`ConfigHome::uses_recalled_folder`]) is replaced by its default, which is what
/// [`keep_folders_inside`] gives for it. A profile uses any folder, so nothing changes there.
///
/// # Errors
/// A sentence naming the first folder setting `home` does not use, never its value: the data
/// folder, the export folder, or, with message files on, the received message path.
pub(super) fn recallable_folders(
    home: &ConfigHome,
    storage: &mut StorageConfig,
) -> Result<(), String> {
    if storage.disk_write.mode == DiskWriteMode::Off {
        default_unused_received_path(home, storage);
    }
    let setting = if !home.uses_recalled_folder(&storage.base_data_folder) {
        DATA_FOLDER
    } else if !home.uses_recalled_folder(&storage.export.export_folder) {
        EXPORT_FOLDER
    } else if !home.uses_recalled_folder(&storage.disk_write.received_msg_path) {
        RECEIVED_PATH
    } else {
        return Ok(());
    };
    Err(format!(
        "The {setting} is outside this folder; config.json here keeps only folders inside. Pick \
         one inside or use a profile."
    ))
}

impl AppState {
    /// The home, the picker's list, the pending load, and its note.
    pub(crate) fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// The folder `config.json` is read from and saved to.
    pub fn home(&self) -> &ConfigHome {
        self.profiles.home()
    }

    /// The folder eh-gui started in.
    pub fn launch_folder(&self) -> &Path {
        self.profiles.launch_folder()
    }

    /// The workspace, or why there is none (no home folder, a bad `EH_WORKSPACE`).
    pub fn workspace(&self) -> Result<&Workspace, &str> {
        self.profiles.workspace()
    }

    /// The workspace's profiles as last listed.
    pub fn profile_list(&self) -> &ProfileList {
        self.profiles.list()
    }

    /// The pending profile load, if any.
    pub fn profile_switch(&self) -> &ProfileSwitch {
        self.profiles.switch()
    }

    /// What the last pick left to say, while the sheet is open.
    pub fn profile_note(&self) -> Option<&ProfileNote> {
        self.profiles.note()
    }

    /// The home a picker label names: the launch folder, a listed profile that loads, or the
    /// current home; `None` for a label that names none of them.
    pub fn home_for_label(&self, label: &str) -> Option<ConfigHome> {
        self.profiles.home_for_label(label, &PICKER_WORDS)
    }

    /// The data folder the form names, from the home: under a profile, a relative folder sits
    /// in the profile folder; under the launch folder it stays relative.
    pub fn data_paths(&self) -> DataPaths {
        self.home().data_paths(self.form.data_folder.trim())
    }

    /// Starts on `launch_folder` with `workspace`: the home is the launch folder and nothing is
    /// listed yet. Call it before the first frame: it moves the home without the lock check or
    /// a data folder switch.
    pub(crate) fn set_launch(
        &mut self,
        launch_folder: PathBuf,
        workspace: Result<Workspace, String>,
    ) {
        self.profiles.set_launch(launch_folder, workspace);
    }

    /// Lists the workspace again, keeping the entries shown meanwhile; nothing without one.
    pub(super) fn refresh_profiles(&mut self, out: &mut Outcome) {
        if let Some((request, workspace)) = self.profiles.refresh() {
            out.effects
                .push(Effect::ListProfiles { request, workspace });
        }
    }

    pub(super) fn profiles_listed(
        &mut self,
        request: u64,
        result: Result<Vec<ProfileEntry<ToolConfig>>, String>,
        out: &mut Outcome,
    ) {
        out.changed = self.profiles.listed(request, result);
    }

    /// Starts loading `to`'s `config.json`, unless something holds the data folder; picking
    /// the current home drops a pending load.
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

    /// Starts loading `to`'s `config.json`, even when `to` is the current home, in place of
    /// any pending load; the answer changes the home only through `apply_load`.
    pub(super) fn start_load(&mut self, to: ConfigHome, out: &mut Outcome) {
        let (request, home) = self.profiles.start_load(to);
        out.effects.push(Effect::LoadProfile { request, home });
    }

    pub(super) fn profile_loaded(
        &mut self,
        request: u64,
        result: Result<ConfigLoad<ToolConfig>, String>,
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

    /// The only place a pick changes anything: replaces the form, the rules, and the export
    /// options with what the new home's `config.json` gives, moves the home, resets what
    /// belonged to the old form, and moves the data folder. A profile that can't be opened
    /// changes nothing but the note; the launch folder always opens, with the startup captions.
    fn apply_load(
        &mut self,
        change: HomeChange,
        result: Result<ConfigLoad<ToolConfig>, String>,
        out: &mut Outcome,
    ) {
        if let Some((name, text)) = profile_failure(change.to(), &result) {
            warn!(profile = %name, error = %text, "the profile could not be opened");
            self.set_profile_note(ProfileNote::LoadFailed { name, text });
            return;
        }
        let typed = self.form.typed_secret();
        let Recalled {
            form,
            rules,
            export,
            caption,
            folders_caption,
        } = recalled(change.to(), result);
        self.form = form;
        self.read
            .reseed(&rules, export.format, export.include_metadata);
        self.archive.reseed(&export);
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
        self.config_caption = caption;
        self.folders_caption = folders_caption;
        let paths = self.data_paths();
        self.change_data_folder(paths, out);
        if let Some(kind) = typed {
            self.set_profile_note(ProfileNote::SecretCleared(kind));
        }
        info!(profile = %log_label(self.home()), "profile switched");
    }

    /// Shows `note` under the picker while the sheet is open; with the sheet closed nothing
    /// would show it, so it toasts instead.
    pub(super) fn set_profile_note(&mut self, note: ProfileNote) {
        if self.sheet.is_some() {
            self.profiles.set_note(Some(note));
            return;
        }
        let (kind, title) = note.toast();
        self.toast_titled(kind, title, note.text());
    }

    /// Drops the note.
    pub(super) fn clear_profile_note(&mut self) {
        self.profiles.set_note(None);
    }
}

/// The profile's name and why it can't be opened, when `to` is a profile and `result` gives no
/// config; `None` for a config, and always for the launch folder.
fn profile_failure(
    to: &ConfigHome,
    result: &Result<ConfigLoad<ToolConfig>, String>,
) -> Option<(String, String)> {
    let profile = match to {
        ConfigHome::CurrentFolder(_) => return None,
        ConfigHome::Profile(profile) => profile,
    };
    let text = match result {
        Ok(ConfigLoad::Loaded(_)) => return None,
        Ok(ConfigLoad::Missing) => "its config.json is gone".to_owned(),
        Ok(ConfigLoad::Foreign) => "its config.json belongs to another tool".to_owned(),
        Err(text) => text.clone(),
    };
    Some((profile.name().to_owned(), text))
}

#[cfg(test)]
mod tests;
