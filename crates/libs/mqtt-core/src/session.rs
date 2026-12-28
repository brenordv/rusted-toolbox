//! The subscriber session: connects, subscribes on every CONNACK, reconnects with backoff,
//! stores each message through its sink, and reports events and statistics over channels.

use crate::connection::{BrokerTarget, Qos, TopicFilter};
use crate::link::{BrokerLink, RumqttLink};
use crate::models::{MqttMessage, ReceivedMessage};
use chrono::Utc;
use common_capture::command::CaptureCommand;
use common_capture::filters::CaptureFilters;
use common_capture::stats::{StatsSnapshot, StatsTracker};
use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, mpsc, watch};

pub mod backoff;
mod outbox;
mod pending;
mod run;
#[cfg(test)]
mod tests;

/// Capacity of the events channel.
pub const EVENT_CHANNEL_CAPACITY: usize = 1024;
/// How often statistics are published. Fixed: no flag, no config field.
pub const STATS_INTERVAL: Duration = Duration::from_secs(1);
/// Lossy view: the events channel keeps this many slots for control events.
pub const CONTROL_RESERVE: usize = 64;
/// At most this many bytes held by queued view events at once: the topic, the body, and the raw
/// payload of each. Both views take permits from it: the lossy view drops what does not fit, the
/// lossless view waits for room.
pub const VIEW_BYTE_BUDGET: usize = 64 * 1024 * 1024;
/// How long a stop waits for its DISCONNECT to be written before the run ends anyway.
pub const STOP_GRACE: Duration = Duration::from_secs(2);
/// A connection that lasts this long counts as recovered.
pub const STABLE_AFTER: Duration = Duration::from_secs(30);
/// Per-topic statistics: at most this many topics (1,000). Later topics are counted together.
pub const SOURCE_CAP: NonZeroUsize = NonZeroUsize::MIN.saturating_add(999);

/// Capacity of the command channel.
const COMMAND_CHANNEL_CAPACITY: usize = 16;

/// How view events (`Message`, `Skipped`) reach the consumer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewDelivery {
    /// Every view event is delivered in order, so a slow consumer slows the read. Nothing is
    /// dropped before `Stop`. While the session waits for room it still takes commands, so
    /// `Stop` is always seen. Once it is stopping nothing waits: a view event that finds no
    /// room is dropped and counted in `ui_dropped`.
    Lossless,
    /// View events never wait. One is sent only when the channel has more than
    /// [`CONTROL_RESERVE`] free slots and [`VIEW_BYTE_BUDGET`] has room for it; otherwise it is
    /// dropped and counted in `ui_dropped`. The sink holds every message either way.
    Lossy,
}

/// What a session needs to run. `Debug` shows the target without its credentials and the number
/// of topic filters, never their text.
pub struct SessionConfig {
    pub target: BrokerTarget,
    /// At least one.
    pub subscriptions: Vec<(TopicFilter, Qos)>,
    /// Applied to each stored message. A time filter compares the receive time with its bound,
    /// which says nothing useful on a live read, so pass a text filter only.
    pub initial_filters: CaptureFilters,
    pub view: ViewDelivery,
}

impl fmt::Debug for SessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionConfig")
            .field("target", &self.target)
            .field("subscriptions", &self.subscriptions.len())
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

/// What a consumer can ask of a running session.
#[derive(Clone, Debug)]
pub enum SessionCommand {
    /// Replaces the filters for messages received after it; stored messages stay.
    UpdateFilters(CaptureFilters),
    /// Ends the session with [`SessionEnd::Stopped`]; a no-op once stopping.
    Stop,
}

impl CaptureCommand for SessionCommand {
    fn stop() -> Self {
        Self::Stop
    }

    fn update_filters(filters: CaptureFilters) -> Self {
        Self::UpdateFilters(filters)
    }
}

/// Why a stored message is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Filtered,
}

/// A queued view event's share of [`VIEW_BYTE_BUDGET`], given back when the event is dropped.
/// Its size is the bytes the event holds, at most the whole budget, so one event larger than the
/// budget still passes once nothing else is queued.
#[derive(Debug)]
pub struct ViewPermit(Option<OwnedSemaphorePermit>);

impl ViewPermit {
    /// A permit that holds nothing, for building a view event outside a session.
    pub fn none() -> Self {
        Self(None)
    }

    /// The bytes of the budget this permit holds.
    pub fn held_bytes(&self) -> usize {
        self.0.as_ref().map_or(0, OwnedSemaphorePermit::num_permits)
    }
}

/// What a session reports. `Message` and `Skipped` are view events; the others are control
/// events. A failure that ends the session is not an event: it is the run's
/// [`SessionSummary::end`]. `Debug` shows lengths and counts, never a topic or a body.
pub enum SessionEvent {
    /// Each CONNACK: the first one and every reconnect. `attempts` counts the `ConnectionLost`
    /// events since the previous CONNACK: 0 on a first connect that worked at once.
    Connected { reconnect: bool, attempts: u32 },
    /// The connection's SUBACK: the filters the broker granted, each with the QoS it granted,
    /// and the filters it refused.
    Subscribed {
        granted: Vec<(TopicFilter, Qos)>,
        refused: Vec<TopicFilter>,
    },
    /// A stored message that passed the filters.
    Message {
        message: Box<MqttMessage>,
        permit: ViewPermit,
    },
    /// A stored message that is not shown.
    Skipped {
        topic: String,
        reason: SkipReason,
        permit: ViewPermit,
    },
    /// The connection dropped or could not be made; the session retries after `retry_in`.
    /// `ever_connected` is false before the first CONNACK.
    ConnectionLost {
        error: String,
        retry_in: Duration,
        ever_connected: bool,
    },
    /// The third connection in a row that the broker closed soon after it opened, once per
    /// streak.
    Unstable { drops: u32, typed_client_id: bool },
}

