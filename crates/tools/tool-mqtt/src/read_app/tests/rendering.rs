//! The lines a read prints, its summary, and its exit.

use super::*;
use common_capture::stats::SourceStats;
use rstest::rstest;

/// Renders `events` in order; returns stdout, stderr, and the view.
fn rendered(events: Vec<SessionEvent>, payload_only: bool) -> (String, String, ReadView) {
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, payload_only);
    for event in events {
        view.render(event, &mut renderer).unwrap();
    }
    let (stdout, stderr) = renderer.into_parts();
    (text(stdout), text(stderr), view)
}

fn lost(error: &str, ever_connected: bool) -> SessionEvent {
    SessionEvent::ConnectionLost {
        error: error.to_owned(),
        retry_in: Duration::from_secs(1),
        ever_connected,
    }
}

fn connected(reconnect: bool, attempts: u32) -> SessionEvent {
    SessionEvent::Connected {
        reconnect,
        attempts,
    }
}

fn subscribed(granted: &[(&str, Qos)], refused: &[&str]) -> SessionEvent {
    SessionEvent::Subscribed {
        granted: granted
            .iter()
            .map(|(filter, qos)| (TopicFilter::parse(filter).unwrap(), *qos))
            .collect(),
        refused: refused
            .iter()
            .map(|filter| TopicFilter::parse(filter).unwrap())
            .collect(),
    }
}

#[test]
fn a_message_line_is_the_topic_a_tab_and_the_payload() {
    let message = stored("home/office/temp", b"{\"c\": 21.5}", 1);

    assert_eq!(
        output_line(&message, false),
        "home/office/temp\t{\"c\": 21.5}"
    );
    assert_eq!(output_line(&message, true), "{\"c\": 21.5}");
}

#[test]
fn a_message_line_escapes_the_topic_and_the_payload() {
    let body = "one\ttwo\nthree\r\u{1b}[2J\u{202e}";
    let message = stored("a\tb/\u{1b}[31m", body.as_bytes(), 1);

    let line = output_line(&message, false);

    assert_eq!(line.matches('\t').count(), 1, "{line:?}");
    for raw in ['\n', '\r', '\u{1b}', '\u{202e}'] {
        assert!(!line.contains(raw), "{line:?}");
    }
    assert!(
        line.starts_with("a\\tb/\\u{1b}[31m\tone\\ttwo\\nthree"),
        "{line:?}"
    );
}

#[test]
fn a_payload_that_is_not_utf8_is_shown_with_the_replacement_character_and_counted() {
    let event = SessionEvent::Message {
        message: Box::new(stored("a/b", &[b'o', b'k', 0xff], 1)),
        permit: ViewPermit::none(),
    };

    let (stdout, _, view) = rendered(vec![event, message_event("a/b", "fine")], true);

    assert_eq!(stdout, "ok\u{fffd}\nfine\n");
    assert_eq!(view.printed, Printed { shown: 2, lossy: 1 });
}

#[test]
fn a_filtered_message_prints_nothing() {
    let event = SessionEvent::Skipped {
        topic: "a/b".to_owned(),
        reason: mqtt_core::session::SkipReason::Filtered,
        permit: ViewPermit::none(),
    };

    let (stdout, stderr, view) = rendered(vec![event], false);

    assert_eq!(stdout, "");
    assert_eq!(stderr, "");
    assert_eq!(view.printed, Printed::default());
}

#[test]
fn the_first_connection_prints_no_notice() {
    let (stdout, stderr, _) = rendered(vec![connected(false, 0)], false);

    assert_eq!(stdout, "");
    assert_eq!(stderr, "");
}

