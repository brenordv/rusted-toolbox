use super::*;
use chrono::Utc;
use common_capture::filters::CaptureFilters;
use common_cli::test_writers::{ClosedPipe, FailingDisk};
use mqtt_core::connection::TargetInput;
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::link::{IncomingPublish, LinkError, LinkEvent};
use mqtt_core::models::ReceivedMessage;
use mqtt_core::session::{EVENT_CHANNEL_CAPACITY, MessageSink, SessionConfig, ViewPermit};
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;
use tokio::sync::watch;

mod ending;
mod rendering;

const ADDRESS: &str = "localhost:1883";

fn stored(topic: &str, payload: &[u8], sequence: i64) -> MqttMessage {
    let publish = IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: payload.to_vec(),
    };
    ReceivedMessage::from_publish(publish, Utc::now()).with_sequence(sequence)
}

fn message_event(topic: &str, body: &str) -> SessionEvent {
    SessionEvent::Message {
        message: Box::new(stored(topic, body.as_bytes(), 1)),
        permit: ViewPermit::none(),
    }
}

fn summary(end: SessionEnd, connections: u32) -> SessionSummary {
    SessionSummary {
        stats: StatsSnapshot::default(),
        end,
        connections,
        drops: 0,
        last_error: None,
    }
}

type TestRenderer<O> = Renderer<O, Vec<u8>>;

