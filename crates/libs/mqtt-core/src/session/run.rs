//! The session's run future: one task that owns the state and reacts to commands, the stop
//! deadline, the statistics tick, and what the pump reports.

use super::backoff::log_connection_error;
use super::outbox::{Outbox, Room, Shown, view_bytes};
use super::pending::Control;
use super::{
    MessageSink, SOURCE_CAP, STABLE_AFTER, STATS_INTERVAL, STOP_GRACE, SessionCommand,
    SessionConfig, SessionEnd, SessionEvent, SessionSummary, SkipReason, ViewDelivery, ViewPermit,
};
use crate::connection::{MAX_INCOMING_PACKET_BYTES, Qos, TopicFilter};
use crate::link::{
    BrokerLink, IncomingPublish, LinkError, LinkEvent, LinkRequests, PUMP_CAPACITY, PumpItem,
    PumpTask, Queued, Reconnect,
};
use crate::models::{MqttMessage, ReceivedMessage};
use anyhow::bail;
use chrono::{DateTime, Utc};
use common_capture::filters::{CaptureFilters, TextFilter};
use common_capture::stats::{StatsSnapshot, StatsTracker};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{debug, info, trace};

/// Short-lived connections in a row that make a connection count as unstable.
const UNSTABLE_AFTER: u32 = 3;

/// The session's ends of its channels, and the tracker behind the statistics.
pub(super) struct RunEnds {
    pub(super) commands: mpsc::Receiver<SessionCommand>,
    pub(super) events: mpsc::Sender<SessionEvent>,
    pub(super) stats: watch::Sender<StatsSnapshot>,
    pub(super) tracker: StatsTracker,
}

/// Where the session is. One task owns it.
enum State {
    /// No CONNACK yet. `attempt` numbers the connect in progress.
    Connecting {
        attempt: u32,
    },
    /// Connected; the SUBSCRIBE is queued or waits for room, and no SUBACK has come.
    Subscribing,
    Subscribed,
    /// The connection is down and the pump retries. `since` is when the outage began, and
    /// `last_error` is the error logged last, so its repeats log quietly.
    BackingOff {
        since: Instant,
        last_error: String,
    },
    /// A stop was asked while connected; the DISCONNECT is queued or waits for room.
    Stopping {
        deadline: Instant,
    },
    Ended(SessionEnd),
}

/// The command channel, and whether it can still give a command.
struct Commands {
    rx: mpsc::Receiver<SessionCommand>,
    open: bool,
}

/// A reconnect that has not yet lasted [`STABLE_AFTER`].
struct Recovery {
    attempts: u32,
    down: Duration,
    connected_at: Instant,
}

/// What woke the run loop.
enum Wake {
    Command(Option<SessionCommand>),
    Deadline,
    Tick,
    Item(Option<PumpItem>),
}

struct Run<S, R> {
    state: State,
    requests: R,
    sink: S,
    subscriptions: Vec<(TopicFilter, Qos)>,
    filters: CaptureFilters,
    tracker: StatsTracker,
    stats: watch::Sender<StatsSnapshot>,
    outbox: Outbox,
    typed_client_id: bool,
    /// An item taken from the pump and not handled yet. It goes before the ones still queued.
    held: Option<PumpItem>,
    /// CONNACKs seen.
    connections: u32,
    /// Open connections lost before a stop.
    drops: u32,
    /// `ConnectionLost` events since the last CONNACK.
    lost_since_connack: u32,
    last_error: Option<String>,
    /// The SUBSCRIBE of this connection found the request queue full.
    subscribe_pending: bool,
    /// The DISCONNECT found the request queue full.
    disconnect_pending: bool,
    /// An unexpected SUBACK was logged since the last accepted one.
    stray_suback_logged: bool,
    /// The indexes of the filters the previous SUBACK refused.
    last_refused: Option<Vec<usize>>,
    unstable_reported: bool,
    recovery: Option<Recovery>,
    cap_logged: bool,
    stop_logged: bool,
}

