//! The app state and its transition function.
//!
//! `apply` is pure: it changes the state and returns the effects the runtime glue carries out
//! (spawning work, quitting, reopening the window). It never touches a `Tx`, does I/O, or reads
//! the clock, so every transition is testable without a window.

mod new_profile;
mod profiles;
mod quit;
mod session;

pub(crate) use profiles::loaded_config;
pub use profiles::{PICKER_WORDS, PasswordLabel, ProfileNote};
pub use quit::{Job, still_finishing_text};
pub use session::{
    ConnectionState, EngineDone, EngineSession, Failure, FailureStage, SessionPort, Subscription,
    UiDelivery, broker_address, broker_line,
};

use crate::form::{ConnectForm, PendingSave, relative_ca_file};
use crate::read::{InspectorInput, ReadEffect, ReadInput, ReadState};
use crate::services::{ConnectRequest, CreateRequest, SaveRequest, Services};
use chrono::{DateTime, Utc};
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileEntry, ProfileName, Workspace};
use common_cli::app_logger::FileLogging;
use common_gui_capture::new_profile::NewProfileRow;
use common_gui_capture::profiles::data_folder_text;
use common_gui_capture::quit::QuitWatch;
use common_gui_capture::session_log::SessionLog;
use common_gui_rune::Theme;
use common_gui_rune::notices::{Notices, ToastInput, ToastKind, ToastMark};
use common_gui_rune::panes::{PaneFit, fit, hold_shown};
use common_gui_rune::tokens::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH};
use common_utils::file_system::get_current_dir;
use mqtt_core::config::{MqttConfig, SensitiveValues};
use rune_kit::PaneState;
use std::path::PathBuf;
use tracing::{debug, info};

/// The sections of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Read,
}

/// What a line of the session log is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    /// A connect that failed, or the session's own failure.
    Error,
    /// The connection came, went, or ended.
    Connection,
}

/// The result of the last save (Save profile, or the Save as profile row's), shown in the
/// sheet's footer.
#[derive(Clone, Debug)]
pub enum SaveStatus {
    Idle,
    /// A save runs to where `SaveTo` says.
    Saving(SaveTo),
    Saved,
    Failed(String),
}

/// Where a running save writes.
#[derive(Clone, Debug)]
pub enum SaveTo {
    /// The open profile's `config.json`; the password it stores updates the form when it lands.
    Home(PendingSave),
    /// A new profile folder named `name`, for create `request`.
    NewProfile { name: ProfileName, request: u64 },
}

impl SaveStatus {
    pub fn is_saving(&self) -> bool {
        match self {
            Self::Saving(_) => true,
            Self::Idle | Self::Saved | Self::Failed(_) => false,
        }
    }

    /// The name of the profile a running save creates; `None` for any other status.
    pub fn creating(&self) -> Option<&ProfileName> {
        match self {
            Self::Saving(SaveTo::NewProfile { name, .. }) => Some(name),
            Self::Saving(SaveTo::Home(_)) | Self::Idle | Self::Saved | Self::Failed(_) => None,
        }
    }
}

/// Something that happened: a user action, a background result, or the clock.
#[derive(Debug)]
pub enum Input {
    OpenSheet,
    CloseSheet,
    ConnectPressed,
    DisconnectPressed,
    /// Save profile, into the open profile.
    SavePressed,
    /// The answer to [`Effect::SaveConfig`].
    ConfigSaved(Result<(), String>),
    DataFolderPicked(PathBuf),
    CaFilePicked(PathBuf),
    CaFileCleared,
    Toast(ToastInput),
    /// Open the error details modal on the whole of `text`; `toast` names the card it opened
    /// from, if any.
    ShowDetails {
        title: String,
        text: String,
        toast: Option<u64>,
    },
    CloseDetails,
    /// The details modal's text reached the clipboard.
    DetailsCopied(DateTime<Utc>),
    WindowClosed(DateTime<Utc>),
    ForceQuit,
    Tick(DateTime<Utc>),
    /// The system's appearance, read by the app itself (true: dark).
    AppearanceChanged(bool),
    /// The answer to [`Effect::PrepareSession`] `attempt`.
    SessionReady {
        attempt: u64,
        result: Result<EngineSession, String>,
    },
    Delivery(UiDelivery),
    SessionDone(EngineDone),
    /// A pick of where the settings come from.
    ProfilePicked(ConfigHome),
    /// The answer to [`Effect::LoadProfile`] `request`.
    ProfileLoaded {
        request: u64,
        result: Result<ConfigLoad<MqttConfig>, String>,
    },
    /// The answer to [`Effect::ListProfiles`] `request`.
    ProfilesListed {
        request: u64,
        result: Result<Vec<ProfileEntry<MqttConfig>>, String>,
    },
    /// Save as profile… was pressed: the row with the profile name opens.
    NewProfileOpened,
    /// Cancel, or Escape in the profile name field.
    NewProfileCancelled,
    /// The profile name field changed.
    NewProfileNameEdited,
    /// The row's Save profile.
    CreateProfilePressed,
    /// Return in the profile name field.
    NewProfileNameSubmitted,
    /// The answer to [`Effect::CreateProfile`] `request`: the new profile, or why it was not
    /// saved.
    ProfileCreated {
        request: u64,
        result: Result<Profile, String>,
    },
    /// Something for the Read section.
    Read(ReadInput),
}

