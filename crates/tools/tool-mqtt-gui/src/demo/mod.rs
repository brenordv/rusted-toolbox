//! Demo mode: the real window over a made-up broker and a temporary folder, for manual and
//! agent-driven testing without a broker. Built only with the `demo` feature; the shipped
//! `mqtt-gui` never contains it.

pub mod broker;
pub mod profiles;
mod seed;

pub use seed::seed_archive;

use crate::app::dispatch;
use crate::archive::{ArchiveInput, BulkRequest, PageRequest};
use crate::publish::{PublishInput, PublishRequest};
use crate::read::{ExportOneRequest, RebuildRequest};
use crate::services::publishing::PublishWork;
use crate::services::{
    ConnectRequest, CreateRequest, ProdServices, SaveRequest, Services, listed_profiles,
};
use crate::state::{AppState, Effect, EngineDone, EngineSession, Input, Section, SheetPurpose};
use crate::tasks::StoreSlot;
use crate::views::details;
use broker::{DemoBroker, Outage, Pace};
use chrono::Utc;
use common_capture::filters::CaptureFilters;
use common_capture::stats::StatsTracker;
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::workspace::{ConfigHome, Workspace};
use common_cli::app_logger::FileLogging;
use common_gui_capture::compose::PacingChoice;
use mqtt_core::config::MqttConfig;
use mqtt_core::publisher::publish_with;
use mqtt_core::session::{Session, SessionEnd, SessionSummary};
use rune::AppHandle;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tokio::runtime::Handle;
use tracing::debug;

/// The environment variable naming the scenario (argv belongs to Rune's agent flags).
pub const SCENARIO_VARIABLE: &str = "MQTT_GUI_DEMO";
/// How long the error of `error-details` is, in characters.
const LONG_ERROR_CHARS: usize = 2_000;
/// The topic filter `seeded-export` searches with.
const SEARCHED_TOPICS: &str = "home/+/temperature";
/// Bulk exports go here inside the demo's data folder, whatever folder was picked.
const DEMO_EXPORTS: &str = "exports";
/// A reading whose number, value, and time are fresh in every message.
const SENSOR_TEMPLATE: &str = "{\n  \"reading\": {{sequence}},\n  \"celsius\": \
                               {{random.integer min=18 max=26}},\n  \"at\": \"{{utc-now}}\"\n}";

/// What the demo shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// Not connected; Connect reaches a broker that sends about 8 messages a second.
    Live,
    /// [`Scenario::Live`] over a broker that drops the connection once.
    Flaky,
    /// A connect that failed with a 2,000-character error, its details open.
    ErrorDetails,
    /// The sheet open over a workspace of two profiles that load and one that can't.
    Profiles,
    /// [`Scenario::Live`] over a broker that sends 2,000 messages a second for 5 seconds.
    Burst,
    /// Connected over a full list, with the message of a 300-character topic in the inspector.
    SeededRead,
    /// Connected over 600 topics, with one topic filter the broker refused.
    SeededTopics,
    /// The Export section over an archive of 6,000 messages from 40 topics, searched for the
    /// temperatures of every room.
    SeededExport,
    /// The Publish section publishing 10 messages one a second.
    PublishPaced,
    /// The Publish section with Template on: a sensor template, idle, with its sample.
    PublishTemplate,
}

impl Scenario {
    const NAMES: [(&'static str, Scenario); 10] = [
        ("live", Self::Live),
        ("flaky", Self::Flaky),
        ("error-details", Self::ErrorDetails),
        ("profiles", Self::Profiles),
        ("burst", Self::Burst),
        ("seeded-read", Self::SeededRead),
        ("seeded-topics", Self::SeededTopics),
        ("seeded-export", Self::SeededExport),
        ("publish-paced", Self::PublishPaced),
        ("publish-template", Self::PublishTemplate),
    ];

    /// The scenario named `name`.
    ///
    /// # Errors
    /// An unknown name returns the list of valid ones.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, scenario)| *scenario)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::NAMES.iter().map(|(known, _)| *known).collect();
                format!(
                    "Unknown {SCENARIO_VARIABLE} scenario '{name}'. Valid scenarios: {}",
                    names.join(", ")
                )
            })
    }

    /// The scenario in [`SCENARIO_VARIABLE`], `live` when unset.
    ///
    /// # Errors
    /// An unknown or non-UTF-8 value returns the list of valid names.
    pub fn from_env() -> Result<Self, String> {
        match std::env::var(SCENARIO_VARIABLE) {
            Ok(name) => Self::parse(&name),
            Err(std::env::VarError::NotPresent) => Ok(Self::Live),
            Err(std::env::VarError::NotUnicode(_)) => Self::parse("<not UTF-8>"),
        }
    }

    /// Whether the demo's profiles are written before the window opens.
    pub fn seeds_profiles(self) -> bool {
        match self {
            Self::Profiles => true,
            Self::Live
            | Self::Flaky
            | Self::ErrorDetails
            | Self::Burst
            | Self::SeededRead
            | Self::SeededTopics
            | Self::SeededExport
            | Self::PublishPaced
            | Self::PublishTemplate => false,
        }
    }

    /// Whether the demo's archive is filled before the window opens.
    pub fn seeds_archive(self) -> bool {
        match self {
            Self::SeededExport => true,
            Self::Live
            | Self::Flaky
            | Self::ErrorDetails
            | Self::Profiles
            | Self::Burst
            | Self::SeededRead
            | Self::SeededTopics
            | Self::PublishPaced
            | Self::PublishTemplate => false,
        }
    }

    /// Whether the broker of a session or a publish drops its connection.
    fn outage(self) -> Outage {
        match self {
            Self::Flaky => Outage::Once,
            Self::Live
            | Self::ErrorDetails
            | Self::Profiles
            | Self::Burst
            | Self::SeededRead
            | Self::SeededTopics
            | Self::SeededExport
            | Self::PublishPaced
            | Self::PublishTemplate => Outage::Never,
        }
    }

    /// How fast the broker of a session sends.
    fn pace(self) -> Pace {
        match self {
            Self::Burst => Pace::Burst,
            Self::Live
            | Self::Flaky
            | Self::ErrorDetails
            | Self::Profiles
            | Self::SeededRead
            | Self::SeededTopics
            | Self::SeededExport
            | Self::PublishPaced
            | Self::PublishTemplate => Pace::Steady,
        }
    }
}

