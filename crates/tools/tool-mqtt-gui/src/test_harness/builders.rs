//! App states and engine output the state tests, the journeys, and the sweeps start from. Every
//! view event is built with a permit that holds nothing, since no session runs.

use super::services::{CallLog, RecordingServices};
use crate::archive::ArchiveInput;
use crate::publish::{PublishInput, PublishRequest};
use crate::read::RebuildRequest;
use crate::state::{AppState, ConnectionState, Effect, EngineDone, Input, UiDelivery};
use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use common_capture::filters::{CaptureFilters, TextFilter};
use common_capture::stats::{SourceStats, StatsSnapshot, StatsTracker};
use common_capture_store::config_file::{ConfigLoad, StoredSecret};
use common_capture_store::export::ExportOutcome;
use common_capture_store::search::{SearchCursor, SearchPage};
use common_capture_store::workspace::{
    ConfigHome, Profile, ProfileEntry, ProfileName, ProfileState, Workspace,
};
use common_cli::app_logger::FileLogging;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::search::Rebuilt;
use mqtt_core::config::{AuthConfig, MqttConfig, TargetConfig, TlsConfig};
use mqtt_core::connection::{Qos, TopicFilter};
use mqtt_core::link::IncomingPublish;
use mqtt_core::models::{MqttMessage, ReceivedMessage};
use mqtt_core::publisher::{PublishEnd, PublishProgress, PublishSummary};
use mqtt_core::session::{SessionCommand, SessionEnd, SessionEvent, SessionSummary, ViewPermit};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

/// A profile that loads, with a user name and a stored password.
pub const HOME_BROKER: &str = "home-broker";
/// The host [`HOME_BROKER`] connects to.
pub const HOME_HOST: &str = "broker.example";
/// The user name of [`HOME_BROKER`].
pub const HOME_USER: &str = "reader";
/// A profile that loads, over TLS with no user name.
pub const FACTORY_FLOOR: &str = "factory-floor";
/// A profile folder whose `config.json` can't load.
pub const OLD_GARAGE: &str = "old-garage";

/// A first-launch state: disconnected, no services, no workspace.
pub fn state() -> AppState {
    AppState::new(None, FileLogging::Off)
}

/// Gives `state` recording services and returns their log.
pub fn record(state: &mut AppState) -> CallLog {
    let log = CallLog::default();
    state.services = Some(Box::new(RecordingServices::new(log.clone())));
    log
}

/// The fixed time the built deliveries carry.
///
/// # Panics
/// Never: the date is valid.
pub fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 5, 4, 10, 0, 0)
        .single()
        .unwrap_or_else(|| panic!("a valid date"))
}

/// `events` from `session`, delivered at [`at`].
pub fn delivery(session: u64, events: Vec<SessionEvent>) -> Input {
    delivery_with(session, events, None)
}

/// `events` and `stats` from `session`, delivered at [`at`].
pub fn delivery_with(
    session: u64,
    events: Vec<SessionEvent>,
    stats: Option<StatsSnapshot>,
) -> Input {
    Input::Delivery(UiDelivery {
        session,
        at: at(),
        events,
        stats,
    })
}

/// The broker accepted the session after `attempts` failed ones.
pub fn broker_up(reconnect: bool, attempts: u32) -> SessionEvent {
    SessionEvent::Connected {
        reconnect,
        attempts,
    }
}

/// The broker is not reachable, with `error`; the session tries again in a second.
pub fn broker_lost(error: &str) -> SessionEvent {
    SessionEvent::ConnectionLost {
        error: error.to_owned(),
        retry_in: Duration::from_secs(1),
        ever_connected: true,
    }
}

/// The broker's answer to the topic filters: `granted` granted and `refused` refused.
///
/// # Panics
/// Never: the built filters are valid.
pub fn answered(granted: usize, refused: usize) -> SessionEvent {
    let filter = |name: String| {
        TopicFilter::parse(&name).unwrap_or_else(|error| panic!("a test filter: {error:#}"))
    };
    SessionEvent::Subscribed {
        granted: (0..granted)
            .map(|n| (filter(format!("granted/{n}")), Qos::AtMostOnce))
            .collect(),
        refused: (0..refused)
            .map(|n| filter(format!("refused/{n}")))
            .collect(),
    }
}

/// What the broker sends for `payload` on `topic`: QoS 0, neither retained nor sent again.
pub fn publish(topic: &str, payload: &[u8]) -> IncomingPublish {
    IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: payload.to_vec(),
    }
}

/// `publish`, received at [`at`] and archived under `sequence`.
pub fn received(publish: IncomingPublish, sequence: i64) -> SessionEvent {
    SessionEvent::Message {
        message: Box::new(ReceivedMessage::from_publish(publish, at()).with_sequence(sequence)),
        permit: ViewPermit::none(),
    }
}

