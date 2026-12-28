//! The profile picker's model: the folder `config.json` is read from and saved to (the home),
//! the profiles the picker lists, the one load a pick starts, and what that load left to say.
//!
//! A pick only starts a load; the answer moves the home, and only through a [`HomeChange`], which
//! exists only when nothing held the data folder as the answer landed. Request ids only go up, so
//! an answer to an older listing or load can never pass for the current one.

use crate::views::profiles::PickerWords;
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::paths::plain_relative;
use common_capture_store::workspace::{ConfigHome, ProfileEntry, Workspace};
use common_gui_rune::notices::ToastKind;
use common_utils::string_utils::display_line;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Why a state built without a launch has no workspace.
pub const NO_WORKSPACE: &str = "Profiles are not set up in this window";
/// The caption a workspace with no profile folders shows.
pub const NO_PROFILES: &str = "No saved profiles yet.";

/// The workspace's profiles as last listed. No state is final: a new listing starts from any
/// of them.
#[derive(Debug, Default)]
pub enum ProfileList<C> {
    #[default]
    NotLoaded,
    /// A listing runs; `previous` keeps the last entries on screen meanwhile.
    Loading {
        request: u64,
        previous: Option<Vec<ProfileEntry<C>>>,
    },
    Loaded(Vec<ProfileEntry<C>>),
    /// The workspace could not be listed; the text says why.
    Failed(String),
}

impl<C> ProfileList<C> {
    /// The entries to show: the listed ones, or the previous ones while a listing runs.
    pub fn entries(&self) -> Option<&[ProfileEntry<C>]> {
        match self {
            Self::Loaded(entries) => Some(entries),
            Self::Loading { previous, .. } => previous.as_deref(),
            Self::NotLoaded | Self::Failed(_) => None,
        }
    }
}

/// The one profile load a pick starts; the latest pick wins.
#[derive(Debug, Default)]
pub enum ProfileSwitch {
    #[default]
    Idle,
    /// `config.json` of `to` is being read, for load `request`.
    Loading { request: u64, to: ConfigHome },
}

impl ProfileSwitch {
    /// Whether a load runs.
    pub fn is_loading(&self) -> bool {
        match self {
            Self::Idle => false,
            Self::Loading { .. } => true,
        }
    }
}

/// An app's kind of typed secret, for the note a dropped one leaves.
pub trait SecretLabel: Clone + Debug + PartialEq + Eq + 'static {
    /// The note's sentence, such as "The password you typed was cleared; it wasn't saved.".
    fn cleared(&self) -> &'static str;
}

