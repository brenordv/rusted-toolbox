//! Stopping a session in each of its states.

use super::*;
use crate::link::scripted::Request;
use common_cli::test_log::LogCapture;
use tokio::time::Instant;

fn subscribed_then(steps: Vec<Step>) -> Setup {
    let mut all = vec![connack(), suback(1)];
    all.extend(steps);
    Setup::new(all)
}

#[tokio::test(start_paused = true)]
async fn a_stop_before_any_connack_ends_at_once_without_a_disconnect() {
    let session = Setup::new(vec![Step::Connect {
        takes: Duration::from_secs(10),
    }])
    .start()
    .await;
    sleep_ms(100).await;
    let started = Instant::now();
    let link = session.link.clone();

    session.stop().await;
    let summary = session.summary().await;
    let elapsed = started.elapsed();
    sleep_ms(100).await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.connections, 0);
    assert_eq!(elapsed, Duration::ZERO);
    assert_eq!(link.disconnects(), 0);
    assert_eq!(link.abandoned_connects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_backoff_ends_at_once_without_a_disconnect() {
    let mut session = Setup::new(vec![transient("refused"), Step::Pending])
        .start()
        .await;
    session.next().await;
    let started = Instant::now();
    let link = session.link.clone();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert_eq!(link.disconnects(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_subscribed_disconnects_and_ends_when_it_is_written() {
    let mut session = subscribed_then(vec![
        wait_ms(500),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(2).await;
    let started = Instant::now();
    let link = session.link.clone();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), Duration::from_millis(500));
    assert_eq!(link.disconnects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_stop_while_subscribing_disconnects_too() {
    let mut session = Setup::new(vec![
        connack(),
        wait_ms(500),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Pending,
    ])
    .start()
    .await;
    session.next().await;
    let link = session.link.clone();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(link.disconnects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_that_is_never_written_ends_after_the_grace_and_a_second_stop_changes_nothing()
{
    let logs = LogCapture::start();
    let mut session = subscribed_then(vec![Step::Pending]).start().await;
    session.take(2).await;
    let started = Instant::now();
    let link = session.link.clone();

    session.stop().await;
    sleep_ms(1000).await;
    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), STOP_GRACE);
    assert_eq!(link.disconnects(), 1);
    assert_eq!(logs.at("INFO", "Stop requested").len(), 1);
    let ended = logs.at("INFO", "Session ended");
    assert!(ended[0].contains("end=\"stopped\""), "{ended:?}");
}

#[rstest::rstest]
#[case::after_the_disconnect_is_written(vec![
    connack(),
    suback(1),
    wait_ms(500),
    Step::Event(LinkEvent::DisconnectWritten),
    Step::Pending,
])]
#[case::after_a_disconnect_that_is_never_written(vec![connack(), suback(1), Step::Pending])]
#[case::before_any_connack(vec![Step::Pending])]
#[tokio::test(start_paused = true)]
async fn the_connection_is_closed_when_the_run_returns(#[case] steps: Vec<Step>) {
    let setup = Setup::new(steps);
    let config = setup.config().await;
    let link = ScriptedLink::new(setup.steps);
    let requests = link.handle();
    let (channels, run) = Session::build_with(config, MemorySink::starting_at(1), link);

    let (summary, ()) = tokio::join!(
        async {
            let summary = run.await.unwrap();
            assert!(requests.events_dropped());
            summary
        },
        async {
            sleep_ms(100).await;
            channels.commands.send(SessionCommand::Stop).await.unwrap();
        }
    );

    assert_eq!(summary.end, SessionEnd::Stopped);
}

#[tokio::test(start_paused = true)]
async fn dropping_the_run_future_aborts_the_pump() {
    let setup = Setup::new(vec![Step::Connect {
        takes: Duration::from_secs(10),
    }]);
    let config = setup.config().await;
    let link = ScriptedLink::new(setup.steps);
    let requests = link.handle();
    let (_channels, run) = Session::build_with(config, MemorySink::starting_at(1), link);
    let mut run = Box::pin(run);

    let waited = tokio::time::timeout(Duration::from_secs(1), &mut run).await;
    drop(run);
    sleep_ms(100).await;

    assert!(waited.is_err());
    assert_eq!(requests.connect_attempts(), 1);
    assert_eq!(requests.abandoned_connects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_that_finds_no_room_is_retried() {
    let mut session = subscribed_then(vec![
        wait_ms(1500),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(2).await;
    session.link.answer_full(Request::Disconnect, 1);
    let started = Instant::now();
    let link = session.link.clone();

    session.stop().await;
    sleep_ms(500).await;
    let before_the_tick = link.disconnects();
    let summary = session.summary().await;

    assert_eq!(before_the_tick, 0);
    assert_eq!(link.disconnects(), 1);
    assert_eq!(link.calls(Request::Disconnect), 2);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), Duration::from_millis(1500));
}

#[tokio::test(start_paused = true)]
async fn a_closed_command_channel_counts_as_one_stop_and_the_loop_does_not_spin() {
    let session = subscribed_then(vec![
        wait_ms(300),
        Step::Event(LinkEvent::Other),
        wait_ms(300),
        Step::Event(LinkEvent::Other),
        Step::Pending,
    ])
    .start()
    .await;
    let Running {
        commands,
        mut events,
        run,
        link,
        ..
    } = session;
    events.recv().await.unwrap();
    events.recv().await.unwrap();
    link.answer_full(Request::Disconnect, usize::MAX);
    let started = Instant::now();

    commands.send(SessionCommand::Stop).await.unwrap();
    drop(commands);
    sleep_ms(700).await;
    let between_the_items = link.calls(Request::Disconnect);
    let summary = run.await.unwrap().unwrap();

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), STOP_GRACE);
    assert_eq!(between_the_items, 4);
    assert_eq!(link.calls(Request::Disconnect), 6);
}

#[tokio::test(start_paused = true)]
async fn a_command_channel_closed_with_no_stop_stops_the_session() {
    let session = subscribed_then(vec![Step::Pending]).start().await;
    let Running {
        commands,
        mut events,
        run,
        link,
        ..
    } = session;
    events.recv().await.unwrap();
    events.recv().await.unwrap();

    drop(commands);
    let summary = run.await.unwrap().unwrap();

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(link.disconnects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_steady_stream_of_messages_does_not_delay_the_end_past_the_grace() {
    let mut stream = Vec::new();
    for index in 0..5000 {
        stream.extend([wait_ms(1), message("a/1", &format!("message {index}"))]);
    }
    stream.push(Step::Pending);
    let mut session = subscribed_then(stream).lossy().start().await;
    session.take(2).await;
    let started = Instant::now();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), STOP_GRACE);
    assert!(summary.stats.stored >= 1999, "{}", summary.stats.stored);
}

#[tokio::test(start_paused = true)]
async fn a_message_that_arrives_while_stopping_is_stored_and_shown() {
    let mut session = subscribed_then(vec![
        wait_ms(1000),
        message("a/1", "a late one"),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(2).await;

    session.stop().await;
    let late = session.next().await;
    let stored = session.sink.count();
    let summary = session.summary().await;

    assert_eq!(sequence_of(&late), 1);
    assert_eq!(stored, 1);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.stats.ui_dropped, 0);
}

#[tokio::test(start_paused = true)]
async fn messages_queued_before_the_written_disconnect_are_stored_and_shown() {
    let mut session = subscribed_then(vec![
        wait_ms(1000),
        message("a/1", "late"),
        message("a/2", "later"),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(2).await;
    let started = Instant::now();

    session.stop().await;
    let late = session.take(2).await;
    let summary = session.summary().await;

    let sequences: Vec<i64> = late.iter().map(sequence_of).collect();
    assert_eq!(sequences, [1, 2]);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.stats.stored, 2);
    assert_eq!(started.elapsed(), Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_wait_to_reconnect_counts_the_lost_connection() {
    let mut session = subscribed_then(vec![
        transient("reset"),
        transient("refused"),
        transient("refused"),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(5).await;

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.connections, 1);
    assert_eq!(summary.drops, 1);
}

#[tokio::test(start_paused = true)]
async fn a_connection_lost_before_its_suback_counts_and_one_lost_while_stopping_does_not() {
    let mut session = Setup::new(vec![
        transient("refused"),
        connack(),
        transient("reset"),
        connack(),
        suback(1),
        wait_ms(1000),
        transient("reset"),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(5).await;

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.connections, 2);
    assert_eq!(summary.drops, 1);
}

#[tokio::test(start_paused = true)]
async fn a_store_failure_while_stopping_ends_failed_not_stopped() {
    let mut session = subscribed_then(vec![
        wait_ms(1000),
        message("a/1", "a late one"),
        Step::Pending,
    ])
    .start()
    .await;
    session.take(2).await;
    session.sink.fail_from_now();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(
        summary.end,
        SessionEnd::Failed("the disk is full".to_owned())
    );
}

#[rstest::rstest]
#[case::a_lost_connection(transient("reset"))]
#[case::a_closed_link(Step::Error(LinkError::Closed))]
#[case::a_final_error(Step::Error(LinkError::PacketTooLarge { bytes: 99 }))]
#[tokio::test(start_paused = true)]
async fn a_connection_error_while_stopping_ends_stopped(#[case] error: Step) {
    let mut session = subscribed_then(vec![wait_ms(1000), error, Step::Pending])
        .start()
        .await;
    session.take(2).await;
    let started = Instant::now();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_connack_and_a_suback_while_stopping_change_nothing() {
    let mut session = subscribed_then(vec![wait_ms(500), connack(), suback(1), Step::Pending])
        .start()
        .await;
    session.take(2).await;
    let link = session.link.clone();

    session.stop().await;
    let rest = {
        let mut rest = Vec::new();
        while let Some(event) = session.events.recv().await {
            rest.push(event);
        }
        rest
    };
    let summary = session.summary().await;

    assert!(rest.is_empty(), "{rest:?}");
    assert_eq!(link.subscribes().len(), 1);
    assert_eq!(summary.connections, 1);
    assert_eq!(summary.end, SessionEnd::Stopped);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_refuses_the_disconnect_ends_the_stop_at_once() {
    let mut session = subscribed_then(vec![Step::Pending]).start().await;
    session.take(2).await;
    session.link.fail_with(LinkError::Closed);
    let started = Instant::now();

    session.stop().await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_pump_that_dies_while_stopping_fails_the_session() {
    let mut session = subscribed_then(vec![wait_ms(1000)]).start().await;
    session.take(2).await;

    session.stop().await;
    let summary = session.summary().await;

    assert!(
        matches!(&summary.end, SessionEnd::Failed(text) if text.starts_with("the broker connection task stopped unexpectedly")),
        "{:?}",
        summary.end
    );
}
