//! The app state and its transition function.
//!
//! `apply` is pure: it changes the state and returns the effects the runtime glue carries out
//! (spawning work, quitting, reopening the window). It never touches a `Tx`, does I/O, or reads
//! the clock, so every transition is testable without a window.

mod area_focus;
mod area_scroll;
mod new_profile;
mod panes;
mod profiles;
mod publish;
mod quit;
mod sections;
mod session;

pub(crate) use area_focus::Focused;
pub(crate) use profiles::loaded_config;
pub use profiles::{PICKER_WORDS, PasswordLabel, ProfileNote};
pub use quit::{Job, still_finishing_text};
pub use sections::{ListSection, Section, SheetPurpose};
pub use session::{
    ConnectionState, EngineDone, EngineSession, Failure, FailureStage, SessionPort, Subscription,
    UiDelivery, broker_address, broker_line,
};

use crate::archive::{ArchiveEffect, ArchiveInput, ArchiveState, SEARCH_SPEC};
use crate::form::{ConnectForm, PendingSave, relative_ca_file};
use crate::publish::{PublishInput, PublishRequest, PublishState};
use crate::read::{InspectorInput, ReadEffect, ReadInput, ReadState};
use crate::services::{ConnectRequest, CreateRequest, SaveRequest, Services};
use area_focus::AreaFocus;
use area_scroll::AreaScroll;
use chrono::{DateTime, Utc};
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileEntry, ProfileName, Workspace};
use common_cli::app_logger::FileLogging;
use common_gui_capture::archive::CancelReason;
use common_gui_capture::new_profile::NewProfileRow;
use common_gui_capture::profiles::data_folder_text;
use common_gui_capture::quit::QuitWatch;
use common_gui_capture::session_log::SessionLog;
use common_gui_rune::Theme;
use common_gui_rune::notices::{Notices, ToastInput, ToastKind, ToastMark};
use common_gui_rune::tokens::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH};
use common_utils::file_system::get_current_dir;
use mqtt_core::config::{MqttConfig, SensitiveValues};
use rune::TextEdit;
use rune_kit::PaneState;
use std::path::PathBuf;
use tracing::{debug, info};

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
    /// The last save landed. The sheet says so while [`ConnectForm::is_as_saved`].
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
    SectionPicked(Section),
    OpenSheet(SheetPurpose),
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
    /// Something for the Export section.
    Archive(ArchiveInput),
    /// Something for the Publish section.
    Publish(PublishInput),
}

impl Input {
    /// `input` for the inspector of `section`.
    pub fn inspector(section: ListSection, input: InspectorInput) -> Self {
        match section {
            ListSection::Read => Self::Read(ReadInput::Inspector(input)),
            ListSection::Export => Self::Archive(ArchiveInput::Inspector(input)),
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
    /// Work the Export section asked for.
    Archive(ArchiveEffect),
    /// Publish a run's messages; the answers come back as [`PublishInput::Progress`] and one
    /// [`PublishInput::Finished`].
    Publish(PublishRequest),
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
    /// Where the focus was in each section.
    area_focus: AreaFocus,
    /// Where the lists and the sidebars of the sections are scrolled to.
    pub(crate) scroll: AreaScroll,
    pub connection: ConnectionState,
    pub read: ReadState,
    pub archive: ArchiveState,
    /// The Export section's Topic filter field; an empty one searches every topic.
    pub topic_search: TextEdit,
    pub publish: PublishState,
    pub form: ConnectForm,
    /// The open connection sheet's purpose; `None` while it is closed.
    pub sheet: Option<SheetPurpose>,
    /// Whether the sheet's profile picker lists its options.
    pub profile_picker_open: bool,
    /// Where the settings come from, the picker's list, and the pending load.
    profiles: profiles::Profiles,
    /// The Save as profile row.
    new_profile: NewProfileRow,
    /// Connect attempts abandoned while preparing, until each answers; they hold the data
    /// folder meanwhile.
    abandoned_attempts: Vec<u64>,
    /// Set by the first Connect or Save with form issues, and by a sheet that opens to fix them,
    /// so an untouched form shows none.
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
    logged_answer: Option<session::LoggedAnswer>,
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
            area_focus: AreaFocus::default(),
            scroll: AreaScroll::default(),
            connection: ConnectionState::Disconnected,
            read: ReadState::default(),
            archive: ArchiveState::new(SEARCH_SPEC),
            topic_search: TextEdit::new(""),
            publish: PublishState::default(),
            form: ConnectForm::default(),
            sheet: None,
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
            Input::SectionPicked(section) => self.section_picked(section, &mut out),
            Input::OpenSheet(purpose) => self.open_sheet(purpose, &mut out),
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
            Input::Archive(input) => self.archive_input(input, &mut out),
            Input::Publish(input) => self.publish_input(input, &mut out),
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
        if read.export_failed {
            self.reopen_for_failure("message export", out);
        }
    }

    /// The form's config with the read rules in force, so a session's first filters and a saved
    /// `config.json` match the sidebar, and the typed password.
    fn config_with_rules(&self) -> (MqttConfig, SensitiveValues) {
        let (mut config, given) = self.form.to_config();
        config.read.filters = self.read.rules_applied.clone();
        (config, given)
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
        let pending = self.form.pending_save();
        self.save_status = SaveStatus::Saving(SaveTo::Home(pending));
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
            Err(text) => self.profile_save_failed(text, out),
        }
    }

    /// A profile save that failed with `text`: a Danger toast and the footer's "Not saved", in a
    /// window that comes back for them when it is closed.
    fn profile_save_failed(&mut self, text: String, out: &mut Outcome) {
        self.toast(
            ToastKind::Danger,
            format!("Could not save the profile: {text}"),
        );
        self.save_status = SaveStatus::Failed(text);
        self.reopen_for_failure("profile save", out);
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
        if self.archive.bulk.is_running() {
            return Some("The data folder can change once the bulk export ends.");
        }
        if self.read.export_running() || self.archive.inspector.export.is_running() {
            return Some("The data folder can change once the message export ends.");
        }
        if self.publish.run.is_running() {
            return Some("The data folder can change once the publish ends.");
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

    /// Points the archive slot at the folder the form names now; the search results of the old
    /// one go.
    fn switch_data_folder(&mut self, out: &mut Outcome) {
        self.archive.folder_changed();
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
        self.archive.window_closed();
        self.publish.run.request_cancel(CancelReason::WindowClosed);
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
        out.changed |= self.archive.tick(now);
        out.changed |= self.publish.run.tick(now);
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

    /// Toasts a failure unless `shown_by`, the section whose content shows it in place, is the
    /// one in view: a toast there would repeat it. The Read section shows no failure in place
    /// while the still-finishing notice takes its content.
    fn failure_toast(&mut self, shown_by: Section, text: String) {
        let in_place = match shown_by {
            Section::Read => !self.still_finishing_shows(),
            Section::Export | Section::Publish => true,
        };
        if self.section != shown_by || !in_place {
            self.toast(ToastKind::Danger, text);
        }
    }

    /// Brings a closed window back to show that `failed` did, unless the app is quitting.
    fn reopen_for_failure(&mut self, failed: &'static str, out: &mut Outcome) {
        if self.quit.window_closed() && self.quit.reopened() {
            info!(failed, "a failure with the window closed; reopening it");
            out.effects.push(Effect::ReopenWindow);
        }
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
}

#[cfg(test)]
mod tests;
