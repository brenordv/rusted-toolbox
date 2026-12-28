//! Connecting, subscribing, receiving, reconnecting, and the failures that end a session.

use super::*;
use crate::link::scripted::Request;
use crate::test_log::LogCapture;
use common_capture::filters::TextFilter;
use common_utils::string_utils::SecretString;
use tokio::time::Instant;

#[tokio::test(start_paused = true)]
async fn three_messages_are_numbered_by_the_sink_and_stored_before_they_are_shown() {
    let mut setup = Setup::new(vec![
        connack(),
        suback(1),
        message("a/1", "one"),
        message("a/2", "two"),
        message("a/3", "three"),
        Step::Pending,
    ]);
    setup.first_sequence = 41;
    let mut session = setup.start().await;

    let first = session.take(2).await;
    let mut shown = Vec::new();
    for expected in 41..=43 {
        let event = session.next().await;
        assert!(
            session.sink.stored().iter().any(|m| m.sequence == expected),
            "message {expected} was shown before it was stored"
        );
        shown.push(sequence_of(&event));
    }
    sleep_ms(1500).await;
    let live = session.stats.borrow().clone();
    session.stop().await;
    let summary = session.summary().await;

    assert!(matches!(
        first[0],
        SessionEvent::Connected {
            reconnect: false,
            attempts: 0
        }
    ));
    assert!(matches!(
        &first[1],
        SessionEvent::Subscribed { granted, refused }
            if granted.len() == 1 && granted[0].0.as_str() == "a/#" && refused.is_empty()
    ));
    assert_eq!(shown, [41, 42, 43]);
    assert_eq!(live.received, 3);
    assert_eq!(summary.stats.received, 3);
    assert_eq!(summary.stats.stored, 3);
    assert_eq!(summary.stats.per_source.len(), 3);
    assert_eq!(summary.connections, 1);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.last_error, None);
}

