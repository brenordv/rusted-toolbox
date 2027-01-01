//! Publish runs over a scripted link, all on a paused clock.

use super::*;
use crate::connection::{
    MAX_INCOMING_PACKET_BYTES, MAX_OUTGOING_PACKET_BYTES, MAX_TOPIC_BYTES, TargetInput,
};
use crate::link::scripted::{Request, ScriptedLink, ScriptedRequests, Step};
use crate::link::{LinkError, LinkEvent};
use crate::session::STOP_GRACE;
use common_capture::pacing::MAX_SEND_COUNT;
use common_cli::test_log::LogCapture;
use rstest::rstest;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const CONNACK: Step = Step::Event(LinkEvent::ConnAck {
    session_present: false,
});
const WRITTEN: Step = Step::Event(LinkEvent::PublishWritten);
const PUBACK: Step = Step::Event(LinkEvent::PubAck);
const PUBCOMP: Step = Step::Event(LinkEvent::PubComp);
const DISCONNECTED: Step = Step::Event(LinkEvent::DisconnectWritten);

const STALL_LINE: &str = "No confirmation from the broker for 30 s; still waiting";
const FAILED_LINE: &str = "Publish run failed";

fn wait_ms(millis: u64) -> Step {
    Step::Wait(Duration::from_millis(millis))
}

async fn sleep_ms(millis: u64) {
    tokio::time::sleep(Duration::from_millis(millis)).await;
}

fn topic() -> Topic {
    Topic::parse("topic-sentinel/x").unwrap()
}

fn fixed(count: u64, pacing: Pacing, qos: Qos) -> PublishPlan {
    let body = PublishBody::Fixed(b"body-sentinel".to_vec());
    PublishPlan::new(topic(), body, count, pacing, qos, false).unwrap()
}

fn every(millis: u64) -> Pacing {
    Pacing::interval(Duration::from_millis(millis)).unwrap()
}

/// A finished run: its summary, every progress report, and the link's record.
struct Outcome {
    summary: PublishSummary,
    progress: Vec<PublishProgress>,
    link: ScriptedRequests,
}

/// Runs `plan` to its end with a cancel flag that is never set.
async fn run_plan(steps: Vec<Step>, plan: &PublishPlan) -> Outcome {
    let link = ScriptedLink::new(steps);
    let requests = link.handle();
    let mut progress = Vec::new();
    let summary = publish_with(link, plan, &AtomicBool::new(false), |report| {
        progress.push(report.clone());
    })
    .await;
    Outcome {
        summary,
        progress,
        link: requests,
    }
}

/// A run in its own task, with the flag that cancels it.
struct Spawned {
    run: JoinHandle<PublishSummary>,
    cancel: Arc<AtomicBool>,
    link: ScriptedRequests,
}

fn spawn_plan(steps: Vec<Step>, plan: PublishPlan) -> Spawned {
    let link = ScriptedLink::new(steps);
    let requests = link.handle();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let run = tokio::spawn(async move { publish_with(link, &plan, &flag, |_| {}).await });
    Spawned {
        run,
        cancel,
        link: requests,
    }
}