fn renderer<O: Write>(out: O) -> TestRenderer<O> {
    Renderer::new(out, Vec::new(), false, 120)
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

/// The session's ends of the channels a read loop holds.
struct SessionSide {
    commands: mpsc::Receiver<SessionCommand>,
    events: mpsc::Sender<SessionEvent>,
}

impl SessionSide {
    async fn send(&self, event: SessionEvent) {
        self.events.send(event).await.unwrap();
    }

    /// Waits for the first `Stop`.
    async fn stopped(&mut self) {
        loop {
            match self.commands.recv().await {
                Some(SessionCommand::Stop) => return,
                Some(SessionCommand::UpdateFilters(_)) => {}
                None => panic!("the read loop ended before it sent a stop"),
            }
        }
    }

    /// Lets the read loop poll its flag ten times, and returns how many commands it sent
    /// meanwhile.
    async fn later_commands(&mut self) -> usize {
        tokio::time::sleep(CANCEL_POLL * 10).await;
        let mut count = 0;
        while self.commands.try_recv().is_ok() {
            count += 1;
        }
        count
    }
}

fn channels() -> (SessionChannels, SessionSide) {
    let (commands_tx, commands_rx) = mpsc::channel(16);
    let (events_tx, events_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
    let (_, stats) = watch::channel(StatsSnapshot::default());
    (
        SessionChannels {
            commands: commands_tx,
            events: events_rx,
            stats,
        },
        SessionSide {
            commands: commands_rx,
            events: events_tx,
        },
    )
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_sends_exactly_one_stop_however_long_the_session_takes_to_end() {
    let (channels, mut session) = channels();
    let shutdown = AtomicBool::new(true);
    let later = Arc::new(AtomicUsize::new(usize::MAX));
    let seen = Arc::clone(&later);
    let run = async move {
        session.stopped().await;
        seen.store(session.later_commands().await, Ordering::Relaxed);
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(channels, run, &shutdown, &mut renderer, &mut view).await;

    assert!(matches!(ended.cause, Some(StopCause::Interrupted)));
    assert_eq!(ended.session.unwrap().end, SessionEnd::Stopped);
    assert_eq!(later.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn messages_print_until_ctrl_c_and_none_after_it() {
    let (channels, mut session) = channels();
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let run = async move {
        session.send(message_event("a/b", "before")).await;
        tokio::time::sleep(CANCEL_POLL * 2).await;
        flag.store(true, Ordering::Relaxed);
        session.stopped().await;
        session.send(message_event("a/b", "after")).await;
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(channels, run, &shutdown, &mut renderer, &mut view).await;

    assert!(matches!(ended.cause, Some(StopCause::Interrupted)));
    assert_eq!(text(renderer.into_parts().0), "a/b\tbefore\n");
    assert_eq!(view.printed.shown, 1);
}

#[tokio::test(start_paused = true)]
async fn a_closed_stdout_stops_the_session_once_and_prints_nothing_more() {
    let (channels, mut session) = channels();
    let later = Arc::new(AtomicUsize::new(usize::MAX));
    let seen = Arc::clone(&later);
    let run = async move {
        session.send(message_event("a/b", "first")).await;
        session.stopped().await;
        session.send(message_event("a/b", "second")).await;
        seen.store(session.later_commands().await, Ordering::Relaxed);
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(ClosedPipe);
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(false),
        &mut renderer,
        &mut view,
    )
    .await;

    assert!(matches!(ended.cause, Some(StopCause::OutputClosed)));
    assert_eq!(view.printed, Printed::default());
    assert_eq!(later.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn a_failed_stdout_write_stops_the_session_and_keeps_the_error() {
    let (channels, mut session) = channels();
    let run = async move {
        session.send(message_event("a/b", "first")).await;
        session.stopped().await;
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(FailingDisk);
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(false),
        &mut renderer,
        &mut view,
    )
    .await;

    let Some(StopCause::OutputFailed(error)) = ended.cause else {
        panic!("expected a failed output, got {:?}", ended.cause);
    };
    assert!(!error.is::<BrokenPipe>());
    assert!(format!("{error:#}").contains("full"), "{error:#}");
}

#[tokio::test(start_paused = true)]
async fn the_first_stop_cause_stays_when_ctrl_c_follows_a_closed_stdout() {
    let (channels, mut session) = channels();
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let later = Arc::new(AtomicUsize::new(usize::MAX));
    let seen = Arc::clone(&later);
    let run = async move {
        session.send(message_event("a/b", "first")).await;
        session.stopped().await;
        flag.store(true, Ordering::Relaxed);
        seen.store(session.later_commands().await, Ordering::Relaxed);
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(ClosedPipe);
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(channels, run, &shutdown, &mut renderer, &mut view).await;

    assert!(matches!(ended.cause, Some(StopCause::OutputClosed)));
    assert_eq!(later.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_first_means_a_closed_stdout_is_never_written_to() {
    let (channels, mut session) = channels();
    let run = async move {
        session.stopped().await;
        session.send(message_event("a/b", "late")).await;
        Ok(summary(SessionEnd::Stopped, 1))
    };
    let mut renderer = renderer(ClosedPipe);
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(true),
        &mut renderer,
        &mut view,
    )
    .await;

    assert!(matches!(ended.cause, Some(StopCause::Interrupted)));
}

#[tokio::test(start_paused = true)]
async fn a_session_that_ends_by_itself_ends_the_loop_with_no_cause() {
    let (channels, session) = channels();
    let run = async move {
        session.send(message_event("a/b", "only")).await;
        Ok(summary(
            SessionEnd::Failed("the disk is full".to_owned()),
            1,
        ))
    };
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, true);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(false),
        &mut renderer,
        &mut view,
    )
    .await;

    assert!(ended.cause.is_none());
    assert_eq!(
        ended.session.unwrap().end,
        SessionEnd::Failed("the disk is full".to_owned())
    );
    assert_eq!(text(renderer.into_parts().0), "only\n");
}

#[tokio::test(start_paused = true)]
async fn a_stop_for_a_session_that_already_ended_is_dropped() {
    let (channels, session) = channels();
    drop(session);
    let run = async { Ok(summary(SessionEnd::Stopped, 0)) };
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(true),
        &mut renderer,
        &mut view,
    )
    .await;

    assert!(matches!(ended.cause, Some(StopCause::Interrupted)));
    assert!(ended.session.is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_session_that_cannot_run_ends_the_loop_with_its_error() {
    let (channels, session) = channels();
    drop(session);
    let run = async { Err(anyhow!("no topic filter to subscribe to")) };
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(
        channels,
        run,
        &AtomicBool::new(false),
        &mut renderer,
        &mut view,
    )
    .await;

    assert_eq!(
        ended.session.unwrap_err().to_string(),
        "no topic filter to subscribe to"
    );
}

/// A sink that numbers what it takes and keeps only the count.
#[derive(Clone, Default)]
struct CountingSink {
    stored: Arc<AtomicUsize>,
}

impl MessageSink for CountingSink {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        let sequence = self.stored.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(received.with_sequence(i64::try_from(sequence)?))
    }
}

fn publish_step(index: usize) -> Step {
    Step::Event(LinkEvent::Publish(IncomingPublish {
        topic: "a/b".to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: format!("message {index}").into_bytes(),
    }))
}

/// A session over a scripted link that connects, subscribes to `a/#`, and receives `messages`
/// messages.
async fn scripted_session(
    messages: usize,
    sink: CountingSink,
) -> (
    SessionChannels,
    impl Future<Output = anyhow::Result<SessionSummary>>,
) {
    let mut steps: Vec<Step> = (0..messages).map(publish_step).collect();
    steps.push(Step::Pending);
    subscribed_session(steps, sink).await
}

/// A session over a scripted link that connects, subscribes to `a/#`, and then plays `later`.
async fn subscribed_session(
    later: Vec<Step>,
    sink: CountingSink,
) -> (
    SessionChannels,
    impl Future<Output = anyhow::Result<SessionSummary>>,
) {
    let mut steps = vec![
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::SubAck {
            granted: vec![Some(Qos::AtMostOnce)],
        }),
    ];
    steps.extend(later);
    let config = SessionConfig {
        target: BrokerTarget::resolve(TargetInput::default()).await.unwrap(),
        subscriptions: vec![(TopicFilter::parse("a/#").unwrap(), Qos::AtMostOnce)],
        initial_filters: CaptureFilters::default(),
        view: ViewDelivery::Lossless,
    };
    Session::build_with(config, sink, ScriptedLink::new(steps))
}

#[tokio::test(start_paused = true)]
async fn a_closed_stdout_ends_a_session_that_has_more_messages_than_its_channel_holds() {
    let sink = CountingSink::default();
    let (channels, run) = scripted_session(2_000, sink.clone()).await;
    let mut renderer = renderer(ClosedPipe);
    let mut view = ReadView::new(ADDRESS, false);

    let ended = tokio::time::timeout(
        Duration::from_secs(600),
        read_loop(
            channels,
            run,
            &AtomicBool::new(false),
            &mut renderer,
            &mut view,
        ),
    )
    .await
    .expect("the read loop never ended");

    let summary = ended.session.unwrap();
    assert!(matches!(ended.cause, Some(StopCause::OutputClosed)));
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(view.printed.shown, 0);
    assert!(sink.stored.load(Ordering::Relaxed) >= 1);
    assert_eq!(
        summary.stats.stored,
        sink.stored.load(Ordering::Relaxed) as u64
    );
}

#[tokio::test(start_paused = true)]
async fn ctrl_c_while_the_session_waits_to_reconnect_reports_the_lost_connection() {
    let steps = vec![
        publish_step(0),
        Step::Error(LinkError::Transient("reset".to_owned())),
        Step::Pending,
    ];
    let (channels, run) = subscribed_session(steps, CountingSink::default()).await;
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let interrupt = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(250)).await;
        flag.store(true, Ordering::Relaxed);
    });
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, false);

    let ended = read_loop(channels, run, &shutdown, &mut renderer, &mut view).await;
    interrupt.await.unwrap();
    let lines = summary_lines(&ended.session.unwrap(), ADDRESS, &view.printed, None);

    assert_eq!(lines[0], "Read ended: stopped");
    assert_eq!(
        lines[4],
        "The connection dropped once; messages published while it was down are possibly not in \
         the archive."
    );
}

#[tokio::test(start_paused = true)]
async fn every_message_of_a_session_is_printed_in_order_until_ctrl_c() {
    let sink = CountingSink::default();
    let (channels, run) = scripted_session(2_000, sink.clone()).await;
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let interrupt = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        flag.store(true, Ordering::Relaxed);
    });
    let mut renderer = renderer(Vec::new());
    let mut view = ReadView::new(ADDRESS, true);

    let ended = read_loop(channels, run, &shutdown, &mut renderer, &mut view).await;
    interrupt.await.unwrap();

    let (stdout, stderr) = renderer.into_parts();
    let expected: String = (0..2_000)
        .map(|index| format!("message {index}\n"))
        .collect();
    assert!(matches!(ended.cause, Some(StopCause::Interrupted)));
    assert_eq!(text(stdout), expected);
    assert_eq!(view.printed.shown, 2_000);
    assert_eq!(sink.stored.load(Ordering::Relaxed), 2_000);
    assert!(text(stderr).contains("Subscribed: a/# (QoS 0)"));
}
