use super::*;
use crate::test_fixtures::Fixture;
use common_capture::pacing::Pacing;
use mqtt_core::connection::{TargetInput, Topic};
use mqtt_core::link::LinkEvent;
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::publisher::{PublishBody, PublishPlan, publish_with};
use rstest::rstest;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const CONNACK: Step = Step::Event(LinkEvent::ConnAck {
    session_present: false,
});
const WRITTEN: Step = Step::Event(LinkEvent::PublishWritten);
const PUBACK: Step = Step::Event(LinkEvent::PubAck);
const DISCONNECTED: Step = Step::Event(LinkEvent::DisconnectWritten);

fn wait_s(seconds: u64) -> Step {
    Step::Wait(Duration::from_secs(seconds))
}

fn plan(count: u64, pacing: Pacing) -> PublishPlan {
    let body = PublishBody::Fixed(b"x".to_vec());
    let topic = Topic::parse("a/b").unwrap();
    PublishPlan::new(topic, body, count, pacing, Qos::AtLeastOnce, false).unwrap()
}

type TestView = ProgressView<Vec<u8>, Vec<u8>>;

fn view(requested: u64) -> TestView {
    view_on(false, requested)
}

/// A view whose progress line and notices go to a terminal, or to a file or a pipe.
fn view_on(terminal: bool, requested: u64) -> TestView {
    ProgressView::new(
        ExportProgressLine::new(Vec::new(), terminal),
        Vec::new(),
        terminal,
        requested,
    )
}

/// Publishes `plan` over a link that plays `steps`, showing the run in a view; returns the
/// summary and the notices the view printed.
async fn shown_run(
    steps: Vec<Step>,
    plan: &PublishPlan,
    requested: u64,
) -> (PublishSummary, String) {
    let mut view = view(requested);
    let summary = publish_with(
        ScriptedLink::new(steps),
        plan,
        &AtomicBool::new(false),
        |report| view.report(report, Instant::now()),
    )
    .await;
    view.finish();
    let notices = String::from_utf8(view.into_notices()).unwrap();
    (summary, notices)
}

fn report(sent: u64, confirmed: u64, stalled: bool) -> PublishProgress {
    PublishProgress {
        queued: sent,
        sent,
        confirmed,
        elapsed: Duration::from_secs(2),
        stalled,
    }
}

#[tokio::test(start_paused = true)]
async fn a_paced_run_whose_confirmations_arrive_prints_no_stall_notice() {
    let mut steps = vec![CONNACK];
    for _ in 0..4 {
        steps.extend([WRITTEN, wait_s(1), PUBACK, wait_s(49)]);
    }
    steps.extend([DISCONNECTED, Step::Pending]);
    let pacing = Pacing::interval(Duration::from_secs(50)).unwrap();

    let (summary, notices) = shown_run(steps, &plan(4, pacing), 4).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert!(summary.elapsed >= Duration::from_secs(150));
    assert_eq!(notices, "");
}

#[tokio::test(start_paused = true)]
async fn a_confirmation_that_never_arrives_prints_the_stall_notice_once() {
    let steps = vec![CONNACK, WRITTEN, Step::Pending];

    let (summary, notices) = shown_run(steps, &plan(1, Pacing::batched()), 1).await;

    assert!(matches!(summary.end, PublishEnd::Failed(_)));
    assert_eq!((summary.sent, summary.confirmed), (1, 0));
    assert_eq!(notices.matches(STALLED).count(), 1, "{notices}");
}

#[test]
fn the_stall_notice_prints_again_for_a_later_stall() {
    let mut view = view(3);
    let now = Instant::now();

    for stalled in [false, true, true, false, true] {
        view.report(&report(1, 0, stalled), now);
    }

    let notices = String::from_utf8(view.into_notices()).unwrap();
    assert_eq!(notices.matches(STALLED).count(), 2, "{notices}");
}

#[rstest]
#[case::a_terminal(true)]
#[case::a_file_or_a_pipe(false)]
fn the_stall_notice_has_a_color_only_on_a_terminal(#[case] terminal: bool) {
    let mut view = view_on(terminal, 1);

    view.report(&report(1, 0, true), Instant::now());

    let notices = String::from_utf8(view.into_notices()).unwrap();
    assert!(notices.contains(STALLED), "{notices:?}");
    assert_eq!(notices.contains('\u{1b}'), terminal, "{notices:?}");
}

