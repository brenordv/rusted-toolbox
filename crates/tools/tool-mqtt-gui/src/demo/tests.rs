use super::*;
use crate::form::ConnectForm;
use crate::publish::run::PublishRun;
use crate::read::ReadInput;
use crate::state::{ConnectionState, FailureStage};
use crate::tasks::new_slot;
use crate::test_harness::Harness;
use crate::test_harness::builders::{
    broker_up, compose, delivery_with, message, received, start_publish, state,
};
use crate::test_harness::scenes::searched;
use crate::test_harness::services::ServiceCall;
use crate::views;
use common_gui_capture::list::ROW_CAP;
use common_gui_capture::runtime::ShellApp;
use common_gui_rune::test_harness::{FRAME, rect};
use common_gui_rune::tokens::{LIST_ROW_HEIGHT, WORKSPACE_MIN, WORKSPACE_SIZE};
use mqtt_core::connection::{Qos, TopicFilter};
use mqtt_core::link::{
    BrokerLink, IncomingPublish, LinkError, LinkEvent, LinkEvents, LinkRequests,
};
use mqtt_core::publisher::{PublishEnd, PublishProgress, PublishSummary};
use mqtt_core::session::{SessionCommand, SessionEvent};
use rstest::rstest;
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

/// Services that do nothing, for states no work runs behind.
struct NoServices;

impl Services for NoServices {
    fn prepare_session(&self, _attempt: u64, _request: ConnectRequest) {}
    fn stop_session(&self, _session: &EngineSession) {}
    fn update_filters(&self, _session: &EngineSession, _filters: CaptureFilters) {}
    fn rebuild_search(&self, _request: RebuildRequest) {}
    fn export_one(&self, _request: ExportOneRequest) {}
    fn search_archive(&self, _request: PageRequest) {}
    fn bulk_export(&self, _request: BulkRequest) {}
    fn publish(&self, _request: PublishRequest) {}
    fn save_config(&self, _request: SaveRequest) {}
    fn switch_data_folder(&self, _paths: DataPaths) {}
    fn list_profiles(&self, _request: u64, _workspace: Workspace) {}
    fn load_profile(&self, _request: u64, _home: ConfigHome) {}
    fn create_profile(&self, _request: CreateRequest) {}
    fn reopen_window(&self) {}
    fn quit(&self) {}
}

fn seeded(scenario: Scenario, root: &Path) -> AppState {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    if scenario.seeds_profiles() {
        rt.block_on(profiles::seed_profiles(root)).unwrap();
    }
    initial_state(scenario, root, Box::new(NoServices), rt.handle())
}

// The scenarios.

#[test]
fn every_scenario_name_parses_and_an_unknown_one_lists_them() {
    for (name, scenario) in Scenario::NAMES {
        assert_eq!(Scenario::parse(name), Ok(scenario));
    }

    let error = Scenario::parse("nope").unwrap_err();

    assert_eq!(
        error,
        "Unknown MQTT_GUI_DEMO scenario 'nope'. Valid scenarios: live, flaky, error-details, \
         profiles, burst, seeded-read, seeded-topics, seeded-export, publish-paced, \
         publish-template"
    );
}

#[test]
fn every_scenario_renders_its_first_state() {
    for (name, scenario) in Scenario::NAMES {
        let root = tempfile::tempdir().unwrap();
        let state = seeded(scenario, root.path());
        let env = rune::Env::new(true, 1.0);
        let mut rt = rune::Runtime::new(state, views::view, WORKSPACE_SIZE, env);

        rt.frame(0.0);

        assert!(!rt.elements().is_empty(), "{name}");
    }
}

#[test]
fn live_and_flaky_start_disconnected_with_a_form_that_connects() {
    for scenario in [Scenario::Live, Scenario::Flaky] {
        let root = tempfile::tempdir().unwrap();

        let state = seeded(scenario, root.path());

        assert!(matches!(state.connection, ConnectionState::Disconnected));
        assert!(state.sheet.is_none() && state.form.issues().is_empty());
    }
}