/// A received message on `topic`.
pub fn message(topic: &str, sequence: i64) -> SessionEvent {
    received(publish(topic, b"21.4"), sequence)
}

/// The answer the services give to a quick search's `request`.
pub fn rebuilt(request: &RebuildRequest) -> Rebuilt {
    Rebuilt {
        generation: request.current,
        matcher: request.matcher.clone(),
        result: request
            .scan()
            .ok_or_else(|| "the search moved on".to_owned()),
        upto: request.upto,
        follow_up: request.follow_up,
        scanned: request.rows.len(),
        elapsed_ms: 0,
    }
}

/// The rules that pass the messages containing any of `keywords`.
pub fn containing(keywords: &[&str]) -> CaptureFilters {
    let keywords = keywords.iter().map(|word| (*word).to_owned()).collect();
    CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(keywords)),
    }
}

/// The statistics of a session whose topics sent `counts`, all stored.
pub fn stats_of(counts: impl IntoIterator<Item = (String, u64)>) -> StatsSnapshot {
    let per_source: BTreeMap<String, SourceStats> = counts
        .into_iter()
        .map(|(topic, received)| {
            let source = SourceStats {
                received,
                ..SourceStats::default()
            };
            (topic, source)
        })
        .collect();
    let received = per_source.values().map(|source| source.received).sum();
    StatsSnapshot {
        received,
        stored: received,
        per_source,
        started_at: at(),
        ..StatsSnapshot::default()
    }
}

/// A session's summary: it ended with `end` after `connections` accepted connects.
pub fn summary(end: SessionEnd, connections: u32) -> SessionSummary {
    SessionSummary {
        stats: StatsTracker::new(at()).snapshot(),
        end,
        connections,
        drops: 0,
        last_error: None,
    }
}

/// The end of `session` with `end`, its at-end pass clean.
pub fn done(session: u64, end: SessionEnd, connections: u32) -> Input {
    Input::SessionDone(EngineDone {
        session,
        engine: Ok(summary(end, connections)),
        finish: Ok(ExportOutcome::default()),
    })
}

/// The clean end of `session`.
pub fn stopped(session: u64) -> Input {
    done(session, SessionEnd::Stopped, 1)
}

/// `s` after Connect was pressed: preparing. Returns the attempt.
///
/// # Panics
/// When the form has issues, so that Connect starts nothing.
pub fn prepare(s: &mut AppState) -> u64 {
    s.apply(Input::ConnectPressed);
    match &s.connection {
        ConnectionState::Connecting { attempt, .. } => *attempt,
        other => panic!("Connect did not prepare a session: {other:?}"),
    }
}

/// `s` with a started session that waits for the broker. Returns the session's id and the
/// commands the app sends it.
pub fn connect(
    s: &mut AppState,
    rt: &tokio::runtime::Runtime,
) -> (u64, mpsc::Receiver<SessionCommand>) {
    let attempt = prepare(s);
    let (session, commands) = detached_session(attempt, rt.handle());
    s.apply(Input::SessionReady {
        attempt,
        result: Ok(session),
    });
    (attempt, commands)
}

/// Writes `topic` and `body` into the Publish section's fields.
pub fn compose(s: &mut AppState, topic: &str, body: &str) {
    s.publish.composer.topic.replace_text(topic);
    s.publish.composer.common.body.replace_text(body);
}

/// `s` after Publish was pressed: a run prepares. Returns what the services were asked for.
///
/// # Panics
/// When the press starts no run.
pub fn start_publish(s: &mut AppState) -> PublishRequest {
    let mut out = s.apply(Input::Publish(PublishInput::PublishPressed));
    match out.effects.pop() {
        Some(Effect::Publish(request)) => request,
        other => panic!("Publish started no run: {other:?}"),
    }
}

/// A publish run that has `sent` messages with the broker and `confirmed` of them confirmed.
pub fn publish_progress(sent: u64, confirmed: u64) -> PublishProgress {
    PublishProgress {
        queued: sent,
        sent,
        confirmed,
        elapsed: Duration::ZERO,
        stalled: false,
    }
}

/// How a run ended that sent `sent` messages, `confirmed` of them confirmed.
pub fn publish_summary(sent: u64, confirmed: u64, end: PublishEnd) -> PublishSummary {
    PublishSummary {
        sent,
        confirmed,
        elapsed: Duration::from_secs(1),
        end,
    }
}

/// Run `run` stands at `progress` at [`at`].
pub fn publish_at(run: u64, progress: PublishProgress) -> Input {
    Input::Publish(PublishInput::Progress {
        run,
        progress,
        at: at(),
    })
}

/// Run `run` ended with `end` after `sent` messages, all confirmed.
pub fn publish_ended(run: u64, sent: u64, end: PublishEnd) -> Input {
    Input::Publish(PublishInput::Finished {
        run,
        summary: publish_summary(sent, sent, end),
    })
}