#[tokio::test(start_paused = true)]
async fn five_publications_at_qos_1_complete_after_the_fifth_puback() {
    let mut steps = vec![CONNACK];
    for _ in 0..5 {
        steps.extend([WRITTEN, PUBACK]);
    }
    steps.extend([DISCONNECTED, Step::Pending]);

    let outcome = run_plan(steps, &fixed(5, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!(outcome.summary.sent, 5);
    assert_eq!(outcome.summary.confirmed, 5);
    let published = outcome.link.publishes();
    assert_eq!(published.len(), 5);
    assert!(published.iter().all(|publication| {
        publication.topic == "topic-sentinel/x"
            && publication.payload == b"body-sentinel"
            && publication.qos == Qos::AtLeastOnce
            && !publication.retain
    }));
    assert_eq!(outcome.link.disconnects(), 1);
    assert_eq!(outcome.progress.len(), 10);
    let last = outcome.progress.last().unwrap();
    assert_eq!((last.queued, last.sent, last.confirmed), (5, 5, 5));
    assert!(outcome.progress.iter().all(|report| !report.stalled));
}

#[tokio::test(start_paused = true)]
async fn qos_0_counts_a_write_as_its_confirmation() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        WRITTEN,
        WRITTEN,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &fixed(3, Pacing::batched(), Qos::AtMostOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!((outcome.summary.sent, outcome.summary.confirmed), (3, 3));
    assert_eq!(outcome.progress.len(), 3);
}

#[rstest]
#[case::qos_2_waits_for_pubcomp(Qos::ExactlyOnce, PUBACK, PUBCOMP)]
#[case::qos_1_waits_for_puback(Qos::AtLeastOnce, PUBCOMP, PUBACK)]
#[tokio::test(start_paused = true)]
async fn only_the_confirmation_of_the_plans_qos_counts(
    #[case] qos: Qos,
    #[case] other: Step,
    #[case] confirmation: Step,
) {
    let steps = vec![
        CONNACK,
        WRITTEN,
        other,
        wait_ms(1000),
        confirmation,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &fixed(1, Pacing::batched(), qos)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!(outcome.summary.confirmed, 1);
    assert_eq!(outcome.progress.len(), 2);
    assert_eq!(outcome.progress[0].confirmed, 0);
    assert_eq!(outcome.progress[1].elapsed, Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn paced_publications_start_one_interval_apart() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        wait_ms(100),
        WRITTEN,
        wait_ms(100),
        WRITTEN,
        wait_ms(1),
        DISCONNECTED,
        Step::Pending,
    ];
    let spawned = spawn_plan(steps, fixed(3, every(100), Qos::AtMostOnce));

    let mut queued = Vec::new();
    for _ in 0..3 {
        sleep_ms(50).await;
        queued.push(spawned.link.publish_count());
        sleep_ms(50).await;
    }
    let summary = spawned.run.await.unwrap();

    assert_eq!(queued, [1, 2, 3]);
    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!(summary.elapsed, Duration::from_millis(201));
}

#[tokio::test(start_paused = true)]
async fn a_cancel_during_the_pace_wait_ends_with_the_counts_so_far() {
    let steps = vec![CONNACK, WRITTEN, Step::Pending];
    let spawned = spawn_plan(steps, fixed(3, every(1000), Qos::AtMostOnce));
    let started = Instant::now();

    sleep_ms(250).await;
    spawned.cancel.store(true, Ordering::Relaxed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert_eq!((summary.sent, summary.confirmed), (1, 1));
    assert_eq!(spawned.link.publish_count(), 1);
    assert_eq!(spawned.link.disconnects(), 1);
    assert_eq!(started.elapsed(), Duration::from_millis(300) + STOP_GRACE);
}

#[tokio::test(start_paused = true)]
async fn a_paced_run_whose_pubacks_arrive_inside_the_interval_completes() {
    let mut steps = vec![CONNACK];
    for _ in 0..3 {
        steps.extend([WRITTEN, wait_ms(10), PUBACK, wait_ms(90)]);
    }
    steps.extend([DISCONNECTED, Step::Pending]);

    let outcome = run_plan(steps, &fixed(3, every(100), Qos::AtLeastOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!((outcome.summary.sent, outcome.summary.confirmed), (3, 3));
    assert_eq!(outcome.summary.elapsed, Duration::from_millis(300));
}

#[tokio::test(start_paused = true)]
async fn a_qos_0_write_that_lands_after_the_last_queue_completes() {
    let steps = vec![
        CONNACK,
        wait_ms(50),
        WRITTEN,
        WRITTEN,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &fixed(2, Pacing::batched(), Qos::AtMostOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!(outcome.summary.confirmed, 2);
}

#[tokio::test(start_paused = true)]
async fn a_puback_that_never_arrives_warns_at_30_s_and_fails_at_120_s() {
    let logs = LogCapture::start();
    let steps = vec![CONNACK, WRITTEN, Step::Pending];

    let outcome = run_plan(steps, &fixed(1, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed(
            "The broker confirmed 0 of 1 publications and nothing more for 2 minutes; the rest \
             may or may not have arrived"
                .to_owned()
        )
    );
    assert_eq!(outcome.summary.elapsed, ACK_DEADLINE);
    assert_eq!(outcome.progress.len(), 2);
    assert!(!outcome.progress[0].stalled);
    assert!(outcome.progress[1].stalled);
    assert_eq!(outcome.progress[1].elapsed, ACK_STALL_WARN);
    let stalled = logs.at("INFO", STALL_LINE);
    assert_eq!(stalled.len(), 1, "{stalled:?}");
    assert!(
        stalled[0].contains("sent=1 confirmed=0 waited_ms=30000"),
        "{stalled:?}"
    );
    let failed = logs.at("INFO", FAILED_LINE);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(failed[0].contains("sent=1 confirmed=0"), "{failed:?}");
    assert_eq!(outcome.link.disconnects(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_late_puback_clears_the_stall() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        wait_ms(40_000),
        PUBACK,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &fixed(1, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    let stalled: Vec<bool> = outcome
        .progress
        .iter()
        .map(|report| report.stalled)
        .collect();
    assert_eq!(stalled, [false, true, false]);
}

#[tokio::test(start_paused = true)]
async fn a_long_pace_interval_is_not_a_stall() {
    let logs = LogCapture::start();
    let steps = vec![
        CONNACK,
        WRITTEN,
        wait_ms(1000),
        PUBACK,
        wait_ms(149_000),
        WRITTEN,
        wait_ms(1000),
        PUBACK,
        wait_ms(149_000),
        WRITTEN,
        wait_ms(1000),
        PUBACK,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &fixed(3, every(150_000), Qos::AtLeastOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    assert_eq!(outcome.summary.confirmed, 3);
    assert_eq!(outcome.summary.elapsed, Duration::from_secs(301));
    assert!(outcome.progress.iter().all(|report| !report.stalled));
    assert!(logs.with(STALL_LINE).is_empty());
    assert!(logs.with(FAILED_LINE).is_empty());
    assert!(logs.at("WARN", "").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_link_that_runs_out_of_steps_fails_the_run() {
    let steps = vec![CONNACK, WRITTEN];

    let outcome = run_plan(steps, &fixed(2, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed(
            "the broker connection task stopped unexpectedly: the scripted link ran out of steps"
                .to_owned()
        )
    );
    assert_eq!(outcome.summary.sent, 1);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_while_draining_keeps_the_counts_and_ignores_a_later_puback() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        WRITTEN,
        PUBACK,
        wait_ms(1000),
        PUBACK,
        wait_ms(500),
        DISCONNECTED,
        Step::Pending,
    ];
    let spawned = spawn_plan(steps, fixed(2, Pacing::batched(), Qos::AtLeastOnce));
    let started = Instant::now();

    sleep_ms(450).await;
    spawned.cancel.store(true, Ordering::Relaxed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert_eq!((summary.sent, summary.confirmed), (2, 1));
    assert_eq!(summary.elapsed, Duration::from_millis(1500));
    assert_eq!(started.elapsed(), Duration::from_millis(1500));
    assert_eq!(spawned.link.disconnects(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_before_the_connack_ends_at_once_without_a_disconnect() {
    let link = ScriptedLink::new([Step::Pending]);
    let requests = link.handle();
    let plan = fixed(1, Pacing::batched(), Qos::AtLeastOnce);

    let summary = publish_with(link, &plan, &AtomicBool::new(true), |_| {}).await;

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert_eq!(summary.elapsed, Duration::ZERO);
    assert_eq!(requests.disconnects(), 0);
    assert_eq!(requests.publish_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_disconnect_of_a_cancel_is_retried_when_it_finds_no_room() {
    let steps = vec![CONNACK, wait_ms(500), PUBACK, Step::Pending];
    let spawned = spawn_plan(steps, fixed(1, Pacing::batched(), Qos::AtLeastOnce));
    spawned.link.answer_full(Request::Disconnect, 1);
    sleep_ms(50).await;

    spawned.cancel.store(true, Ordering::Relaxed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert_eq!(summary.confirmed, 0);
    assert_eq!(spawned.link.calls(Request::Disconnect), 2);
    assert_eq!(spawned.link.disconnects(), 1);
}

#[rstest]
#[case::the_link_fails(None, Duration::from_millis(100))]
#[case::a_connection_error(
    Some(Step::Error(LinkError::Transient("reset".to_owned()))),
    Duration::from_millis(600)
)]
#[tokio::test(start_paused = true)]
async fn a_cancel_does_not_wait_for_a_disconnect_that_cannot_be_written(
    #[case] error: Option<Step>,
    #[case] ends_after: Duration,
) {
    let mut steps = vec![CONNACK, wait_ms(600)];
    let fail_requests = error.is_none();
    steps.extend(error);
    steps.push(Step::Pending);
    let spawned = spawn_plan(steps, fixed(1, Pacing::batched(), Qos::AtLeastOnce));
    let started = Instant::now();
    sleep_ms(50).await;
    if fail_requests {
        spawned.link.fail_with(LinkError::Closed);
    }

    spawned.cancel.store(true, Ordering::Relaxed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert_eq!(started.elapsed(), ends_after);
}

#[tokio::test(start_paused = true)]
async fn at_most_the_in_flight_window_is_outstanding() {
    let spawned = spawn_plan(
        vec![CONNACK, Step::Pending],
        fixed(150, Pacing::batched(), Qos::AtLeastOnce),
    );

    sleep_ms(500).await;
    let outstanding = spawned.link.publish_count();
    spawned.cancel.store(true, Ordering::Relaxed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(outstanding, IN_FLIGHT);
    assert_eq!(summary.end, PublishEnd::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn a_publish_that_finds_no_room_is_retried_after_the_next_pump_item() {
    let steps = vec![
        CONNACK,
        wait_ms(100),
        Step::Event(LinkEvent::Other),
        WRITTEN,
        DISCONNECTED,
        Step::Pending,
    ];
    let link = ScriptedLink::new(steps);
    let requests = link.handle();
    requests.answer_full(Request::Publish, 1);
    let plan = fixed(1, Pacing::batched(), Qos::AtMostOnce);

    let summary = publish_with(link, &plan, &AtomicBool::new(false), |_| {}).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!(summary.elapsed, Duration::from_millis(100));
    assert_eq!(requests.calls(Request::Publish), 2);
    assert_eq!(requests.publish_count(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_connection_error_mid_run_names_the_unconfirmed_count() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        PUBACK,
        WRITTEN,
        Step::Error(LinkError::Transient("reset".to_owned())),
    ];

    let outcome = run_plan(steps, &fixed(3, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed(
            "The connection dropped: reset; 1 of 2 sent publications were not confirmed, so the \
             broker may or may not have them"
                .to_owned()
        )
    );
    assert_eq!((outcome.summary.sent, outcome.summary.confirmed), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn a_connection_error_with_everything_confirmed_names_no_unconfirmed_count() {
    let mut steps = vec![CONNACK];
    steps.extend((0..6).flat_map(|_| [WRITTEN, PUBACK]));
    steps.push(Step::Error(LinkError::Transient("reset".to_owned())));

    let outcome = run_plan(steps, &fixed(10, Pacing::batched(), Qos::AtLeastOnce)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed("The connection dropped: reset".to_owned())
    );
    assert_eq!((outcome.summary.sent, outcome.summary.confirmed), (6, 6));
}

#[tokio::test(start_paused = true)]
async fn an_outgoing_packet_over_the_limit_fails_with_its_own_text() {
    let steps = vec![
        CONNACK,
        Step::Error(LinkError::OutgoingTooLarge { bytes: 30, max: 20 }),
    ];

    let outcome = run_plan(steps, &fixed(1, Pacing::batched(), Qos::AtMostOnce)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed("A publication of 30 bytes is over the 20-byte packet limit".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_connect_names_the_broker_address_when_the_run_knows_it() {
    let refused = || vec![Step::Error(LinkError::Transient("refused".to_owned()))];
    let plan = fixed(1, Pacing::batched(), Qos::AtMostOnce);
    let target = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
    let never = AtomicBool::new(false);

    let with_target = run::run(
        ScriptedLink::new(refused()),
        Some(&target),
        &plan,
        &never,
        |_| {},
    )
    .await;
    let without = publish_with(ScriptedLink::new(refused()), &plan, &never, |_| {}).await;

    assert_eq!(
        with_target.end,
        PublishEnd::Failed("Could not connect to localhost:1883: refused".to_owned())
    );
    assert_eq!(
        without.end,
        PublishEnd::Failed("Could not connect to the broker: refused".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_connection_error_after_the_last_confirmation_still_completes() {
    let steps = vec![CONNACK, WRITTEN, Step::Error(LinkError::Closed)];

    let outcome = run_plan(steps, &fixed(1, Pacing::batched(), Qos::AtMostOnce)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_that_is_never_written_completes_after_the_grace() {
    let steps = vec![CONNACK, WRITTEN, Step::Pending];
    let link = ScriptedLink::new(steps);
    let requests = link.handle();
    requests.answer_full(Request::Disconnect, 1);
    let plan = fixed(1, Pacing::batched(), Qos::AtMostOnce);

    let summary = publish_with(link, &plan, &AtomicBool::new(false), |_| {}).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!(summary.elapsed, STOP_GRACE);
    assert_eq!(requests.disconnects(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_refuses_the_publish_fails_the_run() {
    let link = ScriptedLink::new([CONNACK, Step::Pending]);
    link.handle().fail_with(LinkError::Closed);
    let plan = fixed(1, Pacing::batched(), Qos::AtMostOnce);

    let summary = publish_with(link, &plan, &AtomicBool::new(false), |_| {}).await;

    assert_eq!(
        summary.end,
        PublishEnd::Failed("The connection dropped: the broker connection closed".to_owned())
    );
}

#[tokio::test(start_paused = true)]
async fn a_link_that_refuses_the_disconnect_still_completes() {
    let steps = vec![CONNACK, wait_ms(100), WRITTEN, Step::Pending];
    let spawned = spawn_plan(steps, fixed(1, Pacing::batched(), Qos::AtMostOnce));

    sleep_ms(50).await;
    spawned.link.fail_with(LinkError::Closed);
    let summary = spawned.run.await.unwrap();

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!(summary.elapsed, Duration::from_millis(100));
}

#[rstest]
#[case::after_the_disconnect_is_written(
    vec![CONNACK, WRITTEN, DISCONNECTED, Step::Pending],
    PublishEnd::Completed
)]
#[case::after_a_disconnect_that_is_never_written(
    vec![CONNACK, WRITTEN, Step::Pending],
    PublishEnd::Completed
)]
#[case::after_a_broker_that_never_confirms(
    vec![CONNACK, Step::Pending],
    PublishEnd::Cancelled
)]
#[tokio::test(start_paused = true)]
async fn the_connection_is_closed_when_a_run_returns(
    #[case] steps: Vec<Step>,
    #[case] end: PublishEnd,
) {
    let link = ScriptedLink::new(steps);
    let requests = link.handle();
    let plan = fixed(1, Pacing::batched(), Qos::AtMostOnce);
    let cancel = AtomicBool::new(false);

    let (summary, ()) = tokio::join!(
        async {
            let summary = publish_with(link, &plan, &cancel, |_| {}).await;
            assert!(requests.events_dropped());
            summary
        },
        async {
            sleep_ms(5000).await;
            cancel.store(true, Ordering::Relaxed);
        }
    );

    assert_eq!(summary.end, end);
}

#[rstest]
#[case::zero(0)]
#[case::over_the_limit(MAX_SEND_COUNT + 1)]
fn a_plan_refuses_a_count_outside_its_range(#[case] count: u64) {
    let body = PublishBody::Fixed(b"x".to_vec());

    let plan = PublishPlan::new(
        topic(),
        body,
        count,
        Pacing::batched(),
        Qos::AtMostOnce,
        false,
    );

    assert!(plan.is_err());
}

#[test]
fn a_plan_accepts_the_largest_count() {
    let body = PublishBody::Fixed(b"x".to_vec());

    let plan = PublishPlan::new(
        topic(),
        body,
        MAX_SEND_COUNT,
        Pacing::batched(),
        Qos::AtMostOnce,
        false,
    );

    assert!(plan.is_ok());
}

#[test]
fn an_empty_fixed_body_needs_retain() {
    let plan = |retain| {
        let body = PublishBody::Fixed(Vec::new());
        PublishPlan::new(topic(), body, 1, Pacing::batched(), Qos::AtMostOnce, retain)
    };

    assert_eq!(
        plan(false).unwrap_err().to_string(),
        "An empty message only clears a retained message; add --retain"
    );
    assert!(plan(true).is_ok());
}

#[test]
fn a_fixed_body_stops_at_the_payload_limit_and_the_largest_packet_fits_both_ways() {
    let plan = |bytes: usize| {
        let body = PublishBody::Fixed(vec![b'x'; bytes]);
        PublishPlan::new(topic(), body, 1, Pacing::batched(), Qos::AtMostOnce, false)
    };

    assert!(plan(MAX_PAYLOAD_BYTES).is_ok());
    assert_eq!(
        plan(MAX_PAYLOAD_BYTES + 1).unwrap_err().to_string(),
        "The message is 16777217 bytes; the largest message is 16777216 bytes"
    );
    const { assert!(MAX_PAYLOAD_BYTES + MAX_TOPIC_BYTES < MAX_OUTGOING_PACKET_BYTES) };
    assert_eq!(MAX_INCOMING_PACKET_BYTES, MAX_OUTGOING_PACKET_BYTES);
}

fn template(source: &str, count: u64, retain: bool) -> PublishPlan {
    let body = PublishBody::Template(Template::compile(source).unwrap());
    PublishPlan::new(
        topic(),
        body,
        count,
        Pacing::batched(),
        Qos::AtMostOnce,
        retain,
    )
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_template_renders_each_publication_with_its_index() {
    let steps = vec![
        CONNACK,
        WRITTEN,
        WRITTEN,
        WRITTEN,
        DISCONNECTED,
        Step::Pending,
    ];

    let outcome = run_plan(steps, &template("n={{sequence}}", 3, false)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    let payloads: Vec<Vec<u8>> = outcome
        .link
        .publishes()
        .into_iter()
        .map(|publication| publication.payload)
        .collect();
    assert_eq!(
        payloads,
        [b"n=0".to_vec(), b"n=1".to_vec(), b"n=2".to_vec()]
    );
}

#[tokio::test(start_paused = true)]
async fn an_empty_render_without_retain_fails_naming_the_publication() {
    let outcome = run_plan(vec![CONNACK, Step::Pending], &template("", 2, false)).await;

    assert_eq!(
        outcome.summary.end,
        PublishEnd::Failed(
            "Publication 0 rendered an empty message. An empty message only clears a retained \
             message; add --retain"
                .to_owned()
        )
    );
    assert_eq!(outcome.link.publish_count(), 0);
}

#[tokio::test(start_paused = true)]
async fn an_empty_render_with_retain_is_published() {
    let steps = vec![CONNACK, WRITTEN, DISCONNECTED, Step::Pending];

    let outcome = run_plan(steps, &template("", 1, true)).await;

    assert_eq!(outcome.summary.end, PublishEnd::Completed);
    let published = outcome.link.publishes();
    assert!(published[0].payload.is_empty());
    assert!(published[0].retain);
}

#[tokio::test(start_paused = true)]
async fn a_render_over_the_payload_limit_fails_naming_the_publication() {
    let source = "x".repeat(MAX_PAYLOAD_BYTES + 1);

    let outcome = run_plan(vec![CONNACK, Step::Pending], &template(&source, 1, false)).await;

    assert!(
        matches!(&outcome.summary.end, PublishEnd::Failed(text) if text.starts_with("Publication 0: ")),
        "{:?}",
        outcome.summary.end
    );
}

#[test]
fn debug_of_a_plan_shows_neither_the_topic_nor_the_body() {
    let fixed = format!("{:?}", fixed(2, Pacing::batched(), Qos::AtLeastOnce));
    let rendered = format!("{:?}", template("body-sentinel {{sequence}}", 1, true));

    for shown in [&fixed, &rendered] {
        assert!(!shown.contains("sentinel"), "{shown}");
        assert!(shown.contains("topic_bytes: 16"), "{shown}");
    }
    assert!(fixed.contains("body: \"13 bytes\""), "{fixed}");
    assert!(fixed.contains("count: 2"), "{fixed}");
    assert!(fixed.contains("retain: false"), "{fixed}");
    assert!(rendered.contains("body: \"template\""), "{rendered}");
}

#[tokio::test(start_paused = true)]
async fn the_run_lines_are_logged_once_each_without_the_topic_or_the_body() {
    let logs = LogCapture::start();
    let steps = || vec![CONNACK, WRITTEN, DISCONNECTED, Step::Pending];
    let plan = template("body-sentinel {{sequence}}", 1, false);
    let target = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
    let never = AtomicBool::new(false);

    run::run(
        ScriptedLink::new(steps()),
        Some(&target),
        &plan,
        &never,
        |_| {},
    )
    .await;

    let starting = logs.at("INFO", "Publish run starting");
    assert_eq!(starting.len(), 1, "{starting:?}");
    for field in [
        "host=\"localhost\"",
        "port=1883",
        "tls=\"off\"",
        "auth=\"anonymous\"",
        "qos=0",
        "retain=false",
        "requested=1",
        "paced=false",
        "template=true",
    ] {
        assert!(starting[0].contains(field), "{field}: {starting:?}");
    }
    let ended = logs.at("INFO", "Publish run ended");
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert!(
        ended[0].contains("requested=1 sent=1 confirmed=1 qos=0 end=\"completed\" elapsed_ms=0"),
        "{ended:?}"
    );
    assert!(logs.with("sentinel").is_empty());
    assert!(logs.with(STALL_LINE).is_empty());
    assert!(logs.with(FAILED_LINE).is_empty());
    assert!(logs.at("WARN", "").is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_run_over_a_bare_link_logs_its_start_without_a_host() {
    let logs = LogCapture::start();
    let steps = vec![CONNACK, WRITTEN, DISCONNECTED, Step::Pending];

    run_plan(steps, &fixed(1, every(100), Qos::AtMostOnce)).await;

    let starting = logs.at("INFO", "Publish run starting");
    assert_eq!(starting.len(), 1, "{starting:?}");
    assert!(
        starting[0].contains("paced=true template=false"),
        "{starting:?}"
    );
    assert!(!starting[0].contains("host="), "{starting:?}");
}