pub(super) async fn run<S: MessageSink, L: BrokerLink>(
    config: SessionConfig,
    sink: S,
    link: L,
    ends: RunEnds,
) -> anyhow::Result<SessionSummary> {
    if config.subscriptions.is_empty() {
        bail!("A session needs at least one topic filter");
    }
    let started = Instant::now();
    let (requests, events) = link.split();
    let (mut pump, mut items) = PumpTask::spawn(events, Reconnect::Yes);
    let target = &config.target;
    info!(
        host = target.host(),
        port = target.port(),
        tls = target.tls().label(),
        auth = target.auth_label(),
        client_id_source = target.client_id_source(),
        filters = config.subscriptions.len(),
        "Connecting to the broker"
    );

    let mut commands = Commands {
        rx: ends.commands,
        open: true,
    };
    let mut run = Run {
        state: State::Connecting { attempt: 1 },
        requests,
        sink,
        typed_client_id: target.client_id_source() == "typed",
        subscriptions: config.subscriptions,
        filters: config.initial_filters,
        tracker: ends.tracker,
        stats: ends.stats,
        outbox: Outbox::new(ends.events, config.view),
        held: None,
        connections: 0,
        drops: 0,
        lost_since_connack: 0,
        last_error: None,
        subscribe_pending: false,
        disconnect_pending: false,
        stray_suback_logged: false,
        last_refused: None,
        unstable_reported: false,
        recovery: None,
        cap_logged: false,
        stop_logged: false,
    };
    let mut ticker = tokio::time::interval_at(started + STATS_INTERVAL, STATS_INTERVAL);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);

    let end = loop {
        if let State::Ended(end) = &run.state {
            break end.clone();
        }
        let deadline = run.stop_deadline();
        let wake = match run.held.take() {
            Some(item) => Wake::Item(Some(item)),
            None => tokio::select! {
                biased;
                command = commands.rx.recv(), if commands.open => Wake::Command(command),
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)),
                    if deadline.is_some() => Wake::Deadline,
                _ = ticker.tick() => Wake::Tick,
                item = items.recv() => Wake::Item(item),
            },
        };
        run.retry_pending();
        if let State::Ended(_) = &run.state {
            continue;
        }
        match wake {
            Wake::Command(command) => run.on_command(command, &mut commands),
            Wake::Deadline => run.state = State::Ended(SessionEnd::Stopped),
            Wake::Tick => run.on_tick(),
            Wake::Item(Some(item)) => run.on_item(item, &mut items, &mut commands).await,
            Wake::Item(None) => {
                let text = pump.stopped_unexpectedly().await;
                run.fail(text);
            }
        }
    };
    pump.shut_down().await;

    let stats = run.tracker.snapshot();
    run.stats.send_replace(stats.clone());
    let end_name = match &end {
        SessionEnd::Stopped => "stopped",
        SessionEnd::Failed(_) => "failed",
    };
    info!(
        end = end_name,
        connections = run.connections,
        received = stats.received,
        stored = stats.stored,
        filtered_out = stats.filtered_out,
        ui_dropped = stats.ui_dropped,
        elapsed_ms = millis(started.elapsed()),
        "Session ended"
    );
    if let SessionEnd::Failed(error) = &end {
        info!(error = %error, "The session failed");
    }
    Ok(SessionSummary {
        stats,
        end,
        connections: run.connections,
        drops: run.drops,
        last_error: run.last_error,
    })
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Now, cut to the millisecond.
fn now_to_the_millisecond() -> DateTime<Utc> {
    let now = Utc::now();
    DateTime::from_timestamp_millis(now.timestamp_millis()).unwrap_or(now)
}

impl<S: MessageSink, R: LinkRequests> Run<S, R> {
    fn fail(&mut self, text: String) {
        self.state = State::Ended(SessionEnd::Failed(text));
    }

    fn stop_deadline(&self) -> Option<Instant> {
        match &self.state {
            State::Stopping { deadline } => Some(*deadline),
            State::Connecting { .. }
            | State::Subscribing
            | State::Subscribed
            | State::BackingOff { .. }
            | State::Ended(_) => None,
        }
    }

    /// Tries again what found no room before: the SUBSCRIBE, the DISCONNECT, and the waiting
    /// control events.
    fn retry_pending(&mut self) {
        if self.subscribe_pending {
            self.queue_subscribe();
        }
        if self.disconnect_pending {
            self.queue_disconnect();
        }
        self.outbox.flush();
    }

    fn queue_subscribe(&mut self) {
        match self.requests.subscribe(&self.subscriptions) {
            Ok(Queued::Yes) => self.subscribe_pending = false,
            Ok(Queued::Full) => self.subscribe_pending = true,
            Err(error) => {
                self.subscribe_pending = false;
                self.fail(error.to_string());
            }
        }
    }