#[test]
fn error_details_shows_a_failed_connect_and_the_whole_error() {
    let root = tempfile::tempdir().unwrap();

    let state = seeded(Scenario::ErrorDetails, root.path());

    let ConnectionState::Failed(failure) = &state.connection else {
        panic!("expected a failed connect, got {:?}", state.connection);
    };
    let open = state.notices().details().expect("the details are open");
    let error = open
        .text
        .strip_prefix("Could not connect to localhost:1883: ")
        .unwrap_or_else(|| panic!("no broker in: {}", open.text));
    assert_eq!(failure.stage, FailureStage::Starting);
    assert_eq!(open.text, failure.text);
    assert_eq!(error.chars().count(), LONG_ERROR_CHARS);
}

#[test]
fn profiles_opens_the_sheet_over_two_profiles_that_load_and_one_that_cannot() {
    let root = tempfile::tempdir().unwrap();

    let state = seeded(Scenario::Profiles, root.path());

    let listing = tokio::runtime::Runtime::new()
        .unwrap()
        .block_on(profiles::workspace(root.path()).list::<MqttConfig>())
        .unwrap();
    let ready: Vec<&str> = listing
        .iter()
        .filter(|entry| entry.state.is_ready())
        .map(|entry| entry.profile.name())
        .collect();
    assert!(state.sheet.is_some());
    assert_eq!(ready, [profiles::FACTORY_FLOOR, profiles::HOME_LAB]);
    assert_eq!(listing.len(), 3);
}

#[test]
fn seeded_export_shows_the_section_searching_for_the_temperatures() {
    let root = tempfile::tempdir().unwrap();

    let state = seeded(Scenario::SeededExport, root.path());

    assert_eq!(state.section, Section::Export);
    assert_eq!(state.topic_search.text, SEARCHED_TOPICS);
    assert!(state.topic_search_issue().is_none());
    assert!(state.archive.fetch_in_flight());
}

#[test]
fn publish_paced_shows_a_running_publish_of_ten_messages() {
    let root = tempfile::tempdir().unwrap();

    let state = seeded(Scenario::PublishPaced, root.path());

    let PublishRun::Preparing { asked, .. } = &state.publish.run else {
        panic!("no publish runs: {:?}", state.publish.run);
    };
    assert_eq!(state.section, Section::Publish);
    assert_eq!(asked.count, 10);
    assert_eq!(state.publish.composer.common.pacing, PacingChoice::Paced);
}

#[test]
fn publish_template_shows_a_sample_of_a_valid_template() {
    let root = tempfile::tempdir().unwrap();
    let state = seeded(Scenario::PublishTemplate, root.path());

    let h = Harness::new(state, WORKSPACE_SIZE);

    assert_eq!(h.state().section, Section::Publish);
    assert!(!h.state().publish.run.is_running());
    assert!(h.state().publish.composer.issues(None).is_empty());
    assert!(h.has_text("\"reading\": 0,"));
}

// What the demo writes stays under its root.

#[test]
fn a_data_folder_under_the_root_stays_and_any_other_becomes_the_demos() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let profile = DataPaths::new(root.path().join("workspace").join("home-lab").join("data"));

    let kept = confined(root.path(), profile.clone());
    let moved = [
        outside.path().join("data"),
        root.path().join("..").join("elsewhere"),
        PathBuf::from("mqtt-data"),
    ]
    .map(|base| confined(root.path(), DataPaths::new(base)));

    assert_eq!(kept, profile);
    assert_eq!(moved, [(); 3].map(|()| data_paths(root.path())));
}

#[test]
fn a_connect_writes_its_messages_and_files_under_the_root() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut form = ConnectForm::default();
    let typed = outside.path().display().to_string();
    form.received_msg_path.replace_text(&typed);
    form.data_folder = typed;
    let paths = DataPaths::new(form.data_folder.clone());
    let (config, given) = form.to_config();

    let request = confined_connect(
        root.path(),
        ConnectRequest {
            config: Arc::new(config),
            given,
            paths,
        },
    );

    let files = request.config.disk_write_config(&request.paths);
    assert_eq!(request.paths, data_paths(root.path()));
    assert!(files.inbound_dir.starts_with(root.path()));
}