#[tokio::test(start_paused = true)]
async fn a_received_message_keeps_its_time_to_the_millisecond() {
    let mut session = Setup::new(vec![
        connack(),
        suback(1),
        message("a/1", "one"),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(3).await;

    let SessionEvent::Message { message, permit } = &events[2] else {
        panic!("expected a message, got {:?}", events[2]);
    };
    assert_eq!(message.received_at.timestamp_subsec_nanos() % 1_000_000, 0);
    assert_eq!(permit.held_bytes(), "a/1".len() + "one".len());
}

#[tokio::test(start_paused = true)]
async fn failed_connects_before_the_first_connack_count_as_attempts() {
    let mut session = Setup::new(vec![
        transient("refused"),
        transient("refused"),
        connack(),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(3).await;
    session.stop().await;
    let summary = session.summary().await;

    assert!(matches!(
        &events[0],
        SessionEvent::ConnectionLost { error, ever_connected: false, .. } if error == "refused"
    ));
    assert!(matches!(
        events[2],
        SessionEvent::Connected {
            reconnect: false,
            attempts: 2
        }
    ));
    assert_eq!(summary.last_error.as_deref(), Some("refused"));
}

#[tokio::test(start_paused = true)]
async fn a_reconnect_after_three_lost_connections_says_so() {
    let mut session = Setup::new(vec![
        connack(),
        suback(1),
        transient("reset"),
        transient("refused"),
        transient("refused"),
        connack(),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(6).await;

    assert!(matches!(
        events[2],
        SessionEvent::ConnectionLost {
            ever_connected: true,
            ..
        }
    ));
    assert!(matches!(
        events[5],
        SessionEvent::Connected {
            reconnect: true,
            attempts: 3
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_slow_connect_is_never_abandoned_by_the_statistics_tick() {
    let mut session = Setup::new(vec![
        Step::Connect {
            takes: Duration::from_millis(2500),
        },
        suback(1),
        Step::Pending,
    ])
    .start()
    .await;
    let started = Instant::now();

    let events = session.take(2).await;

    assert_eq!(names(&events), ["Connected", "Subscribed"]);
    assert_eq!(started.elapsed(), Duration::from_millis(2500));
    assert_eq!(session.link.connect_attempts(), 1);
    assert_eq!(session.link.abandoned_connects(), 0);
}

#[tokio::test(start_paused = true)]
async fn every_connack_subscribes_again_with_the_same_filters() {
    let mut setup = Setup::new(vec![
        connack(),
        transient("reset"),
        connack(),
        suback(2),
        connack(),
        Step::Pending,
    ]);
    setup.filters = vec!["a/#", "b/+"];
    setup.qos = Qos::AtLeastOnce;
    let mut session = setup.start().await;

    let events = session.take(5).await;

    let filters = vec![
        ("a/#".to_owned(), Qos::AtLeastOnce),
        ("b/+".to_owned(), Qos::AtLeastOnce),
    ];
    assert_eq!(
        session.link.subscribes(),
        [filters.clone(), filters.clone(), filters]
    );
    assert!(matches!(
        events[4],
        SessionEvent::Connected {
            reconnect: true,
            attempts: 0
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_subscribe_that_finds_no_room_is_retried_and_no_suback_is_taken_before_it() {
    let logs = LogCapture::start();
    let setup = Setup::new(vec![
        connack(),
        suback(1),
        wait_ms(100),
        Step::Event(LinkEvent::Other),
        suback(1),
        Step::Pending,
    ]);
    let config = setup.config().await;
    let link = ScriptedLink::new(setup.steps);
    let requests = link.handle();
    requests.answer_full(Request::Subscribe, 2);
    let (mut channels, run) = Session::build_with(config, MemorySink::starting_at(1), link);
    tokio::spawn(run);

    sleep_ms(50).await;
    let early = (
        requests.subscribes().len(),
        requests.calls(Request::Subscribe),
    );
    sleep_ms(100).await;
    let mut events = Vec::new();
    while let Ok(event) = channels.events.try_recv() {
        events.push(event);
    }

    assert_eq!(early, (0, 2));
    assert_eq!(requests.subscribes().len(), 1);
    assert_eq!(requests.calls(Request::Subscribe), 3);
    assert_eq!(names(&events), ["Connected", "Subscribed"]);
    assert_eq!(logs.at("DEBUG", "Ignored an unexpected SUBACK").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn three_errors_in_a_row_wait_500_ms_then_1_s_then_2_s() {
    let mut session = Setup::new(vec![
        transient("refused"),
        transient("refused"),
        transient("refused"),
        Step::Pending,
    ])
    .start()
    .await;
    let started = Instant::now();

    let mut seen = Vec::new();
    for _ in 0..3 {
        match session.next().await {
            SessionEvent::ConnectionLost { retry_in, .. } => {
                seen.push((started.elapsed().as_millis(), retry_in.as_millis()));
            }
            other => panic!("expected a lost connection, got {other:?}"),
        }
    }

    assert_eq!(seen, [(0, 500), (500, 1000), (1500, 2000)]);
}

fn flapping(cycles: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    for _ in 0..cycles {
        steps.extend([connack(), suback(1), wait_ms(500), transient("closed")]);
    }
    steps.push(Step::Pending);
    steps
}

fn retries_of(events: &[SessionEvent]) -> Vec<u128> {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::ConnectionLost { retry_in, .. } => Some(retry_in.as_millis()),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_flapping_connection_is_reported_unstable_once_and_keeps_backing_off() {
    let logs = LogCapture::start();
    let mut session = Setup::new(flapping(5)).start().await;

    sleep_ms(60_000).await;
    let events = session.queued();

    assert_eq!(retries_of(&events), [500, 1000, 2000, 4000, 8000]);
    let unstable: Vec<_> = events
        .iter()
        .filter(|event| matches!(event, SessionEvent::Unstable { .. }))
        .collect();
    assert!(
        matches!(
            unstable[..],
            [SessionEvent::Unstable {
                drops: 3,
                typed_client_id: false
            }]
        ),
        "{unstable:?}"
    );
    let warnings = logs.at("WARN", "soon after it opens");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("drops=3"), "{warnings:?}");
    assert!(warnings[0].contains("generated"), "{warnings:?}");
    assert!(!warnings[0].contains("same client id"), "{warnings:?}");
}

#[tokio::test(start_paused = true)]
async fn a_flapping_connection_with_a_typed_client_id_names_the_shared_id_cause() {
    let logs = LogCapture::start();
    let mut setup = Setup::new(flapping(3));
    setup.input.client_id = Some("my-reader".to_owned());
    let mut session = setup.start().await;

    sleep_ms(10_000).await;
    let events = session.queued();

    assert!(events.iter().any(|event| matches!(
        event,
        SessionEvent::Unstable {
            drops: 3,
            typed_client_id: true
        }
    )));
    let warnings = logs.at("WARN", "soon after it opens");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("another client using the same client id"),
        "{warnings:?}"
    );
    assert!(!warnings[0].contains("my-reader"), "{warnings:?}");
}

#[tokio::test(start_paused = true)]
async fn failed_connects_grow_the_delay_and_are_never_reported_unstable() {
    let mut steps: Vec<Step> = (0..5).map(|_| transient("refused")).collect();
    steps.push(Step::Pending);
    let mut session = Setup::new(steps).start().await;

    sleep_ms(60_000).await;
    let events = session.queued();

    assert_eq!(retries_of(&events), [500, 1000, 2000, 4000, 8000]);
    assert_eq!(events.len(), 5);
}

#[tokio::test(start_paused = true)]
async fn the_recovery_line_spans_the_outage_from_its_first_loss() {
    let logs = LogCapture::start();
    let _session = Setup::new(vec![
        connack(),
        suback(1),
        wait_ms(1000),
        transient("reset"),
        transient("refused"),
        transient("refused"),
        transient("refused"),
        connack(),
        suback(1),
        Step::Pending,
    ])
    .start()
    .await;

    sleep_ms(30_000).await;
    let early = logs.with("Broker connection recovered").len();
    sleep_ms(70_000).await;

    let recovered = logs.at("INFO", "Broker connection recovered");
    assert_eq!(early, 0);
    assert_eq!(recovered.len(), 1, "{recovered:?}");
    assert!(recovered[0].contains("attempts=4"), "{recovered:?}");
    assert!(recovered[0].contains("down_ms=7500"), "{recovered:?}");
}

#[tokio::test(start_paused = true)]
async fn a_distinct_error_logs_once_at_info_and_its_repeats_at_debug() {
    let logs = LogCapture::start();
    let _session = Setup::new(vec![
        transient("refused"),
        transient("refused"),
        transient("refused"),
        transient("timed out"),
        connack(),
        suback(1),
        Step::Pending,
    ])
    .start()
    .await;

    sleep_ms(60_000).await;

    let first = logs.at("INFO", "Broker connection error; retrying with backoff");
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first[0].contains("error=refused"), "{first:?}");
    assert!(first[0].contains("attempt=1"), "{first:?}");
    assert!(first[1].contains("error=timed out"), "{first:?}");
    assert!(first[1].contains("attempt=4"), "{first:?}");
    assert_eq!(
        logs.at("DEBUG", "Broker connection error repeated").len(),
        2
    );
    assert_eq!(logs.at("INFO", "Broker connection recovered").len(), 1);
    assert!(logs.at("ERROR", "").is_empty());
}

#[rstest::rstest]
#[case::bad_credentials("the broker refused the user name or password")]
#[case::not_authorized("the broker says this client is not authorized")]
#[tokio::test(start_paused = true)]
async fn a_refused_connect_ends_the_session_at_once_with_no_event(#[case] reason: &str) {
    let mut session = Setup::new(vec![Step::Error(LinkError::Refused(reason.to_owned()))])
        .start()
        .await;
    let started = Instant::now();

    let event = session.events.recv().await;
    let summary = session.summary().await;

    assert!(event.is_none(), "{event:?}");
    assert_eq!(summary.end, SessionEnd::Failed(reason.to_owned()));
    assert_eq!(summary.connections, 0);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_tls_failure_before_the_first_connack_ends_the_session() {
    let session = Setup::new(vec![Step::Error(LinkError::Tls(
        "TLS failed: untrusted".to_owned(),
    ))])
    .start()
    .await;

    let summary = session.summary().await;

    assert_eq!(
        summary.end,
        SessionEnd::Failed("TLS failed: untrusted".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_over_the_packet_limit_ends_the_session_with_advice() {
    let logs = LogCapture::start();
    let session = Setup::new(vec![
        connack(),
        suback(1),
        Step::Error(LinkError::PacketTooLarge { bytes: 20_000_000 }),
    ])
    .start()
    .await;

    let summary = session.summary().await;

    let SessionEnd::Failed(text) = &summary.end else {
        panic!("expected a failed end, got {:?}", summary.end);
    };
    assert!(
        text.contains("A message of 20000000 bytes arrived"),
        "{text}"
    );
    assert!(text.contains("at most 16842760 bytes"), "{text}");
    assert!(
        text.contains("mqtt publish --retain --message ''"),
        "{text}"
    );
    let warnings = logs.at("WARN", "A message over the packet limit ended the session");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("bytes=20000000"), "{warnings:?}");
    assert!(warnings[0].contains("limit=16842760"), "{warnings:?}");
    assert_eq!(logs.at("WARN", "The session failed").len(), 1);
}

fn three_filters(steps: Vec<Step>) -> Setup {
    let mut setup = Setup::new(steps);
    setup.filters = vec!["a/#", "secret-marker/#", "c/#"];
    setup.qos = Qos::AtLeastOnce;
    setup
}

const ONE_REFUSED: [Option<Qos>; 3] = [Some(Qos::AtMostOnce), None, Some(Qos::AtLeastOnce)];

#[tokio::test(start_paused = true)]
async fn a_refused_filter_is_reported_and_logged_once_by_its_index() {
    let logs = LogCapture::start();
    let mut session = three_filters(vec![
        connack(),
        suback_of(&ONE_REFUSED),
        suback(3),
        suback(3),
        message("a/1", "still reading"),
        transient("reset"),
        connack(),
        suback_of(&ONE_REFUSED),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(6).await;
    sleep_ms(100).await;

    assert_eq!(
        names(&events),
        [
            "Connected",
            "Subscribed",
            "Message",
            "ConnectionLost",
            "Connected",
            "Subscribed"
        ]
    );
    let SessionEvent::Subscribed { granted, refused } = &events[1] else {
        panic!("expected a subscription, got {:?}", events[1]);
    };
    let granted: Vec<_> = granted.iter().map(|(f, q)| (f.as_str(), *q)).collect();
    assert_eq!(
        granted,
        [("a/#", Qos::AtMostOnce), ("c/#", Qos::AtLeastOnce)]
    );
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].as_str(), "secret-marker/#");
    assert!(session.queued().is_empty());
    let warnings = logs.at("WARN", "The broker refused a topic filter");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("filter_index=1"), "{warnings:?}");
    assert_eq!(logs.at("DEBUG", "Ignored an unexpected SUBACK").len(), 1);
    let subscribed = logs.at("INFO", "Subscribed");
    assert_eq!(subscribed.len(), 2, "{subscribed:?}");
    assert!(subscribed[0].contains("granted=2"), "{subscribed:?}");
    assert!(subscribed[0].contains("refused=1"), "{subscribed:?}");
    assert!(subscribed[0].contains("downgraded=1"), "{subscribed:?}");
    assert!(logs.with("secret-marker").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_different_refusal_on_a_reconnect_is_logged_again() {
    let logs = LogCapture::start();
    let mut session = three_filters(vec![
        connack(),
        suback_of(&ONE_REFUSED),
        transient("reset"),
        connack(),
        suback_of(&[None, None, Some(Qos::AtMostOnce)]),
        Step::Pending,
    ])
    .start()
    .await;

    session.take(5).await;

    assert_eq!(
        logs.at("WARN", "The broker refused a topic filter").len(),
        3
    );
}

#[tokio::test(start_paused = true)]
async fn every_filter_refused_ends_the_session() {
    let session = three_filters(vec![connack(), suback_of(&[None, None, None])])
        .start()
        .await;

    let summary = session.summary().await;

    assert_eq!(
        summary.end,
        SessionEnd::Failed("The broker refused every topic filter".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_suback_with_the_wrong_number_of_results_ends_the_session() {
    let session = three_filters(vec![connack(), suback(2)]).start().await;

    let summary = session.summary().await;

    assert_eq!(
        summary.end,
        SessionEnd::Failed(
            "The broker answered the subscription with 2 results for 3 topic filters".to_owned()
        )
    );
}

#[tokio::test(start_paused = true)]
async fn a_flood_of_subacks_emits_nothing_and_logs_one_line() {
    let logs = LogCapture::start();
    let mut steps = vec![connack(), suback(1)];
    steps.extend((0..10_000).map(|_| suback(1)));
    steps.push(Step::Pending);
    let mut session = Setup::new(steps).lossy().start().await;

    sleep_ms(5000).await;
    let events = session.queued();

    assert_eq!(names(&events), ["Connected", "Subscribed"]);
    assert_eq!(logs.at("DEBUG", "Ignored an unexpected SUBACK").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_suback_before_any_connack_and_during_an_outage_is_ignored() {
    let logs = LogCapture::start();
    let mut session = Setup::new(vec![
        suback(1),
        transient("refused"),
        suback(1),
        connack(),
        suback(1),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(3).await;

    assert_eq!(
        names(&events),
        ["ConnectionLost", "Connected", "Subscribed"]
    );
    assert_eq!(logs.at("DEBUG", "Ignored an unexpected SUBACK").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn packets_a_session_has_no_use_for_change_nothing() {
    let mut session = Setup::new(vec![
        connack(),
        suback(1),
        Step::Event(LinkEvent::DisconnectWritten),
        Step::Event(LinkEvent::PublishWritten),
        Step::Event(LinkEvent::PubAck),
        Step::Event(LinkEvent::PubComp),
        Step::Event(LinkEvent::Other),
        message("a/1", "still here"),
        Step::Pending,
    ])
    .start()
    .await;

    let events = session.take(3).await;

    assert_eq!(names(&events), ["Connected", "Subscribed", "Message"]);
}

#[tokio::test(start_paused = true)]
async fn a_filtered_message_is_stored_and_skipped_and_new_filters_apply_to_later_ones() {
    let logs = LogCapture::start();
    let mut setup = Setup::new(vec![
        connack(),
        suback(1),
        message("a/1", "keep this"),
        message("a/2", "drop this"),
        wait_ms(1000),
        message("a/3", "drop this too"),
        Step::Pending,
    ]);
    setup.initial_filters.text = TextFilter::keywords(["keep"]);
    let mut session = setup.start().await;

    let before = session.take(4).await;
    let update = SessionCommand::UpdateFilters(CaptureFilters {
        time: None,
        text: TextFilter::keywords(["drop", "zzz"]),
    });
    session.commands.send(update).await.unwrap();
    let after = session.next().await;
    session
        .commands
        .send(SessionCommand::UpdateFilters(CaptureFilters::default()))
        .await
        .unwrap();
    session.stop().await;
    let stored = session.sink.count();
    let summary = session.summary().await;

    assert_eq!(
        names(&before),
        ["Connected", "Subscribed", "Message", "Skipped"]
    );
    assert!(matches!(
        &before[3],
        SessionEvent::Skipped { topic, reason: SkipReason::Filtered, permit }
            if topic == "a/2" && permit.held_bytes() == 3
    ));
    assert_eq!(sequence_of(&after), 3);
    assert_eq!(stored, 3);
    assert_eq!(summary.stats.stored, 3);
    assert_eq!(summary.stats.filtered_out, 1);
    let applied = logs.at("INFO", "Applied new capture filters");
    assert_eq!(applied.len(), 2, "{applied:?}");
    assert!(applied[0].contains("text_mode=\"contains\""), "{applied:?}");
    assert!(applied[0].contains("rules=2"), "{applied:?}");
    assert!(!applied[0].contains("drop"), "{applied:?}");
    assert!(applied[1].contains("text_mode=\"none\""), "{applied:?}");
    assert!(applied[1].contains("rules=0"), "{applied:?}");
}

#[tokio::test(start_paused = true)]
async fn a_regex_filter_is_logged_as_one_rule() {
    let logs = LogCapture::start();
    let session = Setup::new(vec![connack(), suback(1), Step::Pending])
        .start()
        .await;
    let filters = CaptureFilters {
        time: None,
        text: Some(TextFilter::regex("secret-pattern").unwrap()),
    };

    session
        .commands
        .send(SessionCommand::UpdateFilters(filters))
        .await
        .unwrap();
    sleep_ms(10).await;

    let applied = logs.at("INFO", "Applied new capture filters");
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert!(applied[0].contains("text_mode=\"regex\""), "{applied:?}");
    assert!(applied[0].contains("rules=1"), "{applied:?}");
    assert!(!applied[0].contains("secret-pattern"), "{applied:?}");
}

#[tokio::test(start_paused = true)]
async fn a_store_failure_ends_the_session_and_shows_no_message() {
    let mut session = Setup::new(vec![connack(), suback(1), message("a/1", "one")])
        .start()
        .await;
    session.sink.fail_from_now();

    let mut events = Vec::new();
    while let Some(event) = session.events.recv().await {
        events.push(event);
    }
    let summary = session.summary().await;

    assert_eq!(names(&events), ["Connected", "Subscribed"]);
    assert_eq!(
        summary.end,
        SessionEnd::Failed("the disk is full".to_owned())
    );
    assert_eq!(summary.stats.received, 1);
    assert_eq!(summary.stats.stored, 0);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_runs_out_of_steps_fails_the_session_with_the_panic_text() {
    let session = Setup::new(vec![connack(), suback(1)]).start().await;

    let summary = session.summary().await;

    assert_eq!(
        summary.end,
        SessionEnd::Failed(
            "the broker connection task stopped unexpectedly: the scripted link ran out of steps"
                .to_owned()
        )
    );
}

#[tokio::test(start_paused = true)]
async fn a_link_that_refuses_the_subscribe_fails_the_session() {
    let setup = Setup::new(vec![connack(), Step::Pending]);
    let config = setup.config().await;
    let link = ScriptedLink::new(setup.steps);
    link.handle().fail_with(LinkError::Closed);
    let (_channels, run) = Session::build_with(config, MemorySink::starting_at(1), link);

    let summary = run.await.unwrap();

    assert_eq!(
        summary.end,
        SessionEnd::Failed("the broker connection closed".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_session_without_a_topic_filter_does_not_run() {
    let mut setup = Setup::new(Vec::new());
    setup.filters = Vec::new();
    let config = setup.config().await;
    let shown = format!("{config:?}");
    let link = ScriptedLink::new(Vec::new());
    let (_channels, run) = Session::build_with(config, MemorySink::starting_at(1), link);

    let error = run.await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "A session needs at least one topic filter"
    );
    assert!(shown.contains("subscriptions: 0"), "{shown}");
}

#[tokio::test(start_paused = true)]
async fn the_lifecycle_lines_carry_labels_and_counts_and_no_user_name() {
    let logs = LogCapture::start();
    let mut setup = Setup::new(vec![
        connack(),
        suback(1),
        message("topic-sentinel/1", "body-sentinel"),
        Step::Error(LinkError::Refused("gone".to_owned())),
    ]);
    setup.input.username = Some("alice-sentinel".to_owned());
    setup.input.password = Some(SecretString::from("hunter2-sentinel".to_owned()));
    let mut session = setup.start().await;

    session.take(3).await;
    let summary = session.summary().await;

    assert_eq!(summary.end, SessionEnd::Failed("gone".to_owned()));
    let connecting = logs.at("INFO", "Connecting to the broker");
    assert_eq!(connecting.len(), 1, "{connecting:?}");
    for field in [
        "host=\"localhost\"",
        "port=1883",
        "tls=\"off\"",
        "auth=\"user name and password\"",
        "client_id_source=\"generated\"",
        "filters=1",
    ] {
        assert!(connecting[0].contains(field), "{field}: {connecting:?}");
    }
    let connected = logs.at("INFO", "Connected to the broker");
    assert_eq!(connected.len(), 1, "{connected:?}");
    assert!(
        connected[0].contains("reconnect=false attempts=0"),
        "{connected:?}"
    );
    let ended = logs.at("INFO", "Session ended");
    assert_eq!(ended.len(), 1, "{ended:?}");
    for field in [
        "end=\"failed\"",
        "connections=1",
        "received=1",
        "stored=1",
        "filtered_out=0",
        "ui_dropped=0",
        "elapsed_ms=0",
    ] {
        assert!(ended[0].contains(field), "{field}: {ended:?}");
    }
    let failed = logs.at("WARN", "The session failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].contains("error=gone"), "{failed:?}");
    let stored = logs.at("TRACE", "Stored a message");
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert!(stored[0].contains("sequence=1 bytes=13"), "{stored:?}");
    for sentinel in [
        "alice-sentinel",
        "hunter2-sentinel",
        "topic-sentinel",
        "body-sentinel",
    ] {
        assert!(logs.with(sentinel).is_empty(), "{sentinel}");
    }
}

#[tokio::test(start_paused = true)]
async fn more_topics_than_the_cap_are_counted_together_and_said_once() {
    let logs = LogCapture::start();
    let mut steps = vec![connack(), suback(1)];
    steps.extend((0..1001).map(|index| message(&format!("t/{index}"), "x")));
    steps.push(Step::Pending);
    let session = Setup::new(steps).lossy().start().await;

    sleep_ms(3500).await;

    let stats = session.stats.borrow().clone();
    assert_eq!(stats.per_source.len(), 1000);
    assert_eq!(stats.untracked_source_events, 1);
    let lines = logs.at("INFO", "Per-topic statistics are full");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("cap=1000"), "{lines:?}");
}