    fn queue_disconnect(&mut self) {
        match self.requests.disconnect() {
            Ok(Queued::Yes) => self.disconnect_pending = false,
            Ok(Queued::Full) => self.disconnect_pending = true,
            Err(_) => {
                self.disconnect_pending = false;
                self.state = State::Ended(SessionEnd::Stopped);
            }
        }
    }

    /// A command, or `None` for a command channel with no sender left, which counts as one
    /// `Stop`.
    fn on_command(&mut self, command: Option<SessionCommand>, commands: &mut Commands) {
        match command {
            Some(SessionCommand::UpdateFilters(filters)) => {
                let (text_mode, rules) = match &filters.text {
                    None => ("none", 0),
                    Some(TextFilter::Contains(keywords)) => ("contains", keywords.len()),
                    Some(TextFilter::Regex(_)) => ("regex", 1),
                };
                info!(text_mode, rules, "Applied new capture filters");
                self.filters = filters;
            }
            Some(SessionCommand::Stop) => self.on_stop(),
            None => {
                commands.open = false;
                self.on_stop();
            }
        }
    }

    fn on_stop(&mut self) {
        if !self.stop_logged {
            info!("Stop requested");
            self.stop_logged = true;
        }
        match &self.state {
            State::Connecting { .. } | State::BackingOff { .. } => {
                self.state = State::Ended(SessionEnd::Stopped);
            }
            State::Subscribing | State::Subscribed => {
                self.subscribe_pending = false;
                self.state = State::Stopping {
                    deadline: Instant::now() + STOP_GRACE,
                };
                self.queue_disconnect();
            }
            State::Stopping { .. } | State::Ended(_) => {}
        }
    }

    fn on_tick(&mut self) {
        if let Some(recovery) = &self.recovery
            && recovery.connected_at.elapsed() >= STABLE_AFTER
        {
            info!(
                attempts = recovery.attempts,
                down_ms = millis(recovery.down),
                "Broker connection recovered"
            );
            self.recovery = None;
        }
        let snapshot = self.tracker.snapshot();
        if !self.cap_logged && snapshot.untracked_source_events > 0 {
            info!(
                cap = SOURCE_CAP.get(),
                "Per-topic statistics are full; later topics are counted together"
            );
            self.cap_logged = true;
        }
        self.stats.send_replace(snapshot);
    }

    async fn on_item(
        &mut self,
        item: PumpItem,
        items: &mut mpsc::Receiver<PumpItem>,
        commands: &mut Commands,
    ) {
        match item {
            PumpItem::Event(LinkEvent::ConnAck { .. }) => self.on_connack(commands).await,
            PumpItem::Event(LinkEvent::SubAck { granted }) => {
                self.on_suback(granted, commands).await;
            }
            PumpItem::Event(LinkEvent::Publish(publish)) => {
                self.on_publishes(publish, items, commands).await;
            }
            PumpItem::Event(LinkEvent::DisconnectWritten) => self.on_disconnect_written(),
            PumpItem::Event(
                LinkEvent::PublishWritten
                | LinkEvent::PubAck
                | LinkEvent::PubComp
                | LinkEvent::Other,
            ) => {}
            PumpItem::Lost {
                error,
                retry_in,
                ever_connected,
                short_lived,
            } => {
                self.on_lost(error, retry_in, ever_connected, short_lived, commands)
                    .await;
            }
            PumpItem::Fatal(error) => self.on_fatal(&error),
        }
    }

    async fn on_connack(&mut self, commands: &mut Commands) {
        let outage_began = match &self.state {
            State::BackingOff { since, .. } => Some(*since),
            State::Connecting { .. } | State::Subscribing | State::Subscribed => None,
            State::Stopping { .. } | State::Ended(_) => return,
        };
        let reconnect = self.connections > 0;
        let attempts = std::mem::take(&mut self.lost_since_connack);
        self.connections = self.connections.saturating_add(1);
        self.state = State::Subscribing;
        self.stray_suback_logged = false;
        self.recovery = outage_began.map(|since| Recovery {
            attempts,
            down: since.elapsed(),
            connected_at: Instant::now(),
        });
        self.queue_subscribe();
        info!(reconnect, attempts, "Connected to the broker");
        self.tell(
            Control::Connected {
                reconnect,
                attempts,
            },
            commands,
        )
        .await;
    }