impl fmt::Debug for SessionEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connected {
                reconnect,
                attempts,
            } => f
                .debug_struct("Connected")
                .field("reconnect", reconnect)
                .field("attempts", attempts)
                .finish(),
            Self::Subscribed { granted, refused } => f
                .debug_struct("Subscribed")
                .field("granted", &granted.len())
                .field("refused", &refused.len())
                .finish(),
            Self::Message { message, .. } => {
                f.debug_struct("Message").field("message", message).finish()
            }
            Self::Skipped { topic, reason, .. } => f
                .debug_struct("Skipped")
                .field("topic_bytes", &topic.len())
                .field("reason", reason)
                .finish(),
            Self::ConnectionLost {
                error,
                retry_in,
                ever_connected,
            } => f
                .debug_struct("ConnectionLost")
                .field("error", error)
                .field("retry_in", retry_in)
                .field("ever_connected", ever_connected)
                .finish(),
            Self::Unstable {
                drops,
                typed_client_id,
            } => f
                .debug_struct("Unstable")
                .field("drops", drops)
                .field("typed_client_id", typed_client_id)
                .finish(),
        }
    }
}

/// The consumer's ends of a session's channels.
pub struct SessionChannels {
    pub commands: mpsc::Sender<SessionCommand>,
    pub events: mpsc::Receiver<SessionEvent>,
    pub stats: watch::Receiver<StatsSnapshot>,
}

/// How a session ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEnd {
    Stopped,
    Failed(String),
}

/// What a finished session reports.
#[derive(Clone, Debug)]
pub struct SessionSummary {
    pub stats: StatsSnapshot,
    pub end: SessionEnd,
    /// CONNACKs seen; 0 means it never connected.
    pub connections: u32,
    /// Times an open connection was lost before a stop and could be tried again, also when no
    /// reconnect followed.
    pub drops: u32,
    /// The last connection error, for a summary that says why a session never connected.
    pub last_error: Option<String>,
}

/// Where the session puts what it receives.
pub trait MessageSink: Send + Sync + 'static {
    /// Stores `received` durably and returns it numbered: the sink assigns the sequence in the
    /// same write. Must be cancel-safe: dropping the future completes or discards the write,
    /// never half of it.
    fn store(
        &self,
        received: ReceivedMessage,
    ) -> impl Future<Output = anyhow::Result<MqttMessage>> + Send;

    /// Stores `batch` in its order and returns the messages it stored, in that order, with the
    /// error that kept anything else from being written. Every returned message is durable,
    /// also beside an error. As cancel-safe as [`store`](Self::store).
    fn store_all(
        &self,
        batch: Vec<ReceivedMessage>,
    ) -> impl Future<Output = (Vec<MqttMessage>, Option<anyhow::Error>)> + Send {
        async move {
            let mut stored = Vec::with_capacity(batch.len());
            for received in batch {
                match self.store(received).await {
                    Ok(message) => stored.push(message),
                    Err(error) => return (stored, Some(error)),
                }
            }
            (stored, None)
        }
    }
}

/// Builds sessions.
pub struct Session;

impl Session {
    /// Prepares a session over a real broker connection. Nothing happens until the run future
    /// is polled; it resolves on `Stop` or on a failure that ends the session. How it ended is
    /// in [`SessionSummary::end`]; the future's own error is a config that cannot run at all.
    pub fn build<S: MessageSink>(
        config: SessionConfig,
        sink: S,
    ) -> (
        SessionChannels,
        impl Future<Output = anyhow::Result<SessionSummary>> + Send + 'static,
    ) {
        let link = RumqttLink::new(&config.target);
        Self::build_with(config, sink, link)
    }

    /// The same over any link.
    pub fn build_with<S: MessageSink, L: BrokerLink>(
        config: SessionConfig,
        sink: S,
        link: L,
    ) -> (
        SessionChannels,
        impl Future<Output = anyhow::Result<SessionSummary>> + Send + 'static,
    ) {
        let (commands_tx, commands_rx) = mpsc::channel(COMMAND_CHANNEL_CAPACITY);
        let (events_tx, events_rx) = mpsc::channel(EVENT_CHANNEL_CAPACITY);
        let tracker = StatsTracker::with_source_cap(Utc::now(), SOURCE_CAP);
        let (stats_tx, stats_rx) = watch::channel(tracker.snapshot());
        let channels = SessionChannels {
            commands: commands_tx,
            events: events_rx,
            stats: stats_rx,
        };
        let ends = run::RunEnds {
            commands: commands_rx,
            events: events_tx,
            stats: stats_tx,
            tracker,
        };
        (channels, run::run(config, sink, link, ends))
    }
}
