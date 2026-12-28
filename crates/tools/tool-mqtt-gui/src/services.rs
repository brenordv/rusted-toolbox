//! What the UI asks of the outside world, and the production implementation over the tokio
//! runtime, the archive slot, and Rune's `AppHandle`.
//!
//! A background failure is logged here, on the thread that hit it, before its answer is posted;
//! the state machine logs no answer.

pub mod publishing;

use crate::app::{apply_motion, run_effects};
use crate::archive::{ArchiveInput, BulkRequest, PageRequest};
use crate::publish::PublishRequest;
use crate::read::{ExportOneRequest, ReadInput, RebuildRequest};
use crate::state::{
    AppState, EngineDone, EngineSession, Input, SessionPort, UiDelivery, loaded_config,
};
use crate::tasks::{MqttArchive, StoreSlot};
use anyhow::Context;
use chrono::{DateTime, Utc};
use common_capture::filters::CaptureFilters;
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::export::ExportOutcome;
use common_capture_store::paths::{DataPaths, plain_relative};
use common_capture_store::search::SearchPage;
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::{ConfigHome, Profile, ProfileName, Workspace};
use common_gui_capture::bridge::{self, SessionSink, UiPort, spawn_session};
use common_gui_capture::runtime::{
    ArchiveApp, ReadApp, ShellApp, apply_from_runtime, blocking_result, closed_within, gate,
    report_ready, spawn_bulk_export, spawn_export_one, spawn_list_flush, spawn_rebuild,
    spawn_search_archive, spawn_ticker,
};
use common_gui_capture::views::profiles::move_profile_focus;
use common_gui_rune::notices::{keep_toast_focus, return_toast_focus};
use common_utils::string_utils::SecretString;
use mqtt_core::config::{
    MqttConfig, PasswordSource, SensitiveValues, load_config, password_secret_name, save_config,
};
use mqtt_core::connection::{BrokerTarget, TargetInput};
use mqtt_core::models::MqttMessage;
use mqtt_core::publisher::PublishSummary;
use mqtt_core::session::{
    Session, SessionChannels, SessionConfig, SessionEvent, SessionSummary, ViewDelivery,
};
use mqtt_core::storage::archive::{ArchiveSink, MQTT_TOOL};
use publishing::{PublishWork, publish_to_broker, spawn_publish};
use rune::{AppHandle, Tx};
use std::future::Future;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tracing::{debug, warn};

/// A connection to open, for a session or a publish: the config, the typed password, and the data
/// folder whose secrets file holds a stored one. `Debug` shows no password.
#[derive(Debug)]
pub struct ConnectRequest {
    pub config: Arc<MqttConfig>,
    pub given: SensitiveValues,
    pub paths: DataPaths,
}

/// A request to save the open profile: the config, the typed password, the profile, and the data
/// folder whose secrets file receives the password.
#[derive(Debug)]
pub struct SaveRequest {
    pub config: MqttConfig,
    pub given: SensitiveValues,
    pub profile: Profile,
    pub paths: DataPaths,
}

/// A request to save a form as a new profile: the workspace, the checked name, and the config
/// and typed password to write there; `request` ties its answer to it.
#[derive(Debug)]
pub struct CreateRequest {
    pub request: u64,
    pub workspace: Workspace,
    pub name: ProfileName,
    pub config: MqttConfig,
    pub given: SensitiveValues,
    /// The data folder whose secrets file holds the stored password the form uses; the new
    /// profile gets a copy of it. `None` when the password is typed or there is none.
    pub stored_from: Option<DataPaths>,
}