/// The demo's data folder inside its temporary root.
pub fn data_paths(root: &Path) -> DataPaths {
    DataPaths::new(root.join("data"))
}

/// The first state of `scenario`, reached by feeding inputs through `apply`, so it is a real
/// state rather than a hand-assembled one.
pub fn initial_state(
    scenario: Scenario,
    root: &Path,
    services: Box<dyn Services>,
    rt: &Handle,
) -> AppState {
    let mut state = AppState::new(Some(services), FileLogging::Off);
    state.set_launch(root.to_path_buf(), Ok(profiles::workspace(root)));
    match scenario {
        Scenario::Live | Scenario::Flaky | Scenario::Burst => {}
        Scenario::ErrorDetails => fail_to_connect(&mut state, rt),
        Scenario::Profiles => open_listed(&mut state, rt),
        Scenario::SeededRead => seed::read(&mut state, rt),
        Scenario::SeededTopics => seed::topics(&mut state, rt),
        Scenario::SeededExport => {
            state.section = Section::Export;
            state.topic_search.replace_text(SEARCHED_TOPICS);
            dispatch(&mut state, Input::Archive(ArchiveInput::SearchPressed));
        }
        Scenario::PublishPaced => {
            compose_reading(&mut state, "10");
            state.publish.composer.common.pacing = PacingChoice::Paced;
            dispatch(&mut state, Input::Publish(PublishInput::PublishPressed));
        }
        Scenario::PublishTemplate => {
            compose_reading(&mut state, "100");
            let composer = &mut state.publish.composer.common;
            composer.body.replace_text(SENSOR_TEMPLATE);
            composer.set_template(true);
        }
    }
    state
}

/// The Publish section with a sensor's reading as the body, to publish `count` times.
fn compose_reading(state: &mut AppState, count: &str) {
    state.section = Section::Publish;
    let composer = &mut state.publish.composer;
    composer.topic.replace_text("home/office/temperature");
    composer
        .common
        .body
        .replace_text("{\n  \"sensor\": \"office-1\",\n  \"celsius\": 21.4\n}");
    composer.common.count.replace_text(count);
}

/// A session that ended before any CONNACK with a long error, and its details open. The connect
/// reaches no services: its answers are given here.
fn fail_to_connect(state: &mut AppState, rt: &Handle) {
    for effect in state.apply(Input::ConnectPressed).effects {
        if let Effect::PrepareSession { attempt, .. } = effect {
            let result = Ok(EngineSession::idle(attempt, rt));
            state.apply(Input::SessionReady { attempt, result });
            state.apply(Input::SessionDone(EngineDone {
                session: attempt,
                engine: Ok(SessionSummary {
                    stats: StatsTracker::new(Utc::now()).snapshot(),
                    end: SessionEnd::Failed(long_error()),
                    connections: 0,
                    drops: 0,
                    last_error: None,
                }),
                finish: Ok(ExportOutcome::default()),
            }));
        }
    }
    details::open_error(state);
}

/// A connect error of [`LONG_ERROR_CHARS`] characters, worded as the session words a TLS one.
fn long_error() -> String {
    let certificate = "certificate 'CN=broker.demo.example' was issued by 'CN=Demo Test CA', which \
                       this computer does not trust; ";
    "TLS failed: "
        .chars()
        .chain(certificate.chars().cycle())
        .take(LONG_ERROR_CHARS)
        .collect()
}