impl Input {
    /// `input` for the inspector of `section`.
    pub fn inspector(section: Section, input: InspectorInput) -> Self {
        match section {
            Section::Read => Self::Read(ReadInput::Inspector(input)),
        }
    }
}

/// Work `apply` asks the runtime glue to do.
#[derive(Debug)]
pub enum Effect {
    /// Open the archive, resolve the broker, build the sink, and start the session; the result
    /// comes back as [`Input::SessionReady`].
    PrepareSession {
        attempt: u64,
        request: ConnectRequest,
    },
    /// Send Stop to the current session.
    StopSession,
    /// Send Stop to a session nothing holds any more.
    StopOrphan(EngineSession),
    SaveConfig(SaveRequest),
    /// Point the archive slot at another data folder and release the old one's lock.
    SwitchDataFolder(DataPaths),
    /// List `workspace`'s profiles; the result comes back as [`Input::ProfilesListed`].
    ListProfiles {
        request: u64,
        workspace: Workspace,
    },
    /// Read what `home` gives the form; the result comes back as [`Input::ProfileLoaded`].
    LoadProfile {
        request: u64,
        home: ConfigHome,
    },
    /// Save the form as a new profile; the result comes back as [`Input::ProfileCreated`].
    CreateProfile(CreateRequest),
    /// Work the Read section asked for.
    Read(ReadEffect),
    ReopenWindow,
    /// Close the archive and end the process.
    Quit,
}

/// What a transition did: the effects to run, whether anything the view reads changed, and how
/// its commit moves. A commit no input caused lands without motion unless it asks for it.
#[derive(Debug, Default)]
pub struct Outcome {
    pub effects: Vec<Effect>,
    pub changed: bool,
    pub motion: Motion,
}

/// How a commit moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// As the runtime decides: a commit no input caused lands without motion.
    #[default]
    Still,
    /// Animate, though no input caused it (the first connect, a toast).
    Animated,
    /// Land at once, whatever else the commit changes: live rows do not animate in.
    Instant,
}

/// The motion of a commit that shows a toast: it moves, though no input may have caused it. One
/// that asked to land at once still does.
fn toast_motion(motion: Motion) -> Motion {
    match motion {
        Motion::Still | Motion::Animated => Motion::Animated,
        Motion::Instant => Motion::Instant,
    }
}

/// The whole UI state.
pub struct AppState {
    pub services: Option<Box<dyn Services>>,
    /// The two kits, built once, and the system appearance as the app read it (none yet leaves
    /// Rune's).
    pub theme: Theme,
    pub sidebar: PaneState,
    /// The window's width at its last layout report, in whole points; `None` before the first.
    pub window_width: Option<f32>,
    /// Whether the connection pill's popover shows.
    pub pill_open: bool,
    pub section: Section,
    pub connection: ConnectionState,
    pub read: ReadState,
    pub form: ConnectForm,
    pub sheet_open: bool,
    /// Whether the sheet's profile picker lists its options.
    pub profile_picker_open: bool,
    /// Where the settings come from, the picker's list, and the pending load.
    profiles: profiles::Profiles,
    /// The Save as profile row.
    new_profile: NewProfileRow,
    /// Connect attempts abandoned while preparing, until each answers; they hold the data
    /// folder meanwhile.
    abandoned_attempts: Vec<u64>,
    /// Set by the first Connect or Save with form issues, so an untouched form shows none.
    pub show_issues: bool,
    pub save_status: SaveStatus,
    pub file_logging: FileLogging,
    /// The toasts and the error details modal.
    notices: Notices,
    /// Whether the window is closed, the jobs it waits for, and whether the app is quitting.
    quit: QuitWatch<Job>,
    /// What happened to the connection since the last Connect.
    pub session_log: SessionLog<LogKind>,
    /// The broker's answer the session log's subscription lines tell, since the last Connect.
    logged_answer: Option<session::FilterAnswer>,
    next_attempt: u64,
    /// The latest time an input brought, for what `apply` must date itself.
    clock: DateTime<Utc>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("section", &self.section)
            .field("connection", &self.connection)
            .field("form", &self.form)
            .field("window_closed", &self.quit.window_closed())
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// A state with no services, for `AppSpec`'s plain constructor; `App::init` replaces it
    /// before the first frame.
    pub fn detached() -> Self {
        Self::new(None, FileLogging::Off)
    }