/// The side effects the state machine asks for. Each runs in the background and reports back
/// as an [`Input`].
pub trait Services: Send {
    /// Opens the archive, resolves the broker, builds the sink, and starts the session; reports
    /// [`Input::SessionReady`].
    fn prepare_session(&self, attempt: u64, request: ConnectRequest);
    /// Asks `session` to stop. It only queues a command, so it never blocks.
    fn stop_session(&self, session: &EngineSession);
    /// Gives `session` new read rules, from the next message on. It only queues a command, so it
    /// never blocks.
    fn update_filters(&self, session: &EngineSession, filters: CaptureFilters);
    /// Matches the quick search against the rows; reports [`ReadInput::SearchRebuilt`].
    fn rebuild_search(&self, request: RebuildRequest);
    /// Writes one message to the picked file; reports the inspector's `ExportDone`.
    fn export_one(&self, request: ExportOneRequest);
    /// Reads one page of an archive search; reports [`ArchiveInput::PageLoaded`].
    fn search_archive(&self, request: PageRequest);
    /// Exports every match of a search; reports [`ArchiveInput::BulkProgress`] while it runs
    /// and [`ArchiveInput::BulkDone`] at the end.
    fn bulk_export(&self, request: BulkRequest);
    /// Publishes a run's messages; reports [`crate::publish::PublishInput::Progress`] while it
    /// runs and exactly one [`crate::publish::PublishInput::Finished`].
    fn publish(&self, request: PublishRequest);
    /// Saves the open profile's `config.json` and password; reports [`Input::ConfigSaved`].
    fn save_config(&self, request: SaveRequest);
    /// Points the archive slot at `paths` and releases the previous folder's archive.
    fn switch_data_folder(&self, paths: DataPaths);
    /// Lists `workspace`'s profiles; reports [`Input::ProfilesListed`] for `request`.
    fn list_profiles(&self, request: u64, workspace: Workspace);
    /// Reads what `home` gives the form; reports [`Input::ProfileLoaded`] for `request`.
    fn load_profile(&self, request: u64, home: ConfigHome);
    /// Saves the request's config and password into a new profile folder; reports
    /// [`Input::ProfileCreated`] for its request.
    fn create_profile(&self, request: CreateRequest);
    fn reopen_window(&self);
    /// Closes the archive, waiting a bounded time for it, then ends the app.
    fn quit(&self);
}

const NO_STORED_PASSWORD: &str =
    "No password is stored for this broker and user name; type it in the connection sheet";

/// Every opening of a data folder's secrets file goes through this gate, so two openings in
/// this process never collide on the file's lock. The guarded value is `()`, so a panic inside
/// one opening does not lock the next ones out.
static SECRETS_GATE: Mutex<()> = Mutex::new(());

/// Opens the secrets file of `paths` and hands it to `use_store`, holding the gate until the
/// file is closed again. Blocking: call it from a blocking task.
fn open_secrets<T>(
    paths: &DataPaths,
    use_store: impl FnOnce(&SecretsStore) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let gate = SECRETS_GATE.lock().unwrap_or_else(PoisonError::into_inner);
    let store = SecretsStore::open(paths, &MQTT_TOOL)?;
    let result = use_store(&store);
    drop(store);
    drop(gate);
    result
}

/// The production services.
pub struct ProdServices {
    handle: AppHandle<AppState>,
    rt: Handle,
    slot: Arc<StoreSlot>,
}

impl ProdServices {
    /// Builds the services and starts the once-a-second UI tick and the list's flush.
    pub fn new(handle: AppHandle<AppState>, rt: Handle, slot: Arc<StoreSlot>) -> Self {
        spawn_ticker(
            &rt,
            handle.clone(),
            Box::new(|_, _| ControlFlow::Continue(())),
        );
        spawn_list_flush(&rt, handle.clone());
        Self { handle, rt, slot }
    }

    /// Runs `answer` in the background and posts the input it gives.
    fn post(&self, answer: impl Future<Output = Input> + Send + 'static) {
        let handle = self.handle.clone();
        self.rt
            .spawn(async move { apply_from_runtime(&handle, answer.await) });
    }

    /// Prepares the session of `request` in the background, its run made by `build`, and reports
    /// [`Input::SessionReady`]; the session starts after that. The task always runs to its end:
    /// `StoreSlot::acquire_for_session` is not cancel-safe.
    pub(crate) fn prepare_over<R>(
        &self,
        attempt: u64,
        request: ConnectRequest,
        build: impl FnOnce(SessionConfig, ArchiveSink) -> (SessionChannels, R) + Send + 'static,
    ) where
        R: Future<Output = anyhow::Result<SessionSummary>> + Send + 'static,
    {
        let (handle, rt, slot) = (self.handle.clone(), self.rt.clone(), Arc::clone(&self.slot));
        self.rt.spawn(async move {
            let (start, started) = oneshot::channel();
            let result = session_parts(&request, &slot).await.map(|(config, sink)| {
                let (channels, run) = build(config, sink.clone());
                let port = Arc::new(AppPort(handle.clone()));
                start_session(&rt, attempt, started, channels, run, sink, port)
            });
            report_session(&handle, attempt, result, start);
        });
    }