/// Opens the sheet and answers its listing on the spot, so the first frame shows the picker.
fn open_listed(state: &mut AppState, rt: &Handle) {
    for effect in state.apply(Input::OpenSheet(SheetPurpose::Connect)).effects {
        if let Effect::ListProfiles { request, workspace } = effect {
            state.apply(rt.block_on(listed_profiles(request, workspace)));
        }
    }
}

/// The app's own services, kept under the demo's temporary root and off the network: a session
/// talks to the made-up broker.
pub struct DemoServices {
    app: ProdServices,
    root: PathBuf,
    scenario: Scenario,
}

impl DemoServices {
    /// Builds the services and starts the once-a-second UI tick and the list's flush.
    pub fn new(
        handle: AppHandle<AppState>,
        rt: Handle,
        slot: Arc<StoreSlot>,
        root: PathBuf,
        scenario: Scenario,
    ) -> Self {
        Self {
            app: ProdServices::new(handle, rt, slot),
            root,
            scenario,
        }
    }
}

impl Services for DemoServices {
    fn prepare_session(&self, attempt: u64, request: ConnectRequest) {
        let broker = DemoBroker::new(self.scenario.outage()).at_pace(self.scenario.pace());
        self.app.prepare_over(
            attempt,
            confined_connect(&self.root, request),
            move |config, sink| Session::build_with(config, sink, broker),
        );
    }

    fn stop_session(&self, session: &EngineSession) {
        self.app.stop_session(session);
    }

    fn update_filters(&self, session: &EngineSession, filters: CaptureFilters) {
        self.app.update_filters(session, filters);
    }

    fn rebuild_search(&self, request: RebuildRequest) {
        self.app.rebuild_search(request);
    }

    /// Reads the demo's own archive; the file is the one the user picked in the save dialog.
    fn export_one(&self, request: ExportOneRequest) {
        self.app.export_one(ExportOneRequest {
            paths: confined(&self.root, request.paths),
            ..request
        });
    }

    fn search_archive(&self, request: PageRequest) {
        self.app.search_archive(PageRequest {
            paths: confined(&self.root, request.paths),
            ..request
        });
    }

    fn bulk_export(&self, request: BulkRequest) {
        self.app.bulk_export(confined_bulk(&self.root, request));
    }

    /// Publishes to the made-up broker, which confirms every message.
    fn publish(&self, request: PublishRequest) {
        let broker = DemoBroker::new(self.scenario.outage());
        self.app.publish_over(request, |work| async move {
            let PublishWork {
                plan,
                cancel,
                latest,
                ..
            } = work;
            Ok(publish_with(broker, &plan, &cancel, |progress| latest.set(progress)).await)
        });
    }

    fn save_config(&self, request: SaveRequest) {
        self.app.save_config(SaveRequest {
            paths: confined(&self.root, request.paths),
            ..request
        });
    }

    fn switch_data_folder(&self, paths: DataPaths) {
        self.app.switch_data_folder(confined(&self.root, paths));
    }

    fn list_profiles(&self, request: u64, workspace: Workspace) {
        self.app.list_profiles(request, workspace);
    }

    fn load_profile(&self, request: u64, home: ConfigHome) {
        self.app.load_profile(request, home);
    }

    fn create_profile(&self, request: CreateRequest) {
        let stored_from = request.stored_from.map(|paths| confined(&self.root, paths));
        self.app.create_profile(CreateRequest {
            stored_from,
            ..request
        });
    }

    fn reopen_window(&self) {
        self.app.reopen_window();
    }

    fn quit(&self) {
        self.app.quit();
    }
}

/// `paths` when they lie under `root`, else the demo's own data folder.
fn confined(root: &Path, paths: DataPaths) -> DataPaths {
    let climbs = paths
        .base()
        .components()
        .any(|part| part == Component::ParentDir);
    if paths.base().starts_with(root) && !climbs {
        return paths;
    }
    debug!("the demo keeps its data in its own folder");
    data_paths(root)
}

/// `request` reading the demo's archive and writing into [`DEMO_EXPORTS`]: a picked folder could
/// be anywhere.
fn confined_bulk(root: &Path, request: BulkRequest) -> BulkRequest {
    let paths = confined(root, request.paths);
    let options = ExportOptions {
        export_folder: paths.export_dir(DEMO_EXPORTS),
        ..request.options
    };
    BulkRequest {
        paths,
        options,
        ..request
    }
}

/// `request` with its data under `root` and its message files in the default folder there: a
/// typed folder could name a place outside `root`.
fn confined_connect(root: &Path, request: ConnectRequest) -> ConnectRequest {
    let mut config = Arc::unwrap_or_clone(request.config);
    let defaults = MqttConfig::defaults();
    config.storage.disk_write.received_msg_path = defaults.storage.disk_write.received_msg_path;
    ConnectRequest {
        config: Arc::new(config),
        given: request.given,
        paths: confined(root, request.paths),
    }
}

#[cfg(test)]
mod tests;