#[rstest]
#[case::one_attempt(1, "Reconnected after 1 attempt; subscribing again")]
#[case::several_attempts(4, "Reconnected after 4 attempts; subscribing again")]
fn a_reconnect_says_how_many_attempts_it_took(#[case] attempts: u32, #[case] expected: &str) {
    let (_, stderr, _) = rendered(vec![connected(true, attempts)], false);

    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn a_subscription_result_names_each_granted_and_each_refused_filter() {
    let event = subscribed(
        &[("a/#", Qos::AtMostOnce), ("b/+", Qos::AtLeastOnce)],
        &["secret/#"],
    );

    let (stdout, stderr, _) = rendered(vec![event], false);

    assert_eq!(stdout, "");
    assert!(stderr.contains("Subscribed: a/# (QoS 0)"), "{stderr}");
    assert!(stderr.contains("Subscribed: b/+ (QoS 1)"), "{stderr}");
    assert!(stderr.contains("The broker refused secret/#"), "{stderr}");
}

#[test]
fn an_unchanged_subscription_result_prints_once_and_a_changed_one_again() {
    let same = || subscribed(&[("a/#", Qos::AtMostOnce)], &[]);
    let changed = subscribed(&[("a/#", Qos::AtLeastOnce)], &[]);

    let (_, stderr, _) = rendered(vec![same(), connected(true, 1), same(), changed], false);

    assert_eq!(stderr.matches("Subscribed: a/# (QoS 0)").count(), 1);
    assert_eq!(stderr.matches("Subscribed: a/# (QoS 1)").count(), 1);
}

#[test]
fn a_failed_first_connection_names_the_broker_and_the_reason() {
    let (_, stderr, _) = rendered(vec![lost("connection refused", false)], false);

    assert!(
        stderr.contains(
            "Could not connect to localhost:1883: connection refused; retrying (Ctrl-C to stop)"
        ),
        "{stderr}"
    );
}

#[test]
fn a_lost_connection_says_it_reconnects() {
    let (_, stderr, _) = rendered(vec![lost("reset by peer", true)], false);

    assert!(
        stderr.contains("Connection lost: reset by peer; reconnecting"),
        "{stderr}"
    );
}

#[test]
fn a_repeated_connection_error_prints_once_until_the_error_changes() {
    let events = vec![
        lost("refused", false),
        lost("refused", false),
        lost("refused", false),
        lost("timed out", false),
        lost("refused", false),
    ];

    let (_, stderr, _) = rendered(events, false);

    assert_eq!(stderr.matches(": refused; retrying").count(), 2, "{stderr}");
    assert_eq!(stderr.matches(": timed out; retrying").count(), 1);
}

#[test]
fn the_same_error_prints_again_after_a_connection_in_between() {
    let events = vec![lost("reset", true), connected(true, 1), lost("reset", true)];

    let (_, stderr, _) = rendered(events, false);

    assert_eq!(stderr.matches("Connection lost: reset").count(), 2);
}

#[test]
fn a_connection_error_is_escaped() {
    let (_, stderr, _) = rendered(vec![lost("bad \u{1b}[2J reason", false)], false);

    assert!(stderr.contains("bad \\u{1b}[2J reason"), "{stderr:?}");
}

#[rstest]
#[case::generated_id(false, false)]
#[case::typed_id(true, true)]
fn an_unstable_connection_names_its_likely_causes(
    #[case] typed_client_id: bool,
    #[case] names_the_client_id: bool,
) {
    let event = SessionEvent::Unstable {
        drops: 3,
        typed_client_id,
    };

    let (_, stderr, _) = rendered(vec![event], false);

    assert!(
        stderr.contains(
            "The broker closes the connection soon after it opens (3 times); a refused \
             subscription can cause this"
        ),
        "{stderr}"
    );
    assert_eq!(
        stderr.contains("another client using the same client id"),
        names_the_client_id
    );
}

#[tokio::test]
async fn the_connecting_notice_names_the_broker_tls_and_the_user() {
    let anonymous = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
    let signed_in = BrokerTarget::resolve(TargetInput {
        host: Some("broker.example".to_owned()),
        username: Some("a\u{1b}na".to_owned()),
        tls: mqtt_core::connection::TlsChoice::SystemRoots,
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert_eq!(
        connecting_notice(&anonymous),
        "Connecting to localhost:1883 (TLS off, anonymous)..."
    );
    assert_eq!(
        connecting_notice(&signed_in),
        "Connecting to broker.example:8883 (TLS on, user a\\u{1b}na)..."
    );
}

fn stats(topics: &[(&str, u64)]) -> StatsSnapshot {
    let received = topics.iter().map(|(_, count)| count).sum();
    StatsSnapshot {
        received,
        stored: received,
        per_source: topics
            .iter()
            .map(|(topic, count)| {
                (
                    (*topic).to_owned(),
                    SourceStats {
                        received: *count,
                        ..SourceStats::default()
                    },
                )
            })
            .collect(),
        elapsed: Duration::from_secs(4),
        average_rate: 2.5,
        peak_rate: 7.0,
        ..StatsSnapshot::default()
    }
}

#[test]
fn the_summary_of_a_stopped_read_shows_the_counts_the_rates_and_the_topics() {
    let mut summary = summary(SessionEnd::Stopped, 1);
    summary.stats = stats(&[("a/b", 3), ("a/c", 7)]);
    summary.stats.filtered_out = 4;
    let printed = Printed { shown: 6, lossy: 0 };

    let lines = summary_lines(&summary, ADDRESS, &printed, None);

    assert_eq!(
        lines,
        [
            "Read ended: stopped",
            "Received: 10 | Stored: 10 | Filtered out: 4 | Shown: 6",
            "Average rate: 2.50 msg/s | Peak rate: 7.00 msg/s | Elapsed: 00:00:04.000",
            "Topics: 2 distinct (top 5: a/c 7, a/b 3)",
        ]
    );
}

#[test]
fn a_read_that_never_connected_says_so_with_its_last_error() {
    let mut never = summary(SessionEnd::Stopped, 0);
    never.last_error = Some("connection \u{1b}refused".to_owned());
    let silent = summary(SessionEnd::Stopped, 0);

    let with_error = summary_lines(&never, ADDRESS, &Printed::default(), None);
    let without = summary_lines(&silent, ADDRESS, &Printed::default(), None);

    assert_eq!(
        with_error[0],
        "Read ended: stopped before connecting to localhost:1883 (last error: connection \
         \\u{1b}refused)"
    );
    assert_eq!(
        without[0],
        "Read ended: stopped before connecting to localhost:1883"
    );
    assert_eq!(without[3], "Topics: 0 distinct");
}

#[test]
fn a_failed_read_shows_its_reason_once() {
    let connected = summary(SessionEnd::Failed("the disk is full".to_owned()), 2);
    let mut never = summary(
        SessionEnd::Failed("bad user name or password".to_owned()),
        0,
    );
    never.last_error = Some("bad user name or password".to_owned());

    let connected = summary_lines(&connected, ADDRESS, &Printed::default(), None).join("\n");
    let never = summary_lines(&never, ADDRESS, &Printed::default(), None).join("\n");

    assert!(
        connected.starts_with("Read ended: failed: the disk is full\n"),
        "{connected}"
    );
    assert!(
        never.starts_with(
            "Read ended: failed: Could not connect to localhost:1883: bad user name or password\n"
        ),
        "{never}"
    );
    assert_eq!(never.matches("bad user name or password").count(), 1);
}

#[test]
fn the_summary_counts_payloads_that_were_not_utf8_and_the_at_end_files() {
    let printed = Printed { shown: 9, lossy: 2 };
    let outcome = ExportOutcome {
        exported: 8,
        failed: 1,
        ..ExportOutcome::default()
    };

    let lines = summary_lines(
        &summary(SessionEnd::Stopped, 1),
        ADDRESS,
        &printed,
        Some(&outcome),
    );

    assert_eq!(lines[4], "Not valid UTF-8 (shown with U+FFFD): 2");
    assert_eq!(lines[5], "Message files written at the end: 8, failed: 1");
}

#[rstest]
#[case::one(1, "once")]
#[case::several(3, "3 times")]
fn the_summary_says_how_often_the_connection_dropped(#[case] drops: u32, #[case] times: &str) {
    let mut summary = summary(SessionEnd::Stopped, 1);
    summary.drops = drops;

    let lines = summary_lines(&summary, ADDRESS, &Printed::default(), None);

    assert_eq!(
        lines[4],
        format!(
            "The connection dropped {times}; messages published while it was down are possibly \
             not in the archive."
        )
    );
}

#[test]
fn the_topics_line_names_the_five_busiest_topics_with_ties_in_name_order() {
    let stats = stats(&[
        ("f", 1),
        ("e", 5),
        ("d", 5),
        ("c", 9),
        ("b", 2),
        ("a\u{1b}", 3),
        ("g", 1),
    ]);

    assert_eq!(
        topics_line(&stats),
        "Topics: 7 distinct (top 5: c 9, d 5, e 5, a\\u{1b} 3, b 2)"
    );
}

#[test]
fn the_topics_line_says_when_later_topics_were_counted_together() {
    let mut stats = stats(&[("a", 4)]);
    stats.untracked_source_events = 12;

    assert_eq!(
        topics_line(&stats),
        "Topics: 1,000+ distinct (12 messages from later topics; top 5: a 4)"
    );
}

fn loop_end(end: SessionEnd, cause: Option<StopCause>) -> LoopEnd {
    LoopEnd {
        session: Ok(summary(end, 1)),
        cause,
    }
}

fn written(failed: u64) -> anyhow::Result<Option<ExportOutcome>> {
    Ok(Some(ExportOutcome {
        exported: 3,
        failed,
        ..ExportOutcome::default()
    }))
}

#[rstest]
#[case::ctrl_c(Some(StopCause::Interrupted))]
#[case::stdout_closed(Some(StopCause::OutputClosed))]
#[case::no_cause(None)]
fn a_read_that_stopped_is_a_success(#[case] cause: Option<StopCause>) {
    let exit = read_exit(loop_end(SessionEnd::Stopped, cause), written(0), Ok(())).unwrap();

    assert_eq!(exit, Exit::Success);
}

#[rstest]
#[case::by_itself(None)]
#[case::while_ctrl_c_stopped_it(Some(StopCause::Interrupted))]
#[case::while_a_closed_stdout_stopped_it(Some(StopCause::OutputClosed))]
fn a_failed_session_is_a_failure_with_no_second_error_text(#[case] cause: Option<StopCause>) {
    let ended = loop_end(SessionEnd::Failed("the disk is full".to_owned()), cause);

    let exit = read_exit(ended, written(0), Ok(())).unwrap();

    assert_eq!(exit, Exit::Failed);
}

#[test]
fn interrupted_at_end_writes_exit_as_interrupted() {
    let ended = loop_end(SessionEnd::Stopped, Some(StopCause::Interrupted));

    let exit = read_exit(ended, Ok(None), Ok(())).unwrap();

    assert_eq!(exit, Exit::Interrupted);
}

#[test]
fn a_failed_session_wins_over_interrupted_at_end_writes() {
    let ended = loop_end(SessionEnd::Failed("lost".to_owned()), None);

    let exit = read_exit(ended, Ok(None), Ok(())).unwrap();

    assert_eq!(exit, Exit::Failed);
}

#[test]
fn a_failed_stdout_write_is_the_error() {
    let cause = StopCause::OutputFailed(anyhow!("no space left"));

    let error = read_exit(
        loop_end(SessionEnd::Stopped, Some(cause)),
        written(0),
        Ok(()),
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "no space left");
}

#[test]
fn message_files_that_failed_are_an_error_that_names_export() {
    let error = read_exit(loop_end(SessionEnd::Stopped, None), written(2), Ok(())).unwrap_err();

    assert_eq!(
        error.to_string(),
        "2 message file(s) could not be written; they are in the archive, and mqtt export can \
         write them"
    );
}

#[test]
fn at_end_writes_that_could_not_run_are_an_error() {
    let error = read_exit(
        loop_end(SessionEnd::Stopped, None),
        Err(anyhow!("the writer is gone")),
        Ok(()),
    )
    .unwrap_err();

    assert_eq!(
        format!("{error:#}"),
        "Failed to write the at-end message files: the writer is gone"
    );
}

#[test]
fn a_session_that_could_not_run_is_the_error() {
    let ended = LoopEnd {
        session: Err(anyhow!("no topic filter")),
        cause: None,
    };

    let error = read_exit(ended, written(0), Ok(())).unwrap_err();

    assert_eq!(error.to_string(), "no topic filter");
}

#[test]
fn an_archive_that_did_not_close_is_an_error() {
    let error = read_exit(
        loop_end(SessionEnd::Stopped, None),
        written(0),
        Err(anyhow!("locked")),
    )
    .unwrap_err();

    assert_eq!(format!("{error:#}"), "Failed to close the archive: locked");
}

#[test]
fn several_errors_are_reported_together() {
    let cause = StopCause::OutputFailed(anyhow!("no space left"));

    let error = read_exit(
        loop_end(SessionEnd::Failed("lost".to_owned()), Some(cause)),
        written(1),
        Err(anyhow!("locked")),
    )
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        "no space left; 1 message file(s) could not be written; they are in the archive, and \
         mqtt export can write them; Failed to close the archive: locked"
    );
}
