//! The publisher: one run of a fixed body or a template, a number of times, paced or as fast as
//! the broker confirms.

use crate::connection::{BrokerTarget, MAX_PAYLOAD_BYTES, Qos, Topic};
use crate::link::{BrokerLink, RumqttLink};
use anyhow::bail;
use common_capture::pacing::{Pacing, checked_count};
use common_mock_data::template::Template;
use std::fmt;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

mod run;
#[cfg(test)]
mod tests;

/// Something outstanding and no write or confirmation for this long: one log line, and
/// [`PublishProgress::stalled`] set.
pub const ACK_STALL_WARN: Duration = Duration::from_secs(30);
/// The most publications queued and not yet confirmed at once: rumqttc's default in-flight
/// window.
pub const IN_FLIGHT: usize = 100;
/// Something outstanding and no write or confirmation for this long: the run fails.
pub const ACK_DEADLINE: Duration = Duration::from_secs(120);

/// The body of every publication: fixed, or a template rendered for each one.
pub enum PublishBody {
    Fixed(Vec<u8>),
    Template(Template),
}

/// One publish run. `Debug` shows the topic's length, the body's length or "template", the
/// count, the QoS, and retain, never the topic or the body.
pub struct PublishPlan {
    topic: Topic,
    body: PublishBody,
    count: u64,
    pacing: Pacing,
    qos: Qos,
    retain: bool,
}

impl PublishPlan {
    /// # Errors
    /// Fails for a `count` outside 1 to `MAX_SEND_COUNT`, for a fixed body over
    /// [`MAX_PAYLOAD_BYTES`], and for an empty fixed body without `retain`.
    pub fn new(
        topic: Topic,
        body: PublishBody,
        count: u64,
        pacing: Pacing,
        qos: Qos,
        retain: bool,
    ) -> anyhow::Result<Self> {
        let count = checked_count(count)?;
        if let PublishBody::Fixed(bytes) = &body {
            if bytes.len() > MAX_PAYLOAD_BYTES {
                bail!(
                    "The message is {} bytes; the largest message is {MAX_PAYLOAD_BYTES} bytes",
                    bytes.len()
                );
            }
            if bytes.is_empty() && !retain {
                bail!("An empty message only clears a retained message; add --retain");
            }
        }
        Ok(Self {
            topic,
            body,
            count,
            pacing,
            qos,
            retain,
        })
    }
}

impl fmt::Debug for PublishPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let body = match &self.body {
            PublishBody::Fixed(bytes) => format!("{} bytes", bytes.len()),
            PublishBody::Template(_) => "template".to_owned(),
        };
        f.debug_struct("PublishPlan")
            .field("topic_bytes", &self.topic.as_str().len())
            .field("body", &body)
            .field("count", &self.count)
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .finish_non_exhaustive()
    }
}

/// Where a publish run stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishProgress {
    /// Publications handed to the request queue.
    pub queued: u64,
    /// Publications written to the socket.
    pub sent: u64,
    /// QoS 0: equal to `sent`. QoS 1: PUBACKs. QoS 2: PUBCOMPs.
    pub confirmed: u64,
    pub elapsed: Duration,
    /// Something has been outstanding with no write or confirmation for [`ACK_STALL_WARN`].
    /// The next progress clears it. Never set while nothing is outstanding.
    pub stalled: bool,
}

/// How a publish run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublishEnd {
    Completed,
    Cancelled,
    Failed(String),
}

/// What a finished publish run reports.
#[derive(Clone, Debug)]
pub struct PublishSummary {
    pub sent: u64,
    pub confirmed: u64,
    pub elapsed: Duration,
    pub end: PublishEnd,
}

/// Connects, publishes the plan, waits for every confirmation, and disconnects. A run does not
/// reconnect: any connection error ends it. `cancel` is looked at between publications and
/// during every wait.
pub async fn publish(
    target: &BrokerTarget,
    plan: &PublishPlan,
    cancel: &AtomicBool,
    progress: impl FnMut(&PublishProgress) + Send,
) -> PublishSummary {
    run::run(
        RumqttLink::new(target),
        Some(target),
        plan,
        cancel,
        progress,
    )
    .await
}

/// The same over any link.
pub async fn publish_with<L: BrokerLink>(
    link: L,
    plan: &PublishPlan,
    cancel: &AtomicBool,
    progress: impl FnMut(&PublishProgress) + Send,
) -> PublishSummary {
    run::run(link, None, plan, cancel, progress).await
}