    async fn on_suback(&mut self, codes: Vec<Option<Qos>>, commands: &mut Commands) {
        let accepted = match &self.state {
            State::Subscribing => !self.subscribe_pending,
            State::Connecting { .. }
            | State::Subscribed
            | State::BackingOff { .. }
            | State::Stopping { .. } => false,
            State::Ended(_) => return,
        };
        if !accepted {
            if !self.stray_suback_logged {
                debug!("Ignored an unexpected SUBACK");
                self.stray_suback_logged = true;
            }
            return;
        }
        if codes.len() != self.subscriptions.len() {
            self.fail(format!(
                "The broker answered the subscription with {} results for {} topic filters",
                codes.len(),
                self.subscriptions.len()
            ));
            return;
        }
        let mut granted = Vec::new();
        let mut refused = Vec::new();
        let mut refused_indexes = Vec::new();
        let mut downgraded: usize = 0;
        for (index, ((filter, asked), code)) in self.subscriptions.iter().zip(codes).enumerate() {
            match code {
                Some(given) => {
                    if given.level() < asked.level() {
                        downgraded += 1;
                    }
                    granted.push((filter.clone(), given));
                }
                None => {
                    refused.push(filter.clone());
                    refused_indexes.push(index);
                }
            }
        }
        if granted.is_empty() {
            self.fail("The broker refused every topic filter".to_owned());
            return;
        }
        info!(
            granted = granted.len(),
            refused = refused.len(),
            downgraded,
            "Subscribed"
        );
        if self.last_refused.as_ref() != Some(&refused_indexes) {
            for index in &refused_indexes {
                info!(filter_index = index, "The broker refused a topic filter");
            }
        }
        self.last_refused = Some(refused_indexes);
        self.stray_suback_logged = false;
        self.state = State::Subscribed;
        self.tell(Control::Subscribed { granted, refused }, commands)
            .await;
    }

    /// Stores `first` and the publications queued behind it, at most [`PUMP_CAPACITY`] of them,
    /// with one call to the sink, and shows what was stored. The first queued item that is not a
    /// publication is held for the run loop.
    async fn on_publishes(
        &mut self,
        first: IncomingPublish,
        items: &mut mpsc::Receiver<PumpItem>,
        commands: &mut Commands,
    ) {
        let mut batch = vec![self.receive(first)];
        while batch.len() <= PUMP_CAPACITY {
            match items.try_recv() {
                Ok(PumpItem::Event(LinkEvent::Publish(publish))) => {
                    batch.push(self.receive(publish));
                }
                Ok(other) => {
                    self.held = Some(other);
                    break;
                }
                Err(_) => break,
            }
        }

        let (stored, error) = self.sink.store_all(batch).await;
        for message in stored {
            self.on_stored(message, commands).await;
        }
        if let Some(error) = error {
            self.fail(format!("{error:#}"));
        }
    }

    /// Stamps `publish` with the time of arrival and counts it as received.
    fn receive(&self, publish: IncomingPublish) -> ReceivedMessage {
        let received_at = now_to_the_millisecond();
        let received = ReceivedMessage::from_publish(publish, received_at);
        self.tracker
            .record_received(&received.topic, received_at, None);
        received
    }

    async fn on_stored(&mut self, message: MqttMessage, commands: &mut Commands) {
        self.tracker.record_stored();
        trace!(
            sequence = message.sequence,
            bytes = message.payload_bytes,
            "Stored a message"
        );
        if self.filters.matches(&message) {
            let bytes = view_bytes(&message);
            let message = Box::new(message);
            self.show(
                bytes,
                move |permit| SessionEvent::Message { message, permit },
                commands,
            )
            .await;
        } else {
            self.tracker.record_filtered();
            let topic = message.topic;
            self.show(
                topic.len(),
                move |permit| SessionEvent::Skipped {
                    topic,
                    reason: SkipReason::Filtered,
                    permit,
                },
                commands,
            )
            .await;
        }
    }

    fn on_disconnect_written(&mut self) {
        match &self.state {
            State::Stopping { .. } => self.state = State::Ended(SessionEnd::Stopped),
            State::Connecting { .. }
            | State::Subscribing
            | State::Subscribed
            | State::BackingOff { .. }
            | State::Ended(_) => {}
        }
    }