#[test]
fn a_bulk_export_reads_and_writes_under_the_root() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let mut h = searched(WORKSPACE_SIZE);
    h.press("bulk-export");
    let Some(mut request) = h.take_calls().into_iter().find_map(|call| match call {
        ServiceCall::BulkExport(request) => Some(request),
        _ => None,
    }) else {
        panic!("nothing was exported");
    };
    request.paths = DataPaths::new(outside.path().join("data"));
    request.options.export_folder = outside.path().join("picked");

    let confined = confined_bulk(root.path(), request);

    assert_eq!(confined.paths, data_paths(root.path()));
    assert!(confined.options.export_folder.starts_with(root.path()));
}

// The broker under a publish.

/// Publishes `count` messages at `qos`, one per `interval` milliseconds when it is given, and
/// returns every progress and the summary.
async fn published(
    outage: Outage,
    qos: Qos,
    count: &str,
    interval: Option<&str>,
) -> (Vec<PublishProgress>, PublishSummary) {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    let composer = &mut s.publish.composer;
    composer.qos = qos;
    composer.common.count.replace_text(count);
    if let Some(interval) = interval {
        composer.common.pacing = PacingChoice::Paced;
        composer.common.interval.replace_text(interval);
    }
    let request = start_publish(&mut s);
    let seen = Mutex::new(Vec::new());
    let summary = publish_with(
        DemoBroker::new(outage),
        &request.plan,
        &request.cancel,
        |progress| seen.lock().unwrap().push(progress.clone()),
    )
    .await;
    (seen.into_inner().unwrap(), summary)
}

#[rstest]
#[case::at_most_once(Qos::AtMostOnce)]
#[case::at_least_once(Qos::AtLeastOnce)]
#[case::exactly_once(Qos::ExactlyOnce)]
#[tokio::test(start_paused = true)]
async fn the_broker_takes_a_publish_at_each_level(#[case] qos: Qos) {
    let (_, summary) = published(Outage::Never, qos, "250", None).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!((summary.sent, summary.confirmed), (250, 250));
}

#[tokio::test(start_paused = true)]
async fn a_paced_publish_waits_its_interval_between_messages_and_never_stalls() {
    let (progress, summary) = published(Outage::Never, Qos::AtLeastOnce, "3", Some("150000")).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!((summary.sent, summary.confirmed), (3, 3));
    let elapsed = summary.elapsed.as_secs();
    assert!((300..=302).contains(&elapsed), "{elapsed} s");
    assert!(progress.iter().any(|progress| progress.sent == 3));
    assert!(progress.iter().all(|progress| !progress.stalled));
}

// The broker, on its own.

/// The events of a broker with `outage` for `span`, each with the time it came at.
async fn events_for(
    outage: Outage,
    span: Duration,
) -> Vec<(Duration, Result<LinkEvent, LinkError>)> {
    let started = Instant::now();
    let (requests, mut broker) = DemoBroker::new(outage).split();
    let filters = ["home/#", "garage/#"].map(|filter| {
        let filter = TopicFilter::parse(filter).unwrap();
        (filter, Qos::AtLeastOnce)
    });
    let mut events = Vec::new();
    while started.elapsed() < span {
        let event = broker.next().await;
        if matches!(event, Ok(LinkEvent::ConnAck { .. })) {
            requests.subscribe(&filters).unwrap();
        }
        events.push((started.elapsed(), event));
    }
    events
}

