//! What mqtt-gui writes to its log: the start line, one session's start and end lines, the lines
//! of a publish that completes, dies, is cancelled, cannot start, or does not stop, the lines of a
//! session's failures, and the two lines of a close that waits past its bound. No line at `info`
//! or above, those of a bulk export included, holds a topic, a topic filter, a read rule, a
//! payload, a searched text, a password, or a user name. This is the only test in its binary, so
//! a global subscriber sees every event.

mod support;

use chrono::{TimeDelta, Utc};
use common_capture_store::export::ExportOutcome;
use common_cli::app_logger::FileLogging;
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_capture::rules::TextMode;
use common_gui_capture::runtime::{bulk_export, search_page};
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::publisher::{PublishEnd, PublishSummary, publish_with};
use mqtt_core::session::{Session, SessionEnd};
use mqtt_gui::archive::{ArchiveEffect, ArchiveInput};
use mqtt_gui::log_start;
use mqtt_gui::publish::{PublishInput, PublishRequest};
use mqtt_gui::read::{ReadEffect, ReadInput};
use mqtt_gui::services::publishing::{PublishWork, spawn_run};
use mqtt_gui::services::{log_done, session_parts, start_session};
use mqtt_gui::state::{AppState, Effect, EngineDone, Input};
use mqtt_gui::tasks::new_slot;
use mqtt_gui::test_harness::builders::{compose, connect, home_open, summary};
use std::path::PathBuf;
use std::sync::Arc;
use support::{
    ChannelPort, SharedBuffer, confirming_link, holds_a_message, info_and_above, one_message_link,
};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tracing_subscriber::fmt::writer::MakeWriterExt;

const PASSWORD: &str = "marker-password";
const BODY: &str = "marker-body";
const TOPIC: &str = "marker/topic";
const RECEIVED_TOPIC: &str = "home/kitchen/temperature";
const TOPIC_FILTER: &str = "home/+/temperature";
const RULE: &str = "marker-rule";
const USERNAME: &str = "reader";

/// The one line of `logs` that holds `message`.
fn line_with<'a>(logs: &'a str, message: &str) -> &'a str {
    let lines: Vec<&str> = logs.lines().filter(|line| line.contains(message)).collect();
    let [line] = lines.as_slice() else {
        panic!("expected one line with '{message}', got {lines:?} in:\n{logs}");
    };
    line
}

fn assert_holds(line: &str, fields: &[&str]) {
    for field in fields {
        assert!(line.contains(field), "no {field} in: {line}");
    }
}

/// Runs one session of `state` over a scripted broker that sends one message: Connect, the
/// message, the read rules applied again, Disconnect, and the end.
async fn run_a_session(state: &mut AppState) {
    let connecting = state.apply(Input::ConnectPressed);
    let Ok([Effect::PrepareSession { attempt, request }]) =
        <[Effect; 1]>::try_from(connecting.effects)
    else {
        panic!("Connect did not prepare a session");
    };
    let slot = new_slot(request.paths.clone());
    let (config, sink) = session_parts(&request, &slot).await.unwrap();
    let link = one_message_link(RECEIVED_TOPIC, BODY);
    let (channels, run) = Session::build_with(config, sink.clone(), link);
    let (posted, mut inputs) = mpsc::unbounded_channel();
    let (start, started) = oneshot::channel();
    let port = Arc::new(ChannelPort(posted));
    let session = start_session(
        &Handle::current(),
        attempt,
        started,
        channels,
        run,
        sink,
        port,
    );
    let result = Ok(session);
    state.apply(Input::SessionReady { attempt, result });
    start.send(()).unwrap();

    loop {
        let input = inputs.recv().await.unwrap();
        let ended = matches!(input, Input::SessionDone(_));
        let has_message = holds_a_message(&input);
        state.apply(input);
        if ended {
            break;
        }
        if has_message {
            let applied = state.apply(Input::Read(ReadInput::ApplyRules));
            let Ok([Effect::Read(ReadEffect::UpdateFilters(rules))]) =
                <[Effect; 1]>::try_from(applied.effects)
            else {
                panic!("Apply sent no rules to the session");
            };
            state.connection.session().unwrap().update_filters(rules);
            let stopping = state.apply(Input::DisconnectPressed);
            assert!(matches!(stopping.effects.as_slice(), [Effect::StopSession]));
            state.connection.session().unwrap().stop();
        }
    }
}