    /// A state with an empty form on the process's current folder, with no workspace;
    /// [`set_launch`](Self::set_launch) names the launch folder and the workspace.
    pub fn new(services: Option<Box<dyn Services>>, file_logging: FileLogging) -> Self {
        Self {
            services,
            theme: Theme::new(),
            sidebar: PaneState::new(SIDEBAR_WIDTH).range(SIDEBAR_MIN, SIDEBAR_MAX),
            window_width: None,
            pill_open: false,
            section: Section::Read,
            connection: ConnectionState::Disconnected,
            read: ReadState::default(),
            form: ConnectForm::default(),
            sheet_open: false,
            profile_picker_open: false,
            profiles: profiles::Profiles::new(get_current_dir()),
            new_profile: NewProfileRow::default(),
            abandoned_attempts: Vec::new(),
            show_issues: false,
            save_status: SaveStatus::Idle,
            file_logging,
            notices: Notices::default(),
            quit: QuitWatch::default(),
            session_log: SessionLog::default(),
            logged_answer: None,
            next_attempt: 0,
            clock: Utc::now(),
        }
    }

    /// Applies `input` and returns the effects to run.
    pub fn apply(&mut self, input: Input) -> Outcome {
        let mut out = Outcome {
            changed: true,
            ..Outcome::default()
        };
        let toasts_before = self.notices.mark();
        match input {
            Input::OpenSheet => self.open_sheet(&mut out),
            Input::CloseSheet => self.close_sheet(),
            Input::ConnectPressed => self.connect_pressed(&mut out),
            Input::DisconnectPressed => self.disconnect_pressed(&mut out),
            Input::SavePressed => self.save_pressed(&mut out),
            Input::ConfigSaved(result) => self.config_saved(result, &mut out),
            Input::DataFolderPicked(folder) => self.data_folder_picked(folder, &mut out),
            Input::CaFilePicked(file) => self.form.ca_file = Some(file.display().to_string()),
            Input::CaFileCleared => self.form.ca_file = None,
            Input::Toast(input) => {
                out.changed = self.notices.toast_input(input, self.quit.window_closed());
            }
            Input::ShowDetails { title, text, toast } => {
                self.pill_open = false;
                self.notices.show_details(title, &text, toast);
            }
            Input::CloseDetails => out.changed = self.notices.close_details(),
            Input::DetailsCopied(now) => {
                self.clock = now;
                out.changed = self.notices.details_copied(now);
            }
            Input::WindowClosed(at) => self.window_closed(at, &mut out),
            Input::ForceQuit => self.force_quit(&mut out),
            Input::Tick(now) => self.tick(now, &mut out),
            Input::AppearanceChanged(dark) => self.appearance_changed(dark, &mut out),
            Input::SessionReady { attempt, result } => {
                self.session_ready(attempt, result, &mut out);
            }
            Input::Delivery(delivery) => self.delivery(delivery, &mut out),
            Input::SessionDone(done) => self.session_done(done, &mut out),
            Input::ProfilePicked(home) => self.profile_picked(home, &mut out),
            Input::ProfileLoaded { request, result } => {
                self.profile_loaded(request, result, &mut out);
            }
            Input::ProfilesListed { request, result } => {
                out.changed = self.profiles.listed(request, result);
            }
            Input::NewProfileOpened => self.new_profile_opened(&mut out),
            Input::NewProfileCancelled => self.new_profile_cancelled(&mut out),
            Input::NewProfileNameEdited => out.changed = self.new_profile.name_edited(),
            Input::CreateProfilePressed => self.create_pressed(&mut out),
            Input::NewProfileNameSubmitted => self.new_profile_name_submitted(&mut out),
            Input::ProfileCreated { request, result } => {
                self.profile_created(request, result, &mut out);
            }
            Input::Read(input) => self.read_input(input, &mut out),
        }
        self.settle_toasts(toasts_before, &mut out);
        self.quit_rule(&mut out);
        self.settle_waited(&mut out);
        out
    }

