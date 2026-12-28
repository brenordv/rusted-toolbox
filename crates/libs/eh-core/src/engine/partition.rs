//! One partition's capture task: snapshot, start position, receiver, and the
//! per-event pipeline.

use crate::engine::start::{
    FloorCoverage, PartitionSnapshot, StartDecision, WindowTail, checkpoint_floor, choose_start,
    decide, ensure_resumable, initial_high_water, to_start_position, window_before_checkpoint,
};
use crate::engine::{Checkpoint, EngineEvent, MessageSink, PartitionEnd, SkipReason, send_control};
use crate::models::{CapturedMessage, captured_from, system_time_to_utc};
use anyhow::Context;
use azure_messaging_eventhubs::error::ErrorKind;
use azure_messaging_eventhubs::models::ReceivedEventData;
use azure_messaging_eventhubs::{
    ConsumerClient, EventHubsError, EventReceiver, OpenReceiverOptions,
};
use chrono::Utc;
use common_capture::filters::CaptureFilters;
use common_capture::stats::StatsTracker;
use futures_util::{Stream, StreamExt};
use std::error::Error;
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, trace, warn};

const CONSUMER_DISCONNECTED_MESSAGE: &str = "Another consumer with an owner level took this \
     partition; use a dedicated consumer group for this tool";

/// What one partition task needs from the engine.
pub(crate) struct PartitionContext<S> {
    pub(crate) partition_id: String,
    pub(crate) sink: Arc<S>,
    pub(crate) events: mpsc::Sender<EngineEvent>,
    pub(crate) stats: Arc<StatsTracker>,
    pub(crate) filters: watch::Receiver<CaptureFilters>,
    pub(crate) shutdown: watch::Receiver<bool>,
    pub(crate) ignore_checkpoint: bool,
    pub(crate) prefetch: Option<u32>,
}

impl<S> PartitionContext<S> {
    /// Sends a message or skip event without waiting: when the consumer lags
    /// the event is dropped and counted, so capture never stalls behind a
    /// slow view.
    fn emit_data(&self, event: EngineEvent) {
        if self.events.try_send(event).is_err() {
            self.stats.record_ui_dropped();
        }
    }
}

enum Step {
    Continue,
    End(PartitionEnd),
}

/// Runs one partition until its window closes, a stop is requested, or it
/// fails. A failure is reported as an `Error` event and returned as
/// [`PartitionEnd::Failed`]; it never stops the other partitions.
pub(crate) async fn run_partition<S: MessageSink>(
    client: Arc<ConsumerClient>,
    mut context: PartitionContext<S>,
) -> PartitionEnd {
    let result = capture_partition(&client, &mut context).await;
    report_partition_end(&context, result).await
}

/// Turns a capture result into the partition's end, reporting a failure to
/// the consumer as a non-fatal `Error` event first.
async fn report_partition_end<S>(
    context: &PartitionContext<S>,
    result: anyhow::Result<PartitionEnd>,
) -> PartitionEnd {
    let end = match result {
        Ok(end) => end,
        Err(error) => {
            let message = format!("{error:#}");
            send_control(
                &context.events,
                EngineEvent::Error {
                    partition_id: Some(context.partition_id.clone()),
                    error: message.clone(),
                    fatal: false,
                },
            )
            .await;
            PartitionEnd::Failed(message)
        }
    };
    info!(partition_id = %context.partition_id, end = %end, "Partition capture ended");
    end
}

/// A partition ready to consume: its receiver, the replay-guard seed, where a
/// closed window ends, and how the run stands to its checkpoint floor.
struct ReadyPartition {
    receiver: EventReceiver,
    high_water: Option<i64>,
    tail: Option<WindowTail>,
    coverage: FloorCoverage,
}

async fn capture_partition<S: MessageSink>(
    client: &ConsumerClient,
    context: &mut PartitionContext<S>,
) -> anyhow::Result<PartitionEnd> {
    let mut shutdown = context.shutdown.clone();
    let Some(prepared) = until_stopped(&mut shutdown, prepare_partition(client, context)).await
    else {
        return Ok(PartitionEnd::Stopped);
    };
    let Some(ready) = prepared? else {
        return Ok(PartitionEnd::NothingLeftInWindow);
    };

    let result = consume_stream(
        ready.receiver.stream_events(),
        context,
        ready.high_water,
        ready.tail.as_ref(),
        ready.coverage,
    )
    .await;
    if let Err(error) = ready.receiver.close().await {
        // Best-effort cleanup: the capture result is already decided, and the
        // client's close tears the connection down regardless.
        warn!(
            partition_id = %context.partition_id,
            error = %error,
            "Failed to close the partition receiver"
        );
    }

    result
}