/// What a pick's outcome has to say when it changed nothing or dropped a typed secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileNote<K: SecretLabel> {
    /// A typed, unsaved secret went with the replaced form.
    SecretCleared(K),
    /// The profile could not be opened; the home did not change.
    LoadFailed { name: String, text: String },
    /// The answer came while something held the data folder; nothing changed.
    NotSwitched(&'static str),
    /// A new profile was saved under this name and is opening.
    Created(String),
    /// A new profile was saved while something held the data folder; the home did not change.
    CreatedNotSwitched { name: String, reason: &'static str },
}

impl<K: SecretLabel> ProfileNote<K> {
    /// The note's sentence, with control and bidirectional characters from disk shown as
    /// spaces.
    pub fn text(&self) -> String {
        let text = match self {
            Self::SecretCleared(kind) => kind.cleared().to_owned(),
            Self::LoadFailed { name, text } => format!(
                "Couldn't open profile {name}: {}. Pick another profile or fix its config.json.",
                text.trim_end_matches('.')
            ),
            Self::NotSwitched(reason) => format!("Not switched. {reason}"),
            Self::Created(name) => format!("Saved profile {name}."),
            Self::CreatedNotSwitched { name, reason } => format!(
                "Saved profile {name}, with what you typed. Not switched. {reason} Pick it under \
                 Profile in the connection sheet to use it."
            ),
        };
        display_line(text.chars())
    }

    /// Whether the note reports a failure (drawn in the danger color).
    pub fn is_failure(&self) -> bool {
        match self {
            Self::LoadFailed { .. } => true,
            Self::SecretCleared(_)
            | Self::NotSwitched(_)
            | Self::Created(_)
            | Self::CreatedNotSwitched { .. } => false,
        }
    }

    /// How the note toasts when it lands with the sheet closed: its kind and its own title.
    pub fn toast(&self) -> (ToastKind, Option<&'static str>) {
        match self {
            Self::LoadFailed { .. } => (ToastKind::Danger, None),
            Self::NotSwitched(_) | Self::CreatedNotSwitched { .. } => {
                (ToastKind::Info, Some("Profile not switched"))
            }
            Self::SecretCleared(_) => (ToastKind::Info, Some("Profile switched")),
            Self::Created(_) => (ToastKind::Info, Some("Profile saved")),
        }
    }
}

/// The one permission to move the home after the start: [`Profiles::loaded`] makes it inside
/// [`LoadOutcome::Apply`], after the lock check, and [`Profiles::apply_home`] consumes it. Read
/// where it leads through [`HomeChange::to`]:
///
/// ```
/// use common_gui_capture::profiles::HomeChange;
///
/// fn leads_to(change: &HomeChange) -> &std::path::Path {
///     change.to().dir()
/// }
/// ```
///
/// No other code can make one:
///
/// ```compile_fail,E0451
/// use common_capture_store::workspace::ConfigHome;
/// use common_gui_capture::profiles::HomeChange;
///
/// let change = HomeChange {
///     to: ConfigHome::CurrentFolder("elsewhere".into()),
/// };
/// ```
///
/// Nor can it be copied to move the home again after a later lock check:
///
/// ```compile_fail,E0599
/// use common_gui_capture::profiles::HomeChange;
///
/// fn twice(change: HomeChange) -> (HomeChange, HomeChange) {
///     (change.clone(), change)
/// }
/// ```
pub struct HomeChange {
    to: ConfigHome,
}

impl HomeChange {
    /// The home the change moves to.
    pub fn to(&self) -> &ConfigHome {
        &self.to
    }
}

/// What a pick did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickOutcome {
    /// Something holds the data folder; the text says what.
    Refused(&'static str),
    /// The current home was picked while another load ran; that load is dropped.
    DroppedPending,
    /// The current home was picked with nothing pending.
    NoChange,
    /// Read what `home` holds, for load `request`.
    Load { request: u64, home: ConfigHome },
}

/// What the answer to a load did.
pub enum LoadOutcome<C> {
    /// An answer to an older load, or to none; nothing changed.
    Stale,
    /// Something held the data folder as the answer landed; the home stays.
    NotSwitched(&'static str),
    /// The answer to the pending load: `change` moves the home once the app opened `result`.
    Apply {
        change: HomeChange,
        result: Result<ConfigLoad<C>, String>,
    },
}

/// The app's profile state, over the tool's config `C` and its kinds of typed secret `K`.
#[derive(Debug)]
pub struct Profiles<C, K: SecretLabel> {
    /// The folder the app started in.
    launch_folder: PathBuf,
    /// Where `config.json` is read from and saved to.
    home: ConfigHome,
    /// The workspace, or why there is none.
    workspace: Result<Workspace, String>,
    list: ProfileList<C>,
    switch: ProfileSwitch,
    note: Option<ProfileNote<K>>,
    next_request: u64,
}

impl<C, K: SecretLabel> Profiles<C, K> {
    /// Profiles over `launch_folder`, with no workspace.
    pub fn new(launch_folder: PathBuf) -> Self {
        Self {
            home: ConfigHome::CurrentFolder(launch_folder.clone()),
            launch_folder,
            workspace: Err(NO_WORKSPACE.to_owned()),
            list: ProfileList::NotLoaded,
            switch: ProfileSwitch::Idle,
            note: None,
            next_request: 1,
        }
    }

    /// Starts on `launch_folder` with `workspace`: the home is the launch folder and nothing is
    /// listed yet. Call it before the first frame: it moves the home without the lock check or
    /// a data folder switch.
    pub fn set_launch(&mut self, launch_folder: PathBuf, workspace: Result<Workspace, String>) {
        self.home = ConfigHome::CurrentFolder(launch_folder.clone());
        self.launch_folder = launch_folder;
        self.workspace = workspace;
        self.list = ProfileList::NotLoaded;
    }

    /// The folder `config.json` is read from and saved to.
    pub fn home(&self) -> &ConfigHome {
        &self.home
    }

    /// Moves the home to where `change` leads.
    pub fn apply_home(&mut self, change: HomeChange) {
        self.home = change.to;
    }

    /// The folder the app started in.
    pub fn launch_folder(&self) -> &Path {
        &self.launch_folder
    }

    /// The workspace, or why there is none.
    pub fn workspace(&self) -> Result<&Workspace, &str> {
        self.workspace.as_ref().map_err(String::as_str)
    }

    /// The workspace's profiles as last listed.
    pub fn list(&self) -> &ProfileList<C> {
        &self.list
    }

    /// The pending load, if any.
    pub fn switch(&self) -> &ProfileSwitch {
        &self.switch
    }

    /// Whether a load is pending.
    pub fn loading(&self) -> bool {
        self.switch.is_loading()
    }

    /// What the last pick left to say.
    pub fn note(&self) -> Option<&ProfileNote<K>> {
        self.note.as_ref()
    }

    /// Shows `note`, or drops the one that shows.
    pub fn set_note(&mut self, note: Option<ProfileNote<K>>) {
        self.note = note;
    }

    /// The id of the next request; each call gives a higher one.
    pub fn next_request(&mut self) -> u64 {
        let request = self.next_request;
        self.next_request += 1;
        request
    }

    /// The home a picker label names: the launch folder, a listed profile that loads, or the
    /// current home; `None` for a label that names none of them.
    pub fn home_for_label(&self, label: &str, words: &PickerWords) -> Option<ConfigHome> {
        if label == words.launch {
            return Some(ConfigHome::CurrentFolder(self.launch_folder.clone()));
        }
        if home_label(&self.home, words) == label {
            return Some(self.home.clone());
        }
        self.list
            .entries()?
            .iter()
            .filter(|entry| entry.state.is_ready())
            .find(|entry| display_line(entry.profile.name().chars()) == label)
            .map(|entry| ConfigHome::Profile(entry.profile.clone()))
    }

    /// Lists the workspace again, keeping the entries shown meanwhile: the request's id and the
    /// workspace to list, or `None` without one.
    pub fn refresh(&mut self) -> Option<(u64, Workspace)> {
        let workspace = match &self.workspace {
            Ok(workspace) => workspace.clone(),
            Err(reason) => {
                debug!(reason = %reason, "no workspace to list");
                return None;
            }
        };
        let request = self.next_request();
        let previous = match std::mem::take(&mut self.list) {
            ProfileList::Loaded(entries) => Some(entries),
            ProfileList::Loading { previous, .. } => previous,
            ProfileList::NotLoaded | ProfileList::Failed(_) => None,
        };
        self.list = ProfileList::Loading { request, previous };
        debug!(request, "listing the profiles");
        Some((request, workspace))
    }

    /// The answer to listing `request`; false when it is stale and dropped.
    pub fn listed(&mut self, request: u64, result: Result<Vec<ProfileEntry<C>>, String>) -> bool {
        let current = match &self.list {
            ProfileList::Loading {
                request: pending, ..
            } => *pending == request,
            ProfileList::NotLoaded | ProfileList::Loaded(_) | ProfileList::Failed(_) => false,
        };
        if !current {
            debug!(request, "a stale profile listing was dropped");
            return false;
        }
        self.list = match result {
            Ok(entries) => {
                debug!(request, count = entries.len(), "profiles listed");
                ProfileList::Loaded(entries)
            }
            Err(text) => {
                warn!(error = %text, "the profiles could not be listed");
                ProfileList::Failed(text)
            }
        };
        true
    }

    /// A pick of `to`: starts loading it, unless `lock` says what holds the data folder;
    /// picking the current home drops a pending load.
    pub fn picked(&mut self, to: ConfigHome, lock: Option<&'static str>) -> PickOutcome {
        if let Some(reason) = lock {
            debug!(reason, "profile pick refused");
            return PickOutcome::Refused(reason);
        }
        if to == self.home {
            return match std::mem::take(&mut self.switch) {
                ProfileSwitch::Loading { request, .. } => {
                    debug!(
                        request,
                        "the current home was picked; the pending load is dropped"
                    );
                    PickOutcome::DroppedPending
                }
                ProfileSwitch::Idle => {
                    debug!("the current home was picked; nothing to load");
                    PickOutcome::NoChange
                }
            };
        }
        let (request, home) = self.start_load(to);
        PickOutcome::Load { request, home }
    }

    /// Starts loading `to`, even when `to` is the current home, in place of any pending load,
    /// and drops the note. Gives the request's id and the home to read: the app reads what that
    /// home holds and never compares paths, since the launch folder can be a profile's folder.
    pub fn start_load(&mut self, to: ConfigHome) -> (u64, ConfigHome) {
        let request = self.next_request();
        debug!(request, profile = log_label(&to), "loading a profile");
        self.switch = ProfileSwitch::Loading {
            request,
            to: to.clone(),
        };
        self.note = None;
        (request, to)
    }

    /// The answer to load `request`. `lock` says what holds the data folder now, if anything.
    pub fn loaded(
        &mut self,
        request: u64,
        result: Result<ConfigLoad<C>, String>,
        lock: Option<&'static str>,
    ) -> LoadOutcome<C> {
        let to = match std::mem::take(&mut self.switch) {
            ProfileSwitch::Loading {
                request: pending,
                to,
            } if pending == request => to,
            pending @ ProfileSwitch::Loading { .. } => {
                self.switch = pending;
                debug!(request, "a stale profile load was dropped");
                return LoadOutcome::Stale;
            }
            ProfileSwitch::Idle => {
                debug!(request, "a profile load landed with none pending; dropped");
                return LoadOutcome::Stale;
            }
        };
        if let Some(reason) = lock {
            info!(
                reason,
                profile = log_label(&to),
                "a profile loaded while the data folder was in use; not switched"
            );
            return LoadOutcome::NotSwitched(reason);
        }
        LoadOutcome::Apply {
            change: HomeChange { to },
            result,
        }
    }
}

/// The data folder text a form under `home` holds for `picked`. Under the launch folder, a
/// folder that is the launch folder plus a plain relative remainder gives the remainder: both
/// name the same folder, and the launch folder's `config.json` is recalled only with the
/// relative one. Any other folder, and every folder under a profile, is kept as given. The
/// comparison reads the text only, so another spelling of the launch folder is not matched.
pub fn data_folder_text(home: &ConfigHome, picked: &Path) -> String {
    let launch_folder = match home {
        ConfigHome::CurrentFolder(dir) => dir,
        ConfigHome::Profile(_) => return picked.display().to_string(),
    };
    match picked.strip_prefix(launch_folder) {
        Ok(rest) if plain_relative(&rest.display().to_string()) => rest.display().to_string(),
        Ok(_) | Err(_) => picked.display().to_string(),
    }
}

/// The picker's label for `home`: the words' launch entry, or the profile's name as shown.
pub fn home_label(home: &ConfigHome, words: &PickerWords) -> String {
    match home {
        ConfigHome::CurrentFolder(_) => words.launch.to_owned(),
        ConfigHome::Profile(profile) => display_line(profile.name().chars()),
    }
}

/// `home` as a log field: "launch folder" or the profile's name.
pub fn log_label(home: &ConfigHome) -> &str {
    match home {
        ConfigHome::CurrentFolder(_) => "launch folder",
        ConfigHome::Profile(profile) => profile.name(),
    }
}

#[cfg(test)]
mod tests;