/// An archived message on `topic`, received `sequence` seconds after [`at`].
pub fn archived(topic: &str, sequence: i64) -> MqttMessage {
    let received_at = at() + TimeDelta::seconds(sequence);
    ReceivedMessage::from_publish(publish(topic, b"21.4"), received_at).with_sequence(sequence)
}

/// The answer to search `generation`: `items`, then `next`.
pub fn page_loaded(generation: u64, items: Vec<MqttMessage>, next: Option<SearchCursor>) -> Input {
    Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 1,
        result: Ok(SearchPage {
            items,
            next,
            scanned: 0,
        }),
    })
}

/// The name of a profile.
///
/// # Panics
/// When `name` is not a valid profile name.
pub fn profile_name(name: &str) -> ProfileName {
    ProfileName::parse(name).unwrap_or_else(|error| panic!("{error:#}"))
}

/// A launch folder that nothing creates or writes. The view can show it, so it is a relative
/// path that reads the same on every machine.
pub fn launch_folder() -> PathBuf {
    PathBuf::from("mqtt-gui-test-launch")
}

/// A workspace that nothing creates, so listing it finds no profiles. The view shows its
/// profile folders, so its root is a relative path that reads the same on every machine.
pub fn test_workspace() -> Workspace {
    Workspace::at(PathBuf::from("mqtt-gui-test-workspace"))
}

/// `s` launched in [`launch_folder`] over [`test_workspace`].
pub fn with_profiles(mut s: AppState) -> AppState {
    s.set_launch(launch_folder(), Ok(test_workspace()));
    s
}

/// The profile folder `name` of [`test_workspace`].
///
/// # Panics
/// When `name` is not a valid profile name, or the lookup fails.
pub fn profile(name: &str) -> Profile {
    let name = profile_name(name);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|error| panic!("a test tokio runtime: {error}"))
        .block_on(test_workspace().profile(&name))
        .unwrap_or_else(|error| panic!("{error:#}"))
}

/// The home of profile `name`.
pub fn profile_home(name: &str) -> ConfigHome {
    ConfigHome::Profile(profile(name))
}

/// [`HOME_BROKER`]'s config: a stored password for [`HOME_USER`], two topic filters, QoS 1.
pub fn home_config() -> MqttConfig {
    let mut config = MqttConfig::new(TargetConfig {
        host: HOME_HOST.to_owned(),
        port: None,
        tls: TlsConfig::Off,
        auth: AuthConfig {
            username: Some(HOME_USER.to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
    });
    config.read.topics = vec!["home/#".to_owned(), "garage/+/state".to_owned()];
    config.read.qos = 1;
    config
}

/// [`FACTORY_FLOOR`]'s config: TLS with the system's certificates, no user name.
pub fn factory_config() -> MqttConfig {
    MqttConfig::new(TargetConfig {
        host: "factory.example".to_owned(),
        port: None,
        tls: TlsConfig::SystemRoots,
        auth: AuthConfig {
            username: None,
            stored: None,
        },
    })
}

/// `s` after a pick of `home` whose load gave `config`.
///
/// # Panics
/// When the pick starts no load.
pub fn load(s: &mut AppState, home: ConfigHome, config: MqttConfig) {
    let out = s.apply(Input::ProfilePicked(home));
    let [Effect::LoadProfile { request, .. }] = out.effects.as_slice() else {
        panic!("the pick started no load: {:?}", out.effects);
    };
    s.apply(Input::ProfileLoaded {
        request: *request,
        result: Ok(ConfigLoad::Loaded(Box::new(config))),
    });
}

/// A state with [`HOME_BROKER`] open.
pub fn home_open() -> AppState {
    let mut s = with_profiles(state());
    load(&mut s, profile_home(HOME_BROKER), home_config());
    s
}

/// The entry of profile `name` that loads `config`.
pub fn ready(name: &str, config: MqttConfig) -> ProfileEntry<MqttConfig> {
    ProfileEntry {
        profile: profile(name),
        state: ProfileState::Ready(Box::new(config)),
    }
}

/// The entry of profile `name` that can't load.
pub fn cannot_load(name: &str) -> ProfileEntry<MqttConfig> {
    ProfileEntry {
        profile: profile(name),
        state: ProfileState::CannotLoad("missing field `target`".to_owned()),
    }
}

/// The test workspace's listing: [`FACTORY_FLOOR`] and [`HOME_BROKER`] load, [`OLD_GARAGE`]
/// can't.
pub fn listing() -> Vec<ProfileEntry<MqttConfig>> {
    vec![
        ready(FACTORY_FLOOR, factory_config()),
        ready(HOME_BROKER, home_config()),
        cannot_load(OLD_GARAGE),
    ]
}