/// Loads the checkpoint, snapshots the partition, picks the start, and opens
/// the receiver. Returns `None` when a closed time window leaves nothing to
/// read.
async fn prepare_partition<S: MessageSink>(
    client: &ConsumerClient,
    context: &PartitionContext<S>,
) -> anyhow::Result<Option<ReadyPartition>> {
    let partition_id = context.partition_id.clone();
    let checkpoint = context
        .sink
        .load_checkpoint(&partition_id)
        .await
        .with_context(|| format!("Failed to load the checkpoint of partition {partition_id}"))?;
    let taken_at = Utc::now();
    let properties = client
        .get_partition_properties(&partition_id)
        .await
        .with_context(|| format!("Failed to read the properties of partition {partition_id}"))?;
    let snapshot = PartitionSnapshot {
        is_empty: properties.is_empty,
        last_sequence_number: properties.last_enqueued_sequence_number,
        last_enqueued_time: properties
            .last_enqueued_time_utc
            .and_then(system_time_to_utc),
        taken_at,
    };
    let filters = context.filters.borrow().clone();

    if let Some(checkpoint) = checkpoint.as_ref().filter(|_| !context.ignore_checkpoint) {
        ensure_resumable(&partition_id, checkpoint, &snapshot)?;
        warn_if_window_before_checkpoint(&partition_id, checkpoint, &filters);
    }
    let choice = choose_start(checkpoint.as_ref(), &filters, context.ignore_checkpoint);
    debug!(partition_id = %partition_id, start = ?choice, "Chose the partition start position");
    let floor = checkpoint_floor(checkpoint.as_ref(), &snapshot, context.ignore_checkpoint);
    let coverage = FloorCoverage::at_start(floor, &choice);

    let upper_bound = filters.upper_time_bound();
    let tail = match decide(&choice, &snapshot, upper_bound) {
        StartDecision::NothingInWindow => return Ok(None),
        StartDecision::Consume { tail } => tail.map(|sequence_number| WindowTail {
            sequence_number,
            upper_bound,
            snapshot,
        }),
    };

    let options = OpenReceiverOptions {
        start_position: Some(to_start_position(&choice)),
        prefetch: context.prefetch,
        ..Default::default()
    };
    let receiver = client
        .open_receiver_on_partition(partition_id.clone(), Some(options))
        .await
        .with_context(|| format!("Failed to open a receiver on partition {partition_id}"))?;

    Ok(Some(ReadyPartition {
        receiver,
        high_water: initial_high_water(&choice),
        tail,
        coverage,
    }))
}

/// Runs `work` unless a stop is requested first; returns `None` on a stop.
/// The SDK retries a failing setup call for about a minute, so setup must not
/// hold a stop request hostage.
async fn until_stopped<F: Future>(
    shutdown: &mut watch::Receiver<bool>,
    work: F,
) -> Option<F::Output> {
    tokio::select! {
        biased;
        () = stop_requested(shutdown) => None,
        output = work => Some(output),
    }
}

fn warn_if_window_before_checkpoint(
    partition_id: &str,
    checkpoint: &Checkpoint,
    filters: &CaptureFilters,
) {
    if window_before_checkpoint(checkpoint, filters.upper_time_bound()) {
        warn!(
            partition_id = %partition_id,
            checkpoint = checkpoint.sequence_number,
            "The time window ends before the checkpoint, so resuming reads none of it; ignore \
             the checkpoint, or search the stored archive instead"
        );
    }
}

/// Drives the per-event pipeline over `stream` until an early-stop rule, a
/// stop request, or an error ends it.
///
/// `high_water` is the largest sequence number already processed (seeded
/// from the checkpoint the receiver resumed after). After a reconnect the SDK
/// resumes after the last event it delivered; an event at or below the mark is
/// a replay all the same, and is skipped before reaching the sink. With `tail`
/// set, the partition ends after processing the event that reaches it. New
/// filters apply from the next event on, to the tail as well.
/// `coverage` picks the checkpoint each event stores, and the first event
/// processed decides it when it is still undecided.
pub(crate) async fn consume_stream<S, St>(
    stream: St,
    context: &mut PartitionContext<S>,
    mut high_water: Option<i64>,
    tail: Option<&WindowTail>,
    mut coverage: FloorCoverage,
) -> anyhow::Result<PartitionEnd>
where
    S: MessageSink,
    St: Stream<Item = Result<ReceivedEventData, EventHubsError>>,
{
    let mut stream = pin!(stream);
    let mut filters = context.filters.borrow_and_update().clone();

    loop {
        let item = tokio::select! {
            biased;
            () = stop_requested(&mut context.shutdown) => return Ok(PartitionEnd::Stopped),
            item = stream.next() => item,
        };
        let event = match item {
            Some(Ok(event)) => event,
            Some(Err(error)) => return Err(stream_error(error, &context.partition_id)),
            None => anyhow::bail!(
                "The event stream of partition {} ended without an error",
                context.partition_id
            ),
        };

        if matches!(context.filters.has_changed(), Ok(true)) {
            filters = context.filters.borrow_and_update().clone();
        }
        let step = process_event(
            context,
            &filters,
            &event,
            &mut high_water,
            tail,
            &mut coverage,
        )
        .await?;
        match step {
            Step::Continue => {}
            Step::End(end) => return Ok(end),
        }
    }
}