#[test]
fn the_progress_line_is_redrawn_at_most_every_250_ms() {
    let mut view = view_on(true, 3);
    let start = Instant::now();

    view.report(&report(1, 0, false), start);
    view.report(&report(2, 1, false), start + Duration::from_millis(100));
    view.report(&report(3, 3, false), start + Duration::from_millis(300));
    view.finish();

    let drawn = String::from_utf8(view.line.into_inner()).unwrap();
    assert!(drawn.contains("Published: 1/3 | Confirmed: 0"), "{drawn:?}");
    assert!(!drawn.contains("Published: 2/3"), "{drawn:?}");
    assert!(drawn.contains("Published: 3/3 | Confirmed: 3"), "{drawn:?}");
    assert!(drawn.ends_with("\u{1b}[1G\u{1b}[2K"), "{drawn:?}");
}

#[test]
fn the_progress_line_shows_the_counts_the_rate_and_the_runtime() {
    let line = progress_line(&report(4, 3, false), 10);

    assert_eq!(
        line,
        "Published: 4/10 | Confirmed: 3 | Rate: 2.00 msg/s | Runtime: 00:00:02.000"
    );
}

#[tokio::test(start_paused = true)]
async fn a_run_stopped_while_it_waits_for_confirmations_keeps_its_counts() {
    let steps = vec![CONNACK, WRITTEN, WRITTEN, WRITTEN, PUBACK, Step::Pending];
    let plan = plan(3, Pacing::batched());
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let stop = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        flag.store(true, Ordering::Relaxed);
    });

    let summary = publish_with(ScriptedLink::new(steps), &plan, &cancel, |_| {}).await;
    stop.await.unwrap();
    let block = summary_block(&summary, 3, Qos::AtLeastOnce);

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert!(
        block.starts_with("Publish ended: stopped\nPublished: 3 of 3 | Confirmed: 1 | Elapsed: "),
        "{block}"
    );
    assert_eq!(
        publish_outcome(summary.end).unwrap(),
        RunOutcome::Interrupted
    );
}

fn summary(sent: u64, confirmed: u64, end: PublishEnd) -> PublishSummary {
    PublishSummary {
        sent,
        confirmed,
        elapsed: Duration::from_secs(2),
        end,
    }
}

#[test]
fn the_summary_of_a_completed_run() {
    let block = summary_block(&summary(5, 5, PublishEnd::Completed), 5, Qos::ExactlyOnce);

    assert_eq!(
        block,
        "Publish ended: completed\n\
         Published: 5 of 5 | Confirmed: 5 | Elapsed: 00:00:02.000 | Rate: 2.50 msg/s\n"
    );
}

#[test]
fn the_summary_at_qos_0_says_what_confirmed_means() {
    let block = summary_block(&summary(5, 5, PublishEnd::Completed), 5, Qos::AtMostOnce);

    assert!(
        block.contains("Confirmed: 5 (QoS 0: written, not acknowledged) | Elapsed"),
        "{block}"
    );
}

#[test]
fn the_summary_of_a_failed_run_shows_the_escaped_reason_and_the_partial_counts() {
    let end = PublishEnd::Failed("the broker \u{1b}[2J closed the connection".to_owned());

    let block = summary_block(&summary(3, 1, end), 5, Qos::AtLeastOnce);

    assert!(
        block.starts_with(
            "Publish ended: failed: the broker \\u{1b}[2J closed the connection\n\
             Published: 3 of 5 | Confirmed: 1 | "
        ),
        "{block:?}"
    );
}

#[rstest]
#[case::completed(PublishEnd::Completed, RunOutcome::Completed)]
#[case::cancelled(PublishEnd::Cancelled, RunOutcome::Interrupted)]
fn a_run_that_did_not_fail_maps_to_its_outcome(
    #[case] end: PublishEnd,
    #[case] expected: RunOutcome,
) {
    assert_eq!(publish_outcome(end).unwrap(), expected);
}

#[test]
fn a_failed_run_is_an_error_with_its_reason() {
    let error = publish_outcome(PublishEnd::Failed("no confirmation".to_owned())).unwrap_err();

    assert_eq!(error.to_string(), "The publish failed: no confirmation");
}

#[tokio::test]
async fn the_destination_notice_names_the_topic_the_broker_the_qos_and_retain() {
    let fixture = Fixture::new();
    let job = fixture
        .publish(&["mqtt", "publish", "-t", "a/\u{1b}b", "-m", "x", "--retain"])
        .await;
    let target = BrokerTarget::resolve(TargetInput::default()).await.unwrap();

    assert_eq!(
        destination_notice(&job, &target),
        "Publishing to a/\\u{1b}b on localhost:1883 (QoS 1, retain on)"
    );
}