/// Searches the archive of `state` for the received topic and body, and exports every match.
/// Returns how the export ended.
async fn run_an_export(state: &mut AppState) -> ExportOutcome {
    let slot = new_slot(state.data_paths());
    state.topic_search.replace_text(RECEIVED_TOPIC);
    state.archive.form.text_mode = TextMode::Contains;
    state.archive.form.text.replace_text(BODY);
    let searching = state.apply(Input::Archive(ArchiveInput::SearchPressed));
    let Ok([Effect::Archive(ArchiveEffect::Search(request))]) =
        <[Effect; 1]>::try_from(searching.effects)
    else {
        panic!("Search did not ask for a page");
    };
    let generation = request.generation;
    let page = search_page(&slot, request).await.unwrap();
    state.apply(Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 3,
        result: Ok(page),
    }));

    let exporting = state.apply(Input::Archive(ArchiveInput::BulkExportPressed));
    let Ok([Effect::Archive(ArchiveEffect::BulkExport(request))]) =
        <[Effect; 1]>::try_from(exporting.effects)
    else {
        panic!("Export all matches did not ask for an export");
    };
    let export = request.export;
    let outcome = bulk_export(&slot, request, |_| {}).await.unwrap();
    state.apply(Input::Archive(ArchiveInput::BulkDone {
        export,
        elapsed_ms: 5,
        result: Ok(outcome.clone()),
    }));
    outcome
}

/// Presses Publish in `state` and returns what the services were asked to publish.
fn press_publish(state: &mut AppState) -> PublishRequest {
    let pressed = state.apply(Input::Publish(PublishInput::PublishPressed));
    let Ok([Effect::Publish(request)]) = <[Effect; 1]>::try_from(pressed.effects) else {
        panic!("Publish did not start a run");
    };
    request
}

/// Runs `request` with `work` until it ends, applies every answer to `state`, and returns the
/// last one.
async fn run_a_publish<F>(
    state: &mut AppState,
    request: PublishRequest,
    work: impl FnOnce(PublishWork) -> F,
) -> PublishEnd
where
    F: Future<Output = anyhow::Result<PublishSummary>> + Send + 'static,
{
    let (posted, mut inputs) = mpsc::unbounded_channel();
    let post = move |input| posted.send(input).unwrap();
    spawn_run(&Handle::current(), request, post, work);
    while let Some(input) = inputs.recv().await {
        let ended = match &input {
            PublishInput::Finished { summary, .. } => Some(summary.end.clone()),
            _ => None,
        };
        state.apply(Input::Publish(input));
        if let Some(end) = ended {
            return end;
        }
    }
    panic!("the run never ended");
}