/// Decides an undecided checkpoint floor with the partition's first processed
/// event, warning when the run turns out to start past the floor.
fn decide_floor_coverage(partition_id: &str, coverage: &mut FloorCoverage, sequence_number: i64) {
    let Some(decided) = coverage.decided_by(sequence_number) else {
        return;
    };
    match &decided {
        FloorCoverage::PastFloor(floor) => warn!(
            partition_id = %partition_id,
            checkpoint = floor.sequence_number,
            first_sequence_number = sequence_number,
            "This run starts past the stored checkpoint, so the checkpoint stays where it was; \
             the next normal run reads on from it."
        ),
        FloorCoverage::NoFloor
        | FloorCoverage::FloorUndecided(_)
        | FloorCoverage::CoversFloor(_) => {}
    }
    *coverage = decided;
}

/// Resolves once a stop is requested. A dropped sender means the engine is
/// gone, which is a stop as well, so both outcomes of the wait end here.
async fn stop_requested(shutdown: &mut watch::Receiver<bool>) {
    drop(shutdown.wait_for(|stop| *stop).await);
}

async fn process_event<S: MessageSink>(
    context: &PartitionContext<S>,
    filters: &CaptureFilters,
    event: &ReceivedEventData,
    high_water: &mut Option<i64>,
    tail: Option<&WindowTail>,
    coverage: &mut FloorCoverage,
) -> anyhow::Result<Step> {
    let partition_id = &context.partition_id;
    let received_at = Utc::now();
    let Some(message) = captured_from(partition_id, event, received_at) else {
        context
            .stats
            .record_received(partition_id, received_at, None);
        context.stats.record_unkeyable();
        debug!(partition_id = %partition_id, "Skipping an event without a sequence number");
        context.emit_data(skipped(partition_id, SkipReason::Unkeyable));
        return Ok(Step::Continue);
    };
    context
        .stats
        .record_received(partition_id, received_at, message.enqueued_time);

    let sequence_number = message.key.sequence_number;
    if high_water.is_some_and(|processed| sequence_number <= processed) {
        context.stats.record_duplicate();
        trace!(partition_id = %partition_id, sequence_number, "Skipping a replayed event");
        context.emit_data(skipped(partition_id, SkipReason::Duplicate));
        return Ok(Step::Continue);
    }

    decide_floor_coverage(partition_id, coverage, sequence_number);
    let checkpoint = coverage.checkpoint_for(Checkpoint {
        partition_id: partition_id.clone(),
        sequence_number,
        offset: message.offset.clone(),
        enqueued_time: message.enqueued_time,
        updated_at: received_at,
    });
    let outcome = context
        .sink
        .store(&message, &checkpoint, !context.ignore_checkpoint)
        .await
        .with_context(|| {
            format!("Failed to store event {sequence_number} of partition {partition_id}")
        })?;
    *high_water = Some(sequence_number);
    trace!(
        partition_id = %partition_id,
        sequence_number,
        newly_stored = outcome.newly_stored,
        "Stored the event and its checkpoint"
    );

    let upper_bound = filters.upper_time_bound();
    let past_upper_bound = upper_bound
        .zip(message.enqueued_time)
        .is_some_and(|(upper, enqueued)| enqueued > upper);
    emit_outcome(context, filters, message, outcome.newly_stored);

    if past_upper_bound {
        return Ok(Step::End(PartitionEnd::UpperBoundPassed));
    }
    if tail.is_some_and(|tail| tail.is_reached(sequence_number, upper_bound)) {
        return Ok(Step::End(PartitionEnd::NothingLeftInWindow));
    }
    Ok(Step::Continue)
}

fn emit_outcome<S>(
    context: &PartitionContext<S>,
    filters: &CaptureFilters,
    message: CapturedMessage,
    newly_stored: bool,
) {
    let partition_id = &context.partition_id;
    if !newly_stored {
        context.stats.record_duplicate();
        context.emit_data(skipped(partition_id, SkipReason::Duplicate));
        return;
    }

    context.stats.record_stored();
    match skip_reason(filters, &message) {
        None => context.emit_data(EngineEvent::Message(Box::new(message))),
        Some(reason) => {
            context.stats.record_filtered();
            context.emit_data(skipped(partition_id, reason));
        }
    }
}