    /// Runs `request` in the background, its messages published by `work`, and reports how it
    /// goes and how it ended.
    pub(crate) fn publish_over<F>(
        &self,
        request: PublishRequest,
        work: impl FnOnce(PublishWork) -> F,
    ) where
        F: Future<Output = anyhow::Result<PublishSummary>> + Send + 'static,
    {
        spawn_publish(&self.rt, self.handle.clone(), request, work);
    }
}

/// The answer to listing `workspace` for `request`: its profiles, or why it can't be listed.
pub(crate) async fn listed_profiles(request: u64, workspace: Workspace) -> Input {
    let result = workspace
        .list::<MqttConfig>()
        .await
        .map_err(|error| format!("{error:#}"));
    Input::ProfilesListed { request, result }
}

/// The answer to loading `home` for `request`. "No profile" reads no file: it gives the
/// defaults, also when the launch folder holds a `config.json` or is a profile's own folder.
async fn loaded_profile(request: u64, home: ConfigHome) -> Input {
    let result = match &home {
        ConfigHome::CurrentFolder(_) => Ok(ConfigLoad::Loaded(Box::new(MqttConfig::defaults()))),
        ConfigHome::Profile(profile) => {
            let result = load_config(profile)
                .await
                .map_err(|error| format!("{error:#}"));
            if let Err(text) = loaded_config(&result) {
                warn!(profile = ?profile.name(), error = ?text, "the profile could not be opened");
            }
            result
        }
    };
    Input::ProfileLoaded { request, result }
}

/// The answer to `request`: the open profile's `config.json` and password written, or why not.
pub async fn saved_config(request: SaveRequest) -> Input {
    let joined = tokio::task::spawn_blocking(move || {
        open_secrets(&request.paths, |secrets| {
            save_config(&request.profile, &request.config, secrets, &request.given)
        })
    })
    .await;
    let result = blocking_result(joined, "Saving the profile stopped unexpectedly")
        .map_err(|error| failed_save(&error));
    Input::ConfigSaved(result)
}

/// The answer to `request`: the new profile, its `config.json` and password written, or why it
/// was not saved.
pub async fn created_profile(request: CreateRequest) -> Input {
    let id = request.request;
    let result = create_profile(request)
        .await
        .map_err(|error| failed_save(&error));
    Input::ProfileCreated {
        request: id,
        result,
    }
}

/// Logs why a profile was not saved and returns the text for the window.
fn failed_save(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    warn!(error = ?text, "saving the profile failed");
    text
}

/// Reads the stored password from `stored_from` when one is named, makes the profile folder,
/// then saves the config into it with its password in the data folder it names. A data folder
/// that is not plain relative would sit outside the profile folder, so it is refused before
/// anything is written.
pub(crate) async fn create_profile(request: CreateRequest) -> anyhow::Result<Profile> {
    let CreateRequest {
        request: _,
        workspace,
        name,
        config,
        given,
        stored_from,
    } = request;
    let folder = config.storage.base_data_folder.trim().to_owned();
    if !plain_relative(&folder) {
        anyhow::bail!(
            "A new profile keeps its data folder inside the profile folder, and '{folder}' is not \
             a plain relative folder"
        );
    }
    let given = match stored_from {
        Some(source) => copied_password(source, &config).await?,
        None => given,
    };
    let profile = workspace.new_profile(&name).await?;
    let paths = ConfigHome::Profile(profile.clone()).data_paths(&folder);
    let saved = profile.clone();
    let joined = tokio::task::spawn_blocking(move || {
        open_secrets(&paths, |secrets| {
            save_config(&saved, &config, secrets, &given)
        })
    })
    .await;
    blocking_result(joined, "Saving the profile stopped unexpectedly")?;
    Ok(profile)
}

/// The password stored in `source`'s secrets file for the broker and user name of `config`.
async fn copied_password(
    source: DataPaths,
    config: &MqttConfig,
) -> anyhow::Result<SensitiveValues> {
    let config = config.clone();
    let joined = tokio::task::spawn_blocking(move || {
        with_stored_password(&source, &config, |_, password| {
            Ok(SensitiveValues {
                password: Some((password, PasswordSource::Typed)),
            })
        })
    })
    .await;
    blocking_result(joined, "Copying the stored password stopped unexpectedly")
}

/// What `use_password` gives for the password stored for the broker and user name of `config`,
/// read from the secrets file of `paths`. A missing file is refused rather than opened, since
/// opening it would create one there. Blocking: call it from a blocking task.
fn with_stored_password<T>(
    paths: &DataPaths,
    config: &MqttConfig,
    use_password: impl FnOnce(&SecretsStore, SecretString) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    if !paths.secrets_db(&MQTT_TOOL).exists() {
        anyhow::bail!(NO_STORED_PASSWORD);
    }
    let username = config.target.auth.username.as_deref().unwrap_or_default();
    let name = password_secret_name(&config.target, username);
    open_secrets(paths, |secrets| {
        let password = secrets.get(&name)?.context(NO_STORED_PASSWORD)?;
        use_password(secrets, password)
    })
}