/// Runs 4 and 5 of `state`, one that cannot start and one that does not stop after its cancel,
/// a run that a closing window cancels, and one that Force quit cancels. Checks their lines and
/// returns all of them.
fn publishes_that_end_another_way(
    state: &mut AppState,
    paused: &tokio::runtime::Runtime,
    logs: &SharedBuffer,
) -> String {
    let request = press_publish(state);
    let refused = |_| async { Err(anyhow::anyhow!("no such host\nERROR forged")) };
    paused.block_on(run_a_publish(state, request, refused));
    let not_started = logs.take();
    assert_holds(
        line_with(&not_started, "the publish could not start"),
        &["WARN", "run=4", r#"error="no such host\nERROR forged""#],
    );

    let request = press_publish(state);
    state.apply(Input::Publish(PublishInput::CancelPressed));
    paused.block_on(run_a_publish(state, request, |_| std::future::pending()));
    let stuck = logs.take();
    assert_holds(
        line_with(&stuck, "the publish did not stop in time after its cancel"),
        &["WARN", "run=5"],
    );

    let mut closing = AppState::new(None, FileLogging::Off);
    compose(&mut closing, TOPIC, BODY);
    press_publish(&mut closing);
    closing.apply(Input::WindowClosed(Utc::now()));
    let closed = logs.take();
    assert_holds(
        line_with(&closed, "publish cancel requested"),
        &["run=1", "reason=\"window_closed\""],
    );

    let mut leaving = home_open();
    compose(&mut leaving, TOPIC, BODY);
    leaving.apply(Input::SavePressed);
    let closed_at = Utc::now();
    leaving.apply(Input::WindowClosed(closed_at));
    leaving.apply(Input::Tick(
        closed_at + STILL_FINISHING_AFTER + TimeDelta::seconds(1),
    ));
    press_publish(&mut leaving);
    leaving.apply(Input::ForceQuit);
    let forced = logs.take();
    assert_holds(
        line_with(&forced, "publish cancel requested"),
        &["run=1", "reason=\"force_quit\""],
    );
    [not_started, stuck, closed, forced].concat()
}

#[test]
fn the_log_tells_the_start_a_session_a_publish_their_failures_and_a_close_that_waits() {
    let logs = SharedBuffer::default();
    let whole_run = SharedBuffer::default();
    let (writer, keeper) = (logs.clone(), whole_run.clone());
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer((move || writer.clone()).and(move || keeper.clone()))
            .finish(),
    )
    .unwrap();

    // The start.
    log_start(&FileLogging::Writing(PathBuf::from("mqtt-gui.log")), true);
    let ready = logs.take();
    log_start(&FileLogging::Off, false);
    let without = logs.take();
    let version = format!("version=\"{}\"", env!("CARGO_PKG_VERSION"));
    assert_holds(
        line_with(&ready, "mqtt-gui started"),
        &[
            &version,
            "log_file=Some(\"mqtt-gui.log\")",
            "workspace=\"ready\"",
        ],
    );
    assert_holds(
        line_with(&without, "mqtt-gui started"),
        &["log_file=None", "workspace=\"unavailable\""],
    );

    // A session, from Connect to its end.
    let root = tempfile::tempdir().unwrap();
    let mut state = AppState::new(None, FileLogging::Off);
    state.form.host.replace_text("broker.example");
    state.form.username.replace_text(USERNAME);
    state.form.password_edit_mut().replace_text(PASSWORD);
    state.form.topics.replace_text(TOPIC_FILTER);
    state.form.data_folder = root.path().join("data").display().to_string();
    state.read.rules.text_mode = TextMode::Contains;
    let rule = format!("{RULE}, {BODY}");
    state.read.rules.text.replace_text(rule);
    state.apply(Input::Read(ReadInput::ApplyRules));
    let paused = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap();
    paused.block_on(run_a_session(&mut state));
    let session = logs.take();
    assert_holds(
        line_with(&session, "Connecting to the broker"),
        &["broker.example", "port=1883", "tls=\"off\"", "filters=1"],
    );
    line_with(&session, "Connected to the broker");
    line_with(&session, "Stop requested");
    assert_holds(
        line_with(&session, "Session ended"),
        &["end=\"stopped\"", "connections=1", "received=1"],
    );
    for secret in [PASSWORD, BODY] {
        assert!(!session.contains(secret), "{secret} in:\n{session}");
    }

    // A search of what it stored, and an export of every match.
    let exported = paused.block_on(run_an_export(&mut state));
    assert_eq!((exported.exported, exported.failed), (1, 0));
    line_with(&logs.take(), "bulk export finished");

    // A publish, from the press to its end.
    state.form.password_edit_mut().replace_text(PASSWORD);
    let composer = &mut state.publish.composer;
    composer.topic.replace_text(TOPIC);
    composer.common.body.replace_text(BODY);
    let request = press_publish(&mut state);
    let end = paused.block_on(run_a_publish(&mut state, request, |work| async move {
        let link = confirming_link();
        Ok(publish_with(link, &work.plan, &work.cancel, |_| {}).await)
    }));
    let published = logs.take();
    assert_eq!(end, PublishEnd::Completed);
    assert_holds(
        line_with(&published, "publish starting"),
        &["run=1", "count=1", "qos=1"],
    );
    assert_holds(
        line_with(&published, "Publish run starting"),
        &["requested=1", "retain=false", "template=false"],
    );
    assert_holds(
        line_with(&published, "Publish run ended"),
        &["sent=1", "confirmed=1", "end=\"completed\""],
    );

    // A publish whose worker dies, and one that is cancelled.
    let request = press_publish(&mut state);
    let end = paused.block_on(run_a_publish(&mut state, request, |work| async move {
        panic!("a bug quotes {BODY} and {:?}", work.plan)
    }));
    let died = logs.take();
    assert!(matches!(end, PublishEnd::Failed(_)));
    assert_holds(
        line_with(&died, "the publish worker stopped unexpectedly"),
        &["WARN", "run=2", "panicked=true"],
    );
    let request = press_publish(&mut state);
    state.apply(Input::Publish(PublishInput::CancelPressed));
    let end = paused.block_on(run_a_publish(&mut state, request, |work| async move {
        let link = ScriptedLink::new([Step::Pending]);
        Ok(publish_with(link, &work.plan, &work.cancel, |_| {}).await)
    }));
    let cancelled = logs.take();
    assert_eq!(end, PublishEnd::Cancelled);
    assert_holds(
        line_with(&cancelled, "publish cancel requested"),
        &["run=3", "reason=\"button\""],
    );
    line_with(&cancelled, "Publish run ended");
    let rest = publishes_that_end_another_way(&mut state, &paused, &logs);
    for written in [&published, &died, &cancelled, &rest] {
        for private in [TOPIC, BODY, PASSWORD] {
            assert!(!written.contains(private), "{private} in:\n{written}");
        }
    }

    // The ends the session itself does not log.
    let broken = "disk full\nERROR forged";
    log_done(&EngineDone {
        session: 7,
        engine: Err(broken.to_owned()),
        finish: Err(broken.to_owned()),
    });
    let failed = logs.take();
    let escaped = r#"error="disk full\nERROR forged""#;
    for message in [
        "the session ended without a summary",
        "the at-end message files were not written",
    ] {
        assert_holds(line_with(&failed, message), &["session=7", escaped]);
    }
    for (failed, expected) in [(2, 1), (0, 0)] {
        log_done(&EngineDone {
            session: 8,
            engine: Ok(summary(SessionEnd::Stopped, 1)),
            finish: Ok(ExportOutcome {
                failed,
                ..ExportOutcome::default()
            }),
        });
        let written = logs.take();
        assert_eq!(written.lines().count(), expected, "{written}");
        assert_eq!(
            written.contains("some message files could not be written"),
            failed > 0
        );
    }

    // A close that waits past its bound, then Force quit.
    state.form.password_edit_mut().replace_text(PASSWORD);
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _commands = connect(&mut state, &rt);
    let closed = Utc::now();
    state.apply(Input::WindowClosed(closed));
    logs.take();
    let overdue = closed + STILL_FINISHING_AFTER + TimeDelta::seconds(1);
    let reopened = state.apply(Input::Tick(overdue));
    let forced = state.apply(Input::ForceQuit);
    let quit = logs.take();
    assert!(matches!(
        reopened.effects.as_slice(),
        [Effect::ReopenWindow]
    ));
    assert!(matches!(forced.effects.as_slice(), [Effect::Quit]));
    for message in [
        "still finishing; reopening the window",
        "force quit: stopped waiting for running work",
    ] {
        assert_holds(line_with(&quit, message), &["still_running=[Session]"]);
    }

    let whole_run = whole_run.take();
    let lasting = info_and_above(&whole_run).join("\n");
    assert!(lasting.contains("Session ended") && lasting.contains("force quit"));
    for private in [
        RECEIVED_TOPIC,
        TOPIC_FILTER,
        RULE,
        TOPIC,
        BODY,
        PASSWORD,
        USERNAME,
    ] {
        assert!(!lasting.contains(private), "{private} in:\n{lasting}");
    }
}