fn skip_reason(filters: &CaptureFilters, message: &CapturedMessage) -> Option<SkipReason> {
    if filters.time.is_some() && message.enqueued_time.is_none() {
        Some(SkipReason::NoEnqueuedTime)
    } else if !filters.matches(message) {
        Some(SkipReason::Filtered)
    } else {
        None
    }
}

fn skipped(partition_id: &str, reason: SkipReason) -> EngineEvent {
    EngineEvent::Skipped {
        partition_id: partition_id.to_owned(),
        reason,
    }
}

/// The partition's failure for a stream error. The SDK's error prints its inner
/// AMQP error inside its own message and also returns it as its source, so a
/// rendered chain repeats it; only the innermost error, which carries the
/// service's description, goes into the message.
fn stream_error(error: EventHubsError, partition_id: &str) -> anyhow::Error {
    let context = match &error.kind {
        ErrorKind::ConsumerDisconnected(_) => CONSUMER_DISCONNECTED_MESSAGE.to_owned(),
        _ => format!("The event stream of partition {partition_id} failed after the SDK's retries"),
    };
    let mut innermost: &dyn Error = &error;
    while let Some(source) = innermost.source() {
        innermost = source;
    }

    anyhow::anyhow!("{context}: {innermost}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::start::StartChoice;
    use crate::models::MessageKey;
    use crate::models::test_events::{annotations, event};
    use azure_core_amqp::AmqpMessage;
    use azure_core_amqp::message::AmqpMessageBody;
    use chrono::{DateTime, Duration};
    use common_capture::filters::{TextFilter, TimeFilter};
    use common_capture::record::StoreOutcome;
    use futures_util::stream;
    use std::collections::HashSet;
    use std::sync::Mutex;

    type SdkResult = Result<ReceivedEventData, EventHubsError>;

    #[derive(Default)]
    struct FakeSink {
        stored: Mutex<Vec<(CapturedMessage, Checkpoint, bool)>>,
        known: Mutex<HashSet<MessageKey>>,
        fail_store: bool,
    }

    impl FakeSink {
        fn stored(&self) -> Vec<(CapturedMessage, Checkpoint, bool)> {
            self.stored.lock().unwrap().clone()
        }

        fn stored_sequence_numbers(&self) -> Vec<i64> {
            self.stored()
                .iter()
                .map(|(message, _, _)| message.key.sequence_number)
                .collect()
        }

        fn stored_checkpoints(&self) -> Vec<i64> {
            self.stored()
                .iter()
                .map(|(_, checkpoint, _)| checkpoint.sequence_number)
                .collect()
        }
    }

    impl MessageSink for FakeSink {
        async fn bind(&self, _hub: &crate::connection::EventHubIdentity) -> anyhow::Result<()> {
            Ok(())
        }

        async fn store(
            &self,
            message: &CapturedMessage,
            checkpoint: &Checkpoint,
            dedup: bool,
        ) -> anyhow::Result<StoreOutcome> {
            if self.fail_store {
                anyhow::bail!("disk full");
            }
            let first_time = self.known.lock().unwrap().insert(message.key.clone());
            self.stored
                .lock()
                .unwrap()
                .push((message.clone(), checkpoint.clone(), dedup));
            Ok(StoreOutcome {
                newly_stored: first_time || !dedup,
            })
        }

        async fn load_checkpoint(&self, _partition_id: &str) -> anyhow::Result<Option<Checkpoint>> {
            Ok(None)
        }
    }

    struct Harness {
        context: PartitionContext<FakeSink>,
        sink: Arc<FakeSink>,
        events: mpsc::Receiver<EngineEvent>,
        stats: Arc<StatsTracker>,
        filters: watch::Sender<CaptureFilters>,
        shutdown: watch::Sender<bool>,
    }

    fn harness(sink: FakeSink, filters: CaptureFilters, capacity: usize) -> Harness {
        let sink = Arc::new(sink);
        let (events_tx, events) = mpsc::channel(capacity);
        let stats = Arc::new(StatsTracker::new(Utc::now()));
        let (filters_tx, filters_rx) = watch::channel(filters);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        Harness {
            context: PartitionContext {
                partition_id: "0".to_owned(),
                sink: Arc::clone(&sink),
                events: events_tx,
                stats: Arc::clone(&stats),
                filters: filters_rx,
                shutdown: shutdown_rx,
                ignore_checkpoint: false,
                prefetch: None,
            },
            sink,
            events,
            stats,
            filters: filters_tx,
            shutdown: shutdown_tx,
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap()
    }

    /// The tail of a run without an upper time bound.
    fn tail_at(sequence_number: i64) -> WindowTail {
        WindowTail {
            sequence_number,
            upper_bound: None,
            snapshot: PartitionSnapshot {
                is_empty: false,
                last_sequence_number: sequence_number,
                last_enqueued_time: None,
                taken_at: now(),
            },
        }
    }

    fn ok(sequence_number: i64, body: &str) -> SdkResult {
        Ok(event(sequence_number, now(), body))
    }

    fn drain(events: &mut mpsc::Receiver<EngineEvent>) -> Vec<EngineEvent> {
        let mut drained = Vec::new();
        while let Ok(event) = events.try_recv() {
            drained.push(event);
        }
        drained
    }

    fn message_sequence_numbers(events: &[EngineEvent]) -> Vec<i64> {
        events
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Message(message) => Some(message.key.sequence_number),
                _ => None,
            })
            .collect()
    }

    fn skip_reasons(events: &[EngineEvent]) -> Vec<SkipReason> {
        events
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Skipped { reason, .. } => Some(*reason),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn events_are_stored_with_their_checkpoint_then_emitted() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let events = stream::iter(vec![ok(1, "a"), ok(2, "b")]);

        let end = consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(2)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(end, PartitionEnd::NothingLeftInWindow);
        let stored = h.sink.stored();
        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2]);
        assert_eq!(stored[0].1.sequence_number, 1);
        assert_eq!(stored[0].1.offset.as_deref(), Some("offset-1"));
        assert_eq!(stored[0].1.enqueued_time, stored[0].0.enqueued_time);
        assert!(stored.iter().all(|(_, _, dedup)| *dedup));
        assert_eq!(message_sequence_numbers(&drain(&mut h.events)), vec![1, 2]);
        assert_eq!(h.stats.snapshot().stored, 2);
    }

    #[tokio::test]
    async fn a_duplicate_from_the_sink_is_counted_and_not_emitted() {
        let sink = FakeSink::default();
        sink.known.lock().unwrap().insert(MessageKey {
            partition_id: "0".to_owned(),
            sequence_number: 1,
        });
        let mut h = harness(sink, CaptureFilters::default(), 16);

        let end = consume_stream(
            stream::iter(vec![ok(1, "a")]),
            &mut h.context,
            None,
            Some(&tail_at(1)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(end, PartitionEnd::NothingLeftInWindow);
        let events = drain(&mut h.events);
        assert!(message_sequence_numbers(&events).is_empty());
        assert_eq!(skip_reasons(&events), vec![SkipReason::Duplicate]);
        assert_eq!(h.stats.snapshot().duplicated, 1);
    }

    #[tokio::test]
    async fn a_filtered_event_is_stored_but_not_emitted() {
        let filters = CaptureFilters {
            time: None,
            text: Some(TextFilter::Contains(vec!["keep".to_owned()])),
        };
        let mut h = harness(FakeSink::default(), filters, 16);
        let events = stream::iter(vec![ok(1, "drop me"), ok(2, "keep me")]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(2)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2]);
        let events = drain(&mut h.events);
        assert_eq!(message_sequence_numbers(&events), vec![2]);
        assert_eq!(skip_reasons(&events), vec![SkipReason::Filtered]);
        assert_eq!(h.stats.snapshot().filtered_out, 1);
    }

    #[tokio::test]
    async fn an_event_without_enqueued_time_fails_an_active_time_filter() {
        let filters = CaptureFilters {
            time: Some(TimeFilter::NewerThan(now() - Duration::days(1))),
            text: None,
        };
        let mut h = harness(FakeSink::default(), filters, 16);
        let message = AmqpMessage::builder()
            .with_body(AmqpMessageBody::Binary(vec![b"x".to_vec()]))
            .with_message_annotations(annotations(Some(1), None))
            .build();
        let events = stream::iter(vec![Ok(ReceivedEventData::from(message))]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(1)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(
            skip_reasons(&drain(&mut h.events)),
            vec![SkipReason::NoEnqueuedTime]
        );
        assert_eq!(h.sink.stored_sequence_numbers(), vec![1]);
    }

    #[tokio::test]
    async fn replayed_events_are_skipped_before_the_sink() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let events = stream::iter(vec![
            ok(1, "a"),
            ok(2, "b"),
            ok(1, "a"),
            ok(2, "b"),
            ok(3, "c"),
        ]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(3)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2, 3]);
        assert_eq!(
            message_sequence_numbers(&drain(&mut h.events)),
            vec![1, 2, 3]
        );
        assert_eq!(h.stats.snapshot().duplicated, 2);
    }

    #[tokio::test]
    async fn replay_guard_also_protects_an_ignored_checkpoint_run() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        h.context.ignore_checkpoint = true;
        let events = stream::iter(vec![ok(1, "a"), ok(2, "b"), ok(1, "a"), ok(2, "b")]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(2)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        let stored = h.sink.stored();
        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2]);
        assert!(stored.iter().all(|(_, _, dedup)| !dedup));
        assert_eq!(message_sequence_numbers(&drain(&mut h.events)), vec![1, 2]);
    }

    #[tokio::test]
    async fn a_seeded_high_water_mark_skips_events_up_to_the_checkpoint() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let events = stream::iter(vec![ok(5, "old"), ok(6, "new")]);

        consume_stream(
            events,
            &mut h.context,
            Some(5),
            Some(&tail_at(6)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), vec![6]);
    }

    #[tokio::test]
    async fn an_unkeyable_event_is_counted_and_skipped() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let message = AmqpMessage::builder()
            .with_body(AmqpMessageBody::Binary(vec![b"x".to_vec()]))
            .with_message_annotations(annotations(None, Some(now())))
            .build();
        let events = stream::iter(vec![Ok(ReceivedEventData::from(message)), ok(1, "a")]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(1)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), vec![1]);
        assert_eq!(h.stats.snapshot().unkeyable, 1);
        assert_eq!(h.stats.snapshot().received, 2);
    }

    #[tokio::test]
    async fn an_event_past_the_upper_bound_is_stored_and_ends_the_partition() {
        let bound = now() - Duration::minutes(10);
        let filters = CaptureFilters {
            time: Some(TimeFilter::OlderOrEqual(bound)),
            text: None,
        };
        let mut h = harness(FakeSink::default(), filters, 16);
        let events = stream::iter(vec![
            Ok(event(1, bound - Duration::minutes(1), "inside")),
            Ok(event(2, bound + Duration::minutes(1), "outside")),
            Ok(event(3, bound + Duration::minutes(2), "never read")),
        ]);

        let end = consume_stream(events, &mut h.context, None, None, FloorCoverage::NoFloor)
            .await
            .unwrap();

        assert_eq!(end, PartitionEnd::UpperBoundPassed);
        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2]);
        assert_eq!(message_sequence_numbers(&drain(&mut h.events)), vec![1]);
    }

    #[tokio::test]
    async fn a_filter_update_applies_to_later_events_only() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let (feed, inbox) = mpsc::unbounded_channel::<SdkResult>();
        let events = stream::unfold(inbox, |mut inbox| async move {
            inbox.recv().await.map(|item| (item, inbox))
        });
        let mut context = h.context;
        let task = tokio::spawn(async move {
            let end = consume_stream(
                events,
                &mut context,
                None,
                Some(&tail_at(2)),
                FloorCoverage::NoFloor,
            )
            .await;
            (end, context)
        });

        feed.send(ok(1, "before")).unwrap();
        let first = h.events.recv().await.unwrap();
        h.filters.send_replace(CaptureFilters {
            time: None,
            text: Some(TextFilter::Contains(vec!["nothing matches".to_owned()])),
        });
        feed.send(ok(2, "after")).unwrap();
        let (end, _) = task.await.unwrap();

        assert_eq!(end.unwrap(), PartitionEnd::NothingLeftInWindow);
        assert!(matches!(first, EngineEvent::Message(message) if message.key.sequence_number == 1));
        assert_eq!(
            skip_reasons(&drain(&mut h.events)),
            vec![SkipReason::Filtered]
        );
    }

    /// The upper bounds in force as the events 1, 2, and 3 arrive, in minutes
    /// from now. The run was decided for a window that closed ten minutes ago
    /// with event 2 as its last one, and every event is 20 minutes old.
    #[rstest::rstest]
    #[case::kept([Some(-10), Some(-10), Some(-10)], vec![1, 2])]
    #[case::removed([Some(-10), None, None], vec![1, 2, 3])]
    #[case::raised_past_the_snapshot([Some(-10), Some(60), Some(60)], vec![1, 2, 3])]
    #[case::raised_to_a_past_time([Some(-10), Some(-5), Some(-5)], vec![1, 2])]
    #[case::lowered([Some(-10), Some(-15), Some(-15)], vec![1, 2])]
    #[case::removed_and_set_again([None, Some(-10), Some(-10)], vec![1, 2])]
    #[case::removed_during_setup([None, None, None], vec![1, 2, 3])]
    #[case::raised_during_setup([Some(60), Some(60), Some(60)], vec![1, 2, 3])]
    #[tokio::test]
    async fn a_changed_upper_bound_decides_whether_the_tail_ends_the_partition(
        #[case] bounds: [Option<i64>; 3],
        #[case] expected_stored: Vec<i64>,
    ) {
        let started = now();
        let upper_bound = |minutes: i64| started + Duration::minutes(minutes);
        let bounded = |minutes: Option<i64>| CaptureFilters {
            time: minutes.map(|minutes| TimeFilter::OlderOrEqual(upper_bound(minutes))),
            text: None,
        };
        let enqueued = upper_bound(-20);
        let tail = WindowTail {
            sequence_number: 2,
            upper_bound: Some(upper_bound(-10)),
            snapshot: PartitionSnapshot {
                is_empty: false,
                last_sequence_number: 2,
                last_enqueued_time: Some(enqueued),
                taken_at: started,
            },
        };
        let mut h = harness(FakeSink::default(), bounded(bounds[0]), 16);
        let filters = h.filters;
        let events = stream::iter((1..).zip(bounds)).map(|(number, minutes)| {
            filters.send_replace(bounded(minutes));
            Ok(event(number, enqueued, "x"))
        });

        let end = consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail),
            FloorCoverage::NoFloor,
        )
        .await;

        assert_eq!(h.sink.stored_sequence_numbers(), expected_stored);
        match end {
            Ok(end) => {
                assert_eq!(end, PartitionEnd::NothingLeftInWindow);
                assert_eq!(expected_stored.last(), Some(&2));
            }
            Err(error) => {
                assert!(error.to_string().contains("ended without an error"));
                assert_eq!(expected_stored.last(), Some(&3));
            }
        }
    }

    #[tokio::test]
    async fn a_stop_request_ends_the_partition() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        h.shutdown.send_replace(true);

        let end = consume_stream(
            stream::pending::<SdkResult>(),
            &mut h.context,
            None,
            None,
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(end, PartitionEnd::Stopped);
    }

    #[tokio::test]
    async fn a_dropped_engine_counts_as_a_stop() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        drop(h.shutdown);

        let end = consume_stream(
            stream::pending::<SdkResult>(),
            &mut h.context,
            None,
            None,
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(end, PartitionEnd::Stopped);
    }

    #[tokio::test]
    async fn a_consumer_disconnected_error_names_the_fix() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let failure = EventHubsError::from(ErrorKind::ConsumerDisconnected(None));
        let events = stream::iter(vec![ok(1, "a"), Err(failure)]);

        let error = consume_stream(events, &mut h.context, None, None, FloorCoverage::NoFloor)
            .await
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("use a dedicated consumer group"),
            "{error:#}"
        );
        assert_eq!(h.sink.stored_sequence_numbers(), vec![1]);
    }

    #[tokio::test]
    async fn another_stream_error_fails_the_partition() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        let failure = EventHubsError::from(ErrorKind::SimpleMessage("link detached".into()));

        let error = consume_stream(
            stream::iter(vec![Err(failure)]),
            &mut h.context,
            None,
            None,
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap_err();

        let rendered = format!("{error:#}");
        assert!(rendered.contains("partition 0 failed"), "{rendered}");
        assert!(rendered.contains("link detached"), "{rendered}");
    }

    #[test]
    fn a_wrapped_amqp_error_is_reported_once() {
        let inner = azure_core_amqp::AmqpError::from(
            azure_core_amqp::AmqpErrorKind::SimpleMessage("sequence number invalid".into()),
        );
        let failure = EventHubsError::from(ErrorKind::AmqpError(inner));

        let rendered = format!("{:#}", stream_error(failure, "0"));

        assert_eq!(
            rendered.matches("sequence number invalid").count(),
            1,
            "{rendered}"
        );
    }

    #[tokio::test]
    async fn a_stream_that_ends_without_an_error_fails_the_partition() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);

        let error = consume_stream(
            stream::iter(vec![ok(1, "a")]),
            &mut h.context,
            None,
            None,
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap_err();

        assert!(
            format!("{error:#}").contains("ended without an error"),
            "{error:#}"
        );
    }

    #[tokio::test]
    async fn a_sink_failure_fails_the_partition_and_emits_nothing() {
        let sink = FakeSink {
            fail_store: true,
            ..FakeSink::default()
        };
        let mut h = harness(sink, CaptureFilters::default(), 16);

        let error = consume_stream(
            stream::iter(vec![ok(1, "a")]),
            &mut h.context,
            None,
            Some(&tail_at(1)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap_err();

        assert!(format!("{error:#}").contains("disk full"), "{error:#}");
        assert!(drain(&mut h.events).is_empty());
        assert_eq!(h.stats.snapshot().stored, 0);
    }

    #[tokio::test]
    async fn a_full_event_channel_drops_view_events_but_keeps_capturing() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 1);
        let events = stream::iter(vec![ok(1, "a"), ok(2, "b"), ok(3, "c")]);

        consume_stream(
            events,
            &mut h.context,
            None,
            Some(&tail_at(3)),
            FloorCoverage::NoFloor,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), vec![1, 2, 3]);
        assert_eq!(message_sequence_numbers(&drain(&mut h.events)), vec![1]);
        assert_eq!(h.stats.snapshot().ui_dropped, 2);
    }

    fn floor_at(sequence_number: i64) -> Checkpoint {
        Checkpoint {
            partition_id: "0".to_owned(),
            sequence_number,
            offset: Some(format!("offset-{sequence_number}")),
            enqueued_time: None,
            updated_at: now(),
        }
    }

    const TIME_BOUND_START: StartChoice = StartChoice::EnqueuedTime(DateTime::UNIX_EPOCH);

    #[rstest::rstest]
    #[case::starting_far_past_the_floor_keeps_it(
        Some(100),
        TIME_BOUND_START,
        vec![5000, 5001],
        vec![100, 100]
    )]
    #[case::skipping_one_event_after_the_floor_keeps_it(
        Some(100),
        TIME_BOUND_START,
        vec![102, 103],
        vec![100, 100]
    )]
    #[case::starting_right_after_the_floor_advances(
        Some(100),
        TIME_BOUND_START,
        vec![101, 102],
        vec![101, 102]
    )]
    #[case::starting_below_the_floor_advances_once_past_it(
        Some(100),
        TIME_BOUND_START,
        vec![90, 100, 101, 120],
        vec![100, 100, 101, 120]
    )]
    #[case::an_earliest_start_advances_whatever_it_reads_first(
        Some(100),
        StartChoice::Earliest,
        vec![300, 301],
        vec![300, 301]
    )]
    #[case::no_floor_stores_each_events_own_checkpoint(
        None,
        TIME_BOUND_START,
        vec![5000, 5001],
        vec![5000, 5001]
    )]
    #[tokio::test]
    async fn an_ignored_checkpoint_run_advances_the_checkpoint_only_when_it_covers_the_floor(
        #[case] floor: Option<i64>,
        #[case] choice: StartChoice,
        #[case] sequence_numbers: Vec<i64>,
        #[case] expected_checkpoints: Vec<i64>,
    ) {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        h.context.ignore_checkpoint = true;
        let coverage = FloorCoverage::at_start(floor.map(floor_at), &choice);
        let tail = sequence_numbers.last().copied().map(tail_at);
        let events = stream::iter(sequence_numbers.clone()).map(|number| ok(number, "x"));

        consume_stream(events, &mut h.context, None, tail.as_ref(), coverage)
            .await
            .unwrap();

        assert_eq!(h.sink.stored_sequence_numbers(), sequence_numbers);
        assert_eq!(h.sink.stored_checkpoints(), expected_checkpoints);
    }

    #[tokio::test]
    async fn a_run_past_the_floor_stores_the_floor_unchanged() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        h.context.ignore_checkpoint = true;
        let floor = floor_at(100);
        let coverage = FloorCoverage::at_start(Some(floor.clone()), &TIME_BOUND_START);

        consume_stream(
            stream::iter(vec![ok(5000, "x")]),
            &mut h.context,
            None,
            Some(&tail_at(5000)),
            coverage,
        )
        .await
        .unwrap();

        assert_eq!(h.sink.stored()[0].1, floor);
    }

    #[tokio::test]
    async fn a_replay_after_the_floor_was_decided_does_not_decide_it_again() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);
        h.context.ignore_checkpoint = true;
        let coverage = FloorCoverage::at_start(Some(floor_at(100)), &TIME_BOUND_START);
        let events = stream::iter(vec![ok(101, "a"), ok(102, "b"), ok(101, "a"), ok(103, "c")]);

        consume_stream(events, &mut h.context, None, Some(&tail_at(103)), coverage)
            .await
            .unwrap();

        assert_eq!(h.sink.stored_checkpoints(), vec![101, 102, 103]);
    }

    #[tokio::test]
    async fn a_failed_capture_is_reported_as_an_error_event_and_a_failed_end() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);

        let end = report_partition_end(&h.context, Err(anyhow::anyhow!("receiver refused"))).await;

        assert_eq!(end, PartitionEnd::Failed("receiver refused".to_owned()));
        let events = drain(&mut h.events);
        assert!(matches!(
            events.as_slice(),
            [EngineEvent::Error { partition_id: Some(id), error, fatal: false }]
                if id == "0" && error == "receiver refused"
        ));
    }

    #[tokio::test]
    async fn a_successful_capture_reports_its_end_without_events() {
        let mut h = harness(FakeSink::default(), CaptureFilters::default(), 16);

        let end = report_partition_end(&h.context, Ok(PartitionEnd::NothingLeftInWindow)).await;

        assert_eq!(end, PartitionEnd::NothingLeftInWindow);
        assert!(drain(&mut h.events).is_empty());
    }

    #[tokio::test]
    async fn a_stop_interrupts_setup_that_is_still_waiting() {
        let (stop, mut shutdown) = watch::channel(false);
        stop.send_replace(true);

        let outcome = until_stopped(&mut shutdown, std::future::pending::<()>()).await;

        assert!(outcome.is_none());
    }

    #[tokio::test]
    async fn setup_that_finishes_without_a_stop_returns_its_output() {
        let (_stop, mut shutdown) = watch::channel(false);

        let outcome = until_stopped(&mut shutdown, async { 7 }).await;

        assert_eq!(outcome, Some(7));
    }
}