impl Services for ProdServices {
    fn prepare_session(&self, attempt: u64, request: ConnectRequest) {
        self.prepare_over(attempt, request, Session::build);
    }

    fn stop_session(&self, session: &EngineSession) {
        session.stop();
    }

    fn update_filters(&self, session: &EngineSession, filters: CaptureFilters) {
        session.update_filters(filters);
    }

    fn rebuild_search(&self, request: RebuildRequest) {
        spawn_rebuild(&self.rt, self.handle.clone(), request, |rebuilt| {
            Input::Read(ReadInput::SearchRebuilt(rebuilt))
        });
    }

    fn export_one(&self, request: ExportOneRequest) {
        spawn_export_one(
            &self.rt,
            self.handle.clone(),
            Arc::clone(&self.slot),
            request,
            Input::inspector,
        );
    }

    fn search_archive(&self, request: PageRequest) {
        spawn_search_archive(
            &self.rt,
            self.handle.clone(),
            Arc::clone(&self.slot),
            request,
        );
    }

    fn bulk_export(&self, request: BulkRequest) {
        spawn_bulk_export(
            &self.rt,
            self.handle.clone(),
            Arc::clone(&self.slot),
            request,
        );
    }

    fn publish(&self, request: PublishRequest) {
        self.publish_over(request, publish_to_broker);
    }

    fn save_config(&self, request: SaveRequest) {
        self.post(saved_config(request));
    }

    fn switch_data_folder(&self, paths: DataPaths) {
        self.slot.set_folder(paths);
        let slot = Arc::clone(&self.slot);
        self.rt.spawn(async move { slot.release_stale().await });
    }

    fn list_profiles(&self, request: u64, workspace: Workspace) {
        self.post(listed_profiles(request, workspace));
    }

    fn load_profile(&self, request: u64, home: ConfigHome) {
        self.post(loaded_profile(request, home));
    }

    fn create_profile(&self, request: CreateRequest) {
        self.post(created_profile(request));
    }

    fn reopen_window(&self) {
        self.handle.open();
    }

    fn quit(&self) {
        let (handle, slot) = (self.handle.clone(), Arc::clone(&self.slot));
        self.rt.spawn(async move {
            // The close runs in its own task, so it goes on to its end after the wait gives up.
            let closing = tokio::spawn({
                let slot = Arc::clone(&slot);
                async move { slot.close_for_quit().await }
            });
            closed_within(closing, ARCHIVE_CLOSE_BOUND, &slot.current()).await;
            handle.quit();
        });
    }
}

/// How long a quit waits for the archive to close. Every stored batch is already committed, so
/// a close that does not finish in this time loses nothing.
const ARCHIVE_CLOSE_BOUND: Duration = Duration::from_secs(5);

/// Logs a prepare that failed, posts how it ended, and then lets the session start.
fn report_session(
    handle: &AppHandle<AppState>,
    attempt: u64,
    result: anyhow::Result<EngineSession>,
    start: oneshot::Sender<()>,
) {
    let result = result.map_err(|error| {
        let text = format!("{error:#}");
        warn!(attempt, error = ?text, "the session could not start");
        text
    });
    report_ready(
        handle,
        attempt,
        Input::SessionReady { attempt, result },
        start,
    );
}

impl ShellApp for AppState {
    type Input = Input;

    /// Focus on a toast control the input folded away or removed moves to the front card, and
    /// focus the Save as profile row asked for moves there.
    fn apply_input(&mut self, tx: &mut Tx, input: Input) -> bool {
        let opener = self.notices().toast_hold();
        let outcome = self.apply(input);
        apply_motion(&outcome, tx);
        run_effects(self, outcome.effects);
        return_toast_focus(self, tx, opener);
        keep_toast_focus(self, tx);
        move_profile_focus(self, tx);
        outcome.changed
    }

    fn tick_input(now: DateTime<Utc>) -> Input {
        Input::Tick(now)
    }
}

impl ReadApp for AppState {
    fn list_flush_input() -> Input {
        Input::Read(ReadInput::ListFlush)
    }
}