fn publishes(events: &[(Duration, Result<LinkEvent, LinkError>)]) -> Vec<&IncomingPublish> {
    events
        .iter()
        .filter_map(|(_, event)| match event {
            Ok(LinkEvent::Publish(publish)) => Some(publish),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn the_broker_grants_the_filters_then_sends_the_status_and_eight_readings_a_second() {
    let events = events_for(Outage::Never, Duration::from_millis(2_300)).await;

    assert!(matches!(events[0].1, Ok(LinkEvent::ConnAck { .. })));
    assert_eq!(
        events[1].1,
        Ok(LinkEvent::SubAck {
            granted: vec![Some(Qos::AtLeastOnce); 2]
        })
    );
    let sent = publishes(&events);
    assert_eq!((sent[0].topic.as_str(), sent[0].retain), (STATUS, true));
    assert_eq!(sent.len(), 1 + 16);
    assert!(sent[1..].iter().all(|publish| !publish.retain));
    let mut topics: Vec<&str> = sent[1..].iter().map(|p| p.topic.as_str()).collect();
    topics.sort_unstable();
    topics.dedup();
    assert_eq!(
        topics,
        [
            "home/garage/temperature",
            "home/kitchen/humidity",
            "home/kitchen/temperature",
            "home/office/humidity",
            "home/office/temperature",
        ]
    );
}

const STATUS: &str = "home/status";

#[tokio::test(start_paused = true)]
async fn every_message_is_a_json_object_with_one_value() {
    let events = events_for(Outage::Never, Duration::from_secs(20)).await;

    let bodies = publishes(&events)
        .into_iter()
        .map(|publish| serde_json::from_slice::<serde_json::Value>(&publish.payload).unwrap());

    assert!(bodies.into_iter().all(|body| {
        body.as_object().is_some_and(|fields| {
            fields.len() == 1
                && ["state", "celsius", "percent"]
                    .iter()
                    .any(|name| fields.contains_key(*name))
        })
    }));
}

/// Every message of a burst after the subscription, with the time each one came at.
async fn burst() -> Vec<(Duration, IncomingPublish)> {
    let (requests, mut broker) = DemoBroker::new(Outage::Never).at_pace(Pace::Burst).split();
    broker.next().await.unwrap();
    requests
        .subscribe(&[(TopicFilter::parse("#").unwrap(), Qos::AtMostOnce)])
        .unwrap();
    broker.next().await.unwrap();
    let started = Instant::now();
    let mut sent = Vec::new();
    while let Ok(event) = tokio::time::timeout(Duration::from_secs(60), broker.next()).await {
        let LinkEvent::Publish(publish) = event.unwrap() else {
            panic!("the burst sends only messages");
        };
        sent.push((started.elapsed(), publish));
    }
    sent
}

#[tokio::test(start_paused = true)]
async fn a_burst_sends_two_thousand_readings_a_second_for_five_seconds_and_then_nothing() {
    let sent = burst().await;

    let by = |seconds: u64| {
        let end = Duration::from_secs(seconds);
        sent.iter().filter(|(at, _)| *at <= end).count() - 1
    };
    assert!(sent[0].1.retain);
    assert_eq!(
        [1, 2, 3, 4, 5, 60].map(by),
        [2_000, 4_000, 6_000, 8_000, 10_000, 10_000]
    );
}

#[tokio::test(start_paused = true)]
async fn an_outage_drops_the_connection_once_after_six_seconds_and_ends_two_later() {
    let events = events_for(Outage::Once, Duration::from_secs(30)).await;

    let connected = Duration::from_millis(300);
    let changes: Vec<(Duration, bool)> = events
        .iter()
        .filter_map(|(at, event)| match event {
            Ok(LinkEvent::ConnAck { .. }) => Some((*at, true)),
            Err(LinkError::Transient(_)) => Some((*at, false)),
            _ => None,
        })
        .collect();
    let dropped = connected + Duration::from_secs(6);
    assert_eq!(
        changes,
        [
            (connected, true),
            (dropped, false),
            (dropped + Duration::from_secs(2), true)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_is_answered_and_ends_the_messages() {
    let (requests, mut broker) = DemoBroker::new(Outage::Once).split();
    broker.next().await.unwrap();
    requests
        .subscribe(&[(TopicFilter::parse("#").unwrap(), Qos::AtMostOnce)])
        .unwrap();
    broker.next().await.unwrap();

    requests.disconnect().unwrap();
    let written = broker.next().await;
    let after = tokio::time::timeout(Duration::from_secs(60), broker.next()).await;

    assert_eq!(written, Ok(LinkEvent::DisconnectWritten));
    assert!(after.is_err(), "{after:?}");
}

#[tokio::test(start_paused = true)]
async fn each_half_reports_that_the_other_one_is_gone() {
    let (requests, mut broker) = DemoBroker::new(Outage::Never).split();
    broker.next().await.unwrap();
    let (orphan, dropped) = DemoBroker::new(Outage::Never).split();

    drop(requests);
    drop(dropped);

    assert_eq!(broker.next().await, Err(LinkError::Closed));
    assert_eq!(orphan.disconnect(), Err(LinkError::Closed));
}

// The broker under a real session.

/// The control events of a session over a broker with `outage` until it has seen `connects`
/// CONNACKs answered, then its summary's end.
async fn session_events(outage: Outage, connects: usize) -> (Vec<String>, SessionEnd) {
    let root = tempfile::tempdir().unwrap();
    let (config, given) = ConnectForm::default().to_config();
    let request = ConnectRequest {
        config: Arc::new(config),
        given,
        paths: data_paths(root.path()),
    };
    let slot = new_slot(request.paths.clone());
    let (config, sink) = crate::services::session_parts(&request, &slot)
        .await
        .unwrap();
    let (mut channels, run) = Session::build_with(config, sink.clone(), DemoBroker::new(outage));
    let running = tokio::spawn(run);
    let mut seen = Vec::new();
    let mut messages = 0;
    while messages < 3 || seen.iter().filter(|event| *event == "subscribed").count() < connects {
        match channels.events.recv().await.unwrap() {
            SessionEvent::Connected { reconnect, .. } => {
                seen.push(
                    if reconnect {
                        "reconnected"
                    } else {
                        "connected"
                    }
                    .to_owned(),
                );
            }
            SessionEvent::Subscribed { .. } => seen.push("subscribed".to_owned()),
            SessionEvent::ConnectionLost { error, .. } => seen.push(error),
            SessionEvent::Message { .. } => messages += 1,
            other => panic!("unexpected event: {other:?}"),
        }
    }
    channels.commands.send(SessionCommand::Stop).await.unwrap();
    drop(channels);
    (seen, running.await.unwrap().unwrap().end)
}

#[rstest]
#[case::live(Scenario::Live, 1, &["connected", "subscribed"])]
#[case::flaky(
    Scenario::Flaky,
    2,
    &["connected", "subscribed", "connection reset by peer", "reconnected", "subscribed"]
)]
#[tokio::test(start_paused = true)]
async fn a_session_runs_over_the_broker_and_stops(
    #[case] scenario: Scenario,
    #[case] connects: usize,
    #[case] expected: &[&str],
) {
    let (seen, end) = session_events(scenario.outage(), connects).await;

    assert_eq!(seen, expected);
    assert_eq!(end, SessionEnd::Stopped);
}

// The burst on screen.

/// The median, 95th percentile, and slowest of `frames`.
fn spread(frames: &mut [Duration]) -> String {
    frames.sort();
    let at = |share: f64| frames[((frames.len() - 1) as f64 * share) as usize];
    format!(
        "median {:?}, p95 {:?}, max {:?}",
        at(0.5),
        at(0.95),
        at(1.0)
    )
}

/// How long `inputs` and the frame that follows them take.
fn timed_frame(h: &mut Harness, inputs: Vec<Input>) -> Duration {
    let started = std::time::Instant::now();
    for input in inputs {
        h.rt.update_if(move |s, tx| s.apply_input(tx, input));
    }
    h.rt.frame(FRAME);
    started.elapsed()
}

/// Scrolls the list from its last row to its first, one viewport a frame, and returns how long
/// each step and its frame take.
fn scrolled_to_the_first_row(h: &mut Harness) -> Vec<Duration> {
    let [x, y, width, height] = rect(&h.rt, "read-list");
    let list = &h.state().read.list;
    let first = list.row(0).unwrap().key_str.clone();
    let steps = (list.len() as f32 * LIST_ROW_HEIGHT / height).ceil() as usize + 2;
    assert!(!h.has_key(&first), "the list does not start at its end");
    let frames = (0..steps)
        .map(|_| {
            let started = std::time::Instant::now();
            h.rt.wheel(x + width / 2.0, y + height / 2.0, height);
            h.rt.frame(FRAME);
            started.elapsed()
        })
        .collect();
    assert!(h.has_key(&first), "the scroll did not reach the first row");
    frames
}

/// The burst as the window gets it at 60 frames a second: each frame's messages, a flush of the
/// list every 15 frames, and a tick every 60. Then the full list, scrolled end to end. A step is
/// timed with the frame that follows it, in a window of the default size and in the smallest one
/// with the inspector open. Run in a release build, one test at a time: `cargo test -p mqtt-gui
/// --release --lib --features demo,test-harness -- --ignored --nocapture --test-threads 1 burst`.
#[rstest]
#[case::list_only(WORKSPACE_SIZE, false)]
#[case::with_the_inspector(WORKSPACE_MIN, true)]
#[ignore = "a release-build measurement, recorded in the PR"]
fn the_burst_measured_frame_by_frame(#[case] size: (f32, f32), #[case] inspecting: bool) {
    const A_FRAME: usize = 33;
    let sent = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
        .block_on(burst());
    let mut h = Harness::new(state(), size);
    let (id, _commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0)]);
    h.rows_land(id, vec![message("home/first", 1)]);
    if inspecting {
        h.press("s1");
    }
    let stats = StatsTracker::new(Utc::now());
    let (mut quiet, mut landing) = (Vec::new(), Vec::new());

    for (number, frame) in sent.chunks(A_FRAME).enumerate() {
        let events = frame.iter().enumerate().map(|(at, (_, publish))| {
            stats.record_received(&publish.topic, Utc::now(), None);
            received(publish.clone(), (number * A_FRAME + at) as i64 + 2)
        });
        let delivered = delivery_with(id, events.collect(), Some(stats.snapshot()));
        let mut inputs = vec![delivered];
        if number % 15 == 14 {
            inputs.push(Input::Read(ReadInput::ListFlush));
        }
        if number % 60 == 59 {
            inputs.push(Input::Tick(Utc::now()));
        }
        let frames = if inputs.len() > 1 {
            &mut landing
        } else {
            &mut quiet
        };
        frames.push(timed_frame(&mut h, inputs));
    }
    h.deliver(Input::Read(ReadInput::ListFlush));
    let mut scrolling = scrolled_to_the_first_row(&mut h);

    eprintln!(
        "burst at {size:?}, inspector {inspecting}: rows landing {}; other frames {}; scrolling \
         {} viewports {}",
        spread(&mut landing),
        spread(&mut quiet),
        scrolling.len(),
        spread(&mut scrolling)
    );
    assert_eq!(h.state().read.list.rows().displayed().len(), ROW_CAP);
}

/// The burst's worst text: every row that lands has a topic of the longest length MQTT allows,
/// 65,535 bytes. Then those rows, scrolled end to end. Run as
/// [`the_burst_measured_frame_by_frame`].
#[test]
#[ignore = "a release-build measurement, recorded in the PR"]
fn a_burst_of_the_longest_topics_measured_frame_by_frame() {
    const ROWS: i64 = 1_000;
    let topic = "site/".repeat(13_107);
    let mut h = Harness::new(state(), WORKSPACE_MIN);
    let (id, _commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0)]);

    let mut landing: Vec<Duration> = (1..=ROWS)
        .map(|n| {
            let arrived = delivery_with(id, vec![message(&topic, n)], None);
            timed_frame(&mut h, vec![arrived, Input::Read(ReadInput::ListFlush)])
        })
        .collect();
    let mut scrolling = scrolled_to_the_first_row(&mut h);

    eprintln!(
        "burst of the longest topics at {WORKSPACE_MIN:?}: rows landing {}; scrolling {} \
         viewports {}",
        spread(&mut landing),
        scrolling.len(),
        spread(&mut scrolling)
    );
    assert_eq!(topic.len(), usize::from(u16::MAX));
    assert_eq!(h.state().read.list.len(), ROWS as usize);
}