    fn read_input(&mut self, input: ReadInput, out: &mut Outcome) {
        let paths = self.data_paths();
        let read = self.read.apply(input, &self.connection, paths);
        for (kind, text) in read.toasts {
            self.toast(kind, text);
        }
        out.effects
            .extend(read.effects.into_iter().map(Effect::Read));
        out.changed = read.changed;
        if read.rows_landed {
            out.motion = Motion::Instant;
        }
    }

    /// The form's config with the read rules in force, so a session's first filters and a saved
    /// `config.json` match the sidebar, and the typed password.
    fn config_with_rules(&self) -> (MqttConfig, SensitiveValues) {
        let (mut config, given) = self.form.to_config();
        config.read.filters = self.read.rules_applied.clone();
        (config, given)
    }

    /// Opens the sheet; refused while a session prepares, runs, or finishes.
    fn open_sheet(&mut self, out: &mut Outcome) {
        if self.connection.is_active() {
            debug!("the connection sheet stays closed: a session is starting, running, or ending");
            out.changed = false;
            return;
        }
        self.sheet_open = true;
        self.refresh_profiles(out);
    }

    /// Closes the sheet and what belongs to it. The form keeps its values.
    fn close_sheet(&mut self) {
        self.sheet_open = false;
        self.profile_picker_open = false;
        self.profiles.set_note(None);
        self.new_profile.close();
        self.form.hide_password();
    }

    fn save_pressed(&mut self, out: &mut Outcome) {
        let profile = match self.home() {
            ConfigHome::Profile(profile) => profile.clone(),
            ConfigHome::CurrentFolder(_) => {
                debug!("Save profile ignored: no profile is open");
                out.changed = false;
                return;
            }
        };
        if self.save_status.is_saving() || self.profiles.loading() {
            debug!("Save profile ignored: a save is running or a profile is loading");
            out.changed = false;
            return;
        }
        if !self.form.issues().is_empty() {
            self.show_issues = true;
            return;
        }
        let (mut config, given) = self.config_with_rules();
        relative_ca_file(&mut config, profile.dir());
        self.save_status = SaveStatus::Saving(SaveTo::Home(self.form.pending_save()));
        out.effects.push(Effect::SaveConfig(SaveRequest {
            config,
            given,
            profile,
            paths: self.data_paths(),
        }));
    }

    fn config_saved(&mut self, result: Result<(), String>, out: &mut Outcome) {
        let pending = match std::mem::replace(&mut self.save_status, SaveStatus::Idle) {
            SaveStatus::Saving(SaveTo::Home(pending)) => pending,
            other @ (SaveStatus::Saving(SaveTo::NewProfile { .. })
            | SaveStatus::Idle
            | SaveStatus::Saved
            | SaveStatus::Failed(_)) => {
                debug!("a profile save answered that no save waits on; dropped");
                self.save_status = other;
                out.changed = false;
                return;
            }
        };
        match result {
            Ok(()) => {
                self.form.settle_after_save(&pending);
                self.save_status = SaveStatus::Saved;
            }
            Err(text) => self.profile_save_failed(text),
        }
    }

    /// A profile save that failed with `text`: a Danger toast and the footer's "Not saved".
    fn profile_save_failed(&mut self, text: String) {
        self.toast(
            ToastKind::Danger,
            format!("Could not save the profile: {text}"),
        );
        self.save_status = SaveStatus::Failed(text);
    }