impl ArchiveApp<MqttMessage> for AppState {
    fn page_loaded(
        generation: u64,
        elapsed_ms: u128,
        result: Result<SearchPage<MqttMessage>, String>,
    ) -> Input {
        Input::Archive(ArchiveInput::PageLoaded {
            generation,
            elapsed_ms,
            result,
        })
    }

    fn bulk_progress(export: u64, counts: ExportOutcome) -> Input {
        Input::Archive(ArchiveInput::BulkProgress { export, counts })
    }

    fn bulk_done(export: u64, elapsed_ms: u128, result: Result<ExportOutcome, String>) -> Input {
        Input::Archive(ArchiveInput::BulkDone {
            export,
            elapsed_ms,
            result,
        })
    }
}

/// Delivers a session's output to the app through its handle.
struct AppPort(AppHandle<AppState>);

impl UiPort<SessionEvent, SessionSummary> for AppPort {
    fn deliver(&self, delivery: UiDelivery, ack: oneshot::Sender<()>) {
        self.0.update_if(move |state, tx| {
            let outcome = state.apply(Input::Delivery(delivery));
            if ack.send(()).is_err() {
                debug!("the forwarder ended before its delivery was applied");
            }
            apply_motion(&outcome, tx);
            run_effects(state, outcome.effects);
            outcome.changed
        });
    }

    fn done(&self, done: EngineDone) {
        log_done(&done);
        apply_from_runtime(&self.0, Input::SessionDone(done));
    }
}

/// Logs the failures of a finished session that its own run did not log: a run that ended
/// without a summary, and message files the at-end pass could not write.
pub fn log_done(done: &EngineDone) {
    let session = done.session;
    if let Err(text) = &done.engine {
        warn!(session, error = ?text, "the session ended without a summary");
    }
    match &done.finish {
        Ok(outcome) if outcome.failed > 0 => {
            warn!(
                session,
                failed = outcome.failed,
                "some message files could not be written"
            );
        }
        Ok(_) => {}
        Err(text) => warn!(session, error = ?text, "the at-end message files were not written"),
    }
}

/// Opens the archive, resolves the broker, and builds the sink `request`'s session stores
/// through.
///
/// # Errors
/// Fails when the archive cannot be opened, when a stored password is missing or cannot be
/// read, and when the broker settings do not resolve.
pub async fn session_parts(
    request: &ConnectRequest,
    slot: &StoreSlot,
) -> anyhow::Result<(SessionConfig, ArchiveSink)> {
    let MqttArchive(archive) = slot.acquire_for_session(&request.paths).await?;
    let target = BrokerTarget::resolve(target_input(request).await?).await?;
    let config = request.config.session_config(target, ViewDelivery::Lossy)?;
    let sink = ArchiveSink::new(
        archive,
        request.config.disk_write_config(&request.paths),
        request.config.read.filters.clone(),
    );
    Ok((config, sink))
}

/// What resolves into the broker of `request`. The secrets file is opened only when the config
/// marks a password as stored and none was typed, and released right after.
async fn target_input(request: &ConnectRequest) -> anyhow::Result<TargetInput> {
    let config = Arc::clone(&request.config);
    if !config.needs_stored_secret(&request.given) {
        return config.target_input(None, &request.given, None, None);
    }
    let (given, paths) = (request.given.clone(), request.paths.clone());
    let joined = tokio::task::spawn_blocking(move || {
        with_stored_password(&paths, &config, |secrets, _| {
            config.target_input(None, &given, Some(secrets), None)
        })
    })
    .await;
    blocking_result(joined, "Reading the stored password stopped unexpectedly")
}

/// Starts `run`, a session that stores through `sink`, once `start` resolves; its output goes to
/// `port`.
pub fn start_session(
    rt: &Handle,
    attempt: u64,
    start: oneshot::Receiver<()>,
    channels: SessionChannels,
    run: impl Future<Output = anyhow::Result<SessionSummary>> + Send + 'static,
    sink: ArchiveSink,
    port: Arc<SessionPort>,
) -> EngineSession {
    let SessionChannels {
        commands,
        events,
        stats,
    } = channels;
    let filters = sink.clone();
    spawn_session(
        rt,
        attempt,
        gate(start),
        bridge::SessionChannels {
            commands,
            events,
            stats,
        },
        run,
        SessionSink {
            set_filters: Arc::new(move |new| filters.set_filters(new)),
            finish: async move { sink.finish(|_| {}).await },
        },
        port,
    )
}

#[cfg(test)]
mod tests;