    async fn on_lost(
        &mut self,
        error: String,
        retry_in: Duration,
        ever_connected: bool,
        short_lived: u32,
        commands: &mut Commands,
    ) {
        let (since, mut logged, attempt) = match &self.state {
            State::Connecting { attempt } => (Instant::now(), None, *attempt),
            State::Subscribing | State::Subscribed => {
                self.drops = self.drops.saturating_add(1);
                (
                    Instant::now(),
                    None,
                    self.lost_since_connack.saturating_add(1),
                )
            }
            State::BackingOff { since, last_error } => (
                *since,
                Some(last_error.clone()),
                self.lost_since_connack.saturating_add(1),
            ),
            State::Stopping { .. } => {
                self.state = State::Ended(SessionEnd::Stopped);
                return;
            }
            State::Ended(_) => return,
        };
        log_connection_error(error.clone(), retry_in, attempt, &mut logged);
        self.state = State::BackingOff {
            since,
            last_error: error.clone(),
        };
        self.last_error = Some(error.clone());
        self.lost_since_connack = self.lost_since_connack.saturating_add(1);
        self.subscribe_pending = false;
        self.recovery = None;

        let unstable = short_lived >= UNSTABLE_AFTER && !self.unstable_reported;
        if short_lived < UNSTABLE_AFTER {
            self.unstable_reported = false;
        }
        if unstable {
            self.unstable_reported = true;
            if self.typed_client_id {
                info!(
                    drops = short_lived,
                    client_id_source = "typed",
                    "The broker closes the connection soon after it opens; a refused \
                     subscription or another client using the same client id can cause this"
                );
            } else {
                info!(
                    drops = short_lived,
                    client_id_source = "generated",
                    "The broker closes the connection soon after it opens; a refused \
                     subscription can cause this"
                );
            }
        }

        self.tell(
            Control::ConnectionLost {
                error,
                retry_in,
                ever_connected,
            },
            commands,
        )
        .await;
        if unstable {
            self.tell(
                Control::Unstable {
                    drops: short_lived,
                    typed_client_id: self.typed_client_id,
                },
                commands,
            )
            .await;
        }
    }

    fn on_fatal(&mut self, error: &LinkError) {
        match &self.state {
            State::Stopping { .. } => self.state = State::Ended(SessionEnd::Stopped),
            State::Connecting { .. }
            | State::Subscribing
            | State::Subscribed
            | State::BackingOff { .. } => {
                if let LinkError::PacketTooLarge { bytes } = error {
                    info!(
                        bytes,
                        limit = MAX_INCOMING_PACKET_BYTES,
                        "A message over the packet limit ended the session"
                    );
                }
                self.fail(error.to_string());
            }
            State::Ended(_) => {}
        }
    }

    /// Whether an event may wait for room: only in the lossless view, with a consumer, before
    /// any stop.
    fn may_wait(&self) -> bool {
        let lossless = match self.outbox.view_delivery() {
            ViewDelivery::Lossless => true,
            ViewDelivery::Lossy => false,
        };
        let before_stop = match &self.state {
            State::Connecting { .. }
            | State::Subscribing
            | State::Subscribed
            | State::BackingOff { .. } => true,
            State::Stopping { .. } | State::Ended(_) => false,
        };
        lossless && before_stop && self.outbox.is_open()
    }

    /// Waits for room for one event while the session [may wait](Self::may_wait), taking
    /// commands meanwhile. `None` means the event must go out without waiting.
    async fn wait_for_room(
        &mut self,
        view_bytes: Option<usize>,
        commands: &mut Commands,
    ) -> Option<Room> {
        while self.may_wait() {
            let room = self.outbox.room(view_bytes);
            tokio::select! {
                biased;
                command = commands.rx.recv(), if commands.open => {
                    self.on_command(command, commands);
                }
                room = room => {
                    if room.is_none() {
                        self.outbox.close();
                    }
                    return room;
                }
            }
        }
        None
    }

    /// Reports a control event.
    async fn tell(&mut self, control: Control, commands: &mut Commands) {
        match self.wait_for_room(None, commands).await {
            Some(room) => {
                room.slot.send(control.into_event());
            }
            None => self.outbox.control(control),
        }
    }

    /// Reports a view event that holds `bytes`.
    async fn show(
        &mut self,
        bytes: usize,
        build: impl FnOnce(ViewPermit) -> SessionEvent,
        commands: &mut Commands,
    ) {
        if let Some(room) = self.wait_for_room(Some(bytes), commands).await {
            room.slot.send(build(room.permit));
            return;
        }
        match self.outbox.view(bytes, build) {
            Shown::Sent | Shown::Closed => {}
            Shown::Dropped => self.tracker.record_ui_dropped(),
        }
    }
}