    /// Why the data folder cannot change now, or `None` when it can: nothing may be using the
    /// current folder. A connect attempt abandoned while preparing holds it until its prepare
    /// answers.
    pub fn data_folder_lock(&self) -> Option<&'static str> {
        if self.connection.is_active() {
            return Some("The data folder can change once the session ends.");
        }
        if !self.abandoned_attempts.is_empty() {
            return Some("The data folder can change once the cancelled connection stops.");
        }
        if self.save_status.is_saving() {
            return Some("The data folder can change once the save finishes.");
        }
        if self.read.export_running() {
            return Some("The data folder can change once the message export ends.");
        }
        None
    }

    fn data_folder_picked(&mut self, folder: PathBuf, out: &mut Outcome) {
        if let Some(reason) = self.data_folder_lock() {
            debug!(reason, "data folder change refused");
            out.changed = false;
            return;
        }
        if self.profiles.loading() {
            debug!("data folder change ignored: a profile is loading");
            out.changed = false;
            return;
        }
        self.form.data_folder = data_folder_text(self.home(), &folder);
        match &self.save_status {
            SaveStatus::Failed(_) => self.save_status = SaveStatus::Idle,
            // A running save holds the data folder lock, which returned above.
            SaveStatus::Idle | SaveStatus::Saving(_) | SaveStatus::Saved => {}
        }
        self.form.forget_stored_password();
        self.switch_data_folder(out);
    }

    /// Points the archive slot at the folder the form names now.
    fn switch_data_folder(&mut self, out: &mut Outcome) {
        let paths = self.data_paths();
        info!(folder = ?paths.base(), "data folder changed");
        out.effects.push(Effect::SwitchDataFolder(paths));
    }

    /// The data folder the form names, from the home: under a profile, a relative folder sits in
    /// the profile folder; with no profile it stays relative.
    pub fn data_paths(&self) -> DataPaths {
        self.home().data_paths(self.form.data_folder.trim())
    }

    fn window_closed(&mut self, at: DateTime<Utc>, out: &mut Outcome) {
        self.clock = at;
        self.quit.close(at);
        self.close_sheet();
        self.notices.close_details();
        self.notices.fold_toasts();
        self.stop_for_close(out);
    }

    fn tick(&mut self, now: DateTime<Utc>, out: &mut Outcome) {
        self.clock = now;
        out.changed = self.notices.tick_toasts();
        out.changed |= self.notices.tick_details(now);
        let connected = match self.connection {
            ConnectionState::Connected { .. } => true,
            ConnectionState::Disconnected
            | ConnectionState::Connecting { .. }
            | ConnectionState::Stopping { .. }
            | ConnectionState::Failed(_) => false,
        };
        out.changed |= self.read.tick(now, connected);
        if out.changed {
            out.motion = Motion::Animated;
        }
        self.reopen_when_overdue(now, out);
    }

    fn appearance_changed(&mut self, dark: bool, out: &mut Outcome) {
        if !self.theme.set(dark) {
            out.changed = false;
            return;
        }
        info!(dark, "using the system appearance");
    }

    /// Toasts a session's failure while the still-finishing notice takes the Read content; any
    /// other time the content shows the failure in place, and a toast would repeat it.
    fn failure_toast(&mut self, text: String) {
        if self.still_finishing_shows() {
            self.toast(ToastKind::Danger, text);
        }
    }

    fn reopen(&mut self, out: &mut Outcome) {
        self.quit.reopened();
        out.effects.push(Effect::ReopenWindow);
    }

    /// Whether the window is closed (the app keeps running for a session's at-end pass).
    pub fn window_is_closed(&self) -> bool {
        self.quit.window_closed()
    }

    /// The toasts and the error details modal.
    pub fn notices(&self) -> &Notices {
        &self.notices
    }

    /// Shows a toast, or holds it while the details modal of another is open.
    pub fn toast(&mut self, kind: ToastKind, text: String) {
        self.notices.toast(kind, text);
    }

    /// Shows what waited for the hold, once it is off; then, when a card arrived or rang since
    /// `before`, the commit changes and moves.
    fn settle_toasts(&mut self, before: ToastMark, out: &mut Outcome) {
        if self.notices.settle(before) {
            out.changed = true;
            out.motion = toast_motion(out.motion);
        }
    }

    /// The widths the sidebar and the inspector show at in a window `window` points wide.
    pub fn pane_fit(&self, window: f32) -> PaneFit {
        fit(window, &self.sidebar, Some(&self.read.inspector.pane))
    }

    /// The sidebar, its stored width first lowered to the width it shows at `window_width`, so a
    /// drag on its edge starts from what the user sees.
    pub fn held_pane(&mut self) -> &mut PaneState {
        let shown = self
            .window_width
            .map(|window| self.pane_fit(window).sidebar);
        hold_shown(&mut self.sidebar, shown);
        &mut self.sidebar
    }

    /// The inspector, held like [`held_pane`](Self::held_pane) holds the sidebar.
    pub fn held_inspector(&mut self) -> &mut PaneState {
        let shown = self
            .window_width
            .and_then(|window| self.pane_fit(window).inspector);
        hold_shown(&mut self.read.inspector.pane, shown);
        &mut self.read.inspector.pane
    }
}

#[cfg(test)]
mod tests;
