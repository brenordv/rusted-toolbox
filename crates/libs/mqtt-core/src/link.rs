//! The seam between this crate and the broker connection: a request half that queues packets
//! and an event half that owns the connection, driven by a pump task of its own.

use crate::connection::{MAX_INCOMING_PACKET_BYTES, Qos, Topic, TopicFilter};
use std::fmt;
use std::future::Future;

mod pump;
mod rumqtt;
#[cfg(any(test, feature = "test-support"))]
pub mod scripted;

pub(crate) use pump::{PUMP_CAPACITY, PumpItem, PumpTask, Reconnect};
pub(crate) use rumqtt::RumqttLink;

/// A received PUBLISH. `Debug` shows the QoS, the flags, and the lengths of the topic and the
/// payload, never their content.
#[derive(Clone, PartialEq, Eq)]
pub struct IncomingPublish {
    pub topic: String,
    pub qos: Qos,
    pub retain: bool,
    pub dup: bool,
    pub payload: Vec<u8>,
}

impl fmt::Debug for IncomingPublish {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IncomingPublish")
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .field("dup", &self.dup)
            .field("topic_bytes", &self.topic.len())
            .field("payload_bytes", &self.payload.len())
            .finish()
    }
}

/// Whether a request went into the connection's request queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Yes,
    /// The queue had no room; the request was not taken and can be tried again.
    Full,
}

/// The request half: queues packets for the connection. Cloneable, and no call waits.
pub trait LinkRequests: Clone + Send + Sync + 'static {
    /// One SUBSCRIBE for every filter.
    ///
    /// # Errors
    /// Fails when the link can take no more requests.
    fn subscribe(&self, filters: &[(TopicFilter, Qos)]) -> Result<Queued, LinkError>;

    /// One PUBLISH.
    ///
    /// # Errors
    /// Fails when the link can take no more requests.
    fn publish(
        &self,
        topic: &Topic,
        qos: Qos,
        retain: bool,
        payload: Vec<u8>,
    ) -> Result<Queued, LinkError>;

    /// A DISCONNECT.
    ///
    /// # Errors
    /// Fails when the link can take no more requests.
    fn disconnect(&self) -> Result<Queued, LinkError>;
}

/// The event half: owns the connection. `next` drives it and returns what happened; after an
/// error the next call connects again.
pub trait LinkEvents: Send + 'static {
    fn next(&mut self) -> impl Future<Output = Result<LinkEvent, LinkError>> + Send;
}

/// A broker link is the pair of halves.
pub trait BrokerLink: Send + 'static {
    type Requests: LinkRequests;
    type Events: LinkEvents;

    fn split(self) -> (Self::Requests, Self::Events);
}

/// What the connection reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    ConnAck {
        session_present: bool,
    },
    /// One entry per filter of the SUBSCRIBE, in its order; `None` is a refused filter.
    SubAck {
        granted: Vec<Option<Qos>>,
    },
    Publish(IncomingPublish),
    /// A PUBLISH written to the socket, at any QoS.
    PublishWritten,
    PubAck,
    PubComp,
    DisconnectWritten,
    /// Anything else: pings, PUBREC, PUBREL, a SUBSCRIBE written.
    Other,
}

/// A connection failure, sorted by what the caller should do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// Worth a retry after a wait: I/O, timeouts, an aborted connection, a broker that says it
    /// is unavailable.
    Transient(String),
    /// Will not fix itself: the broker refused the CONNECT.
    Refused(String),
    /// A TLS failure. A session treats it as final before its first CONNACK and as transient
    /// after it.
    Tls(String),
    /// An incoming packet over [`MAX_INCOMING_PACKET_BYTES`].
    PacketTooLarge { bytes: usize },
    /// An outgoing packet over the outgoing limit.
    OutgoingTooLarge { bytes: usize, max: usize },
    /// The link is gone.
    Closed,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transient(text) | Self::Refused(text) | Self::Tls(text) => f.write_str(text),
            Self::PacketTooLarge { bytes } => write!(
                f,
                "A message of {bytes} bytes arrived; mqtt accepts at most \
                 {MAX_INCOMING_PACKET_BYTES} bytes per message, topic included (a 16 MiB payload \
                 plus the longest topic), and the broker connection was dropped. If it is a \
                 retained message it arrives on every connect: subscribe to narrower topic \
                 filters to find it, then clear it with mqtt publish --retain --message '' \
                 --topic TOPIC."
            ),
            Self::OutgoingTooLarge { bytes, max } => write!(
                f,
                "A publication of {bytes} bytes is over the {max}-byte packet limit"
            ),
            Self::Closed => f.write_str("the broker connection closed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_of_an_incoming_publish_shows_lengths_only() {
        let publish = IncomingPublish {
            topic: "marker/topic".to_owned(),
            qos: Qos::AtMostOnce,
            retain: false,
            dup: false,
            payload: b"marker-payload".to_vec(),
        };

        let shown = format!("{:?}", LinkEvent::Publish(publish));

        assert!(!shown.contains("marker"), "{shown}");
        assert!(shown.contains("topic_bytes: 12"), "{shown}");
        assert!(shown.contains("payload_bytes: 14"), "{shown}");
    }

    #[test]
    fn each_link_error_renders_its_text() {
        assert_eq!(
            LinkError::Transient("timed out".to_owned()).to_string(),
            "timed out"
        );
        assert_eq!(
            LinkError::Refused("refused".to_owned()).to_string(),
            "refused"
        );
        assert_eq!(
            LinkError::Tls("TLS failed: x".to_owned()).to_string(),
            "TLS failed: x"
        );
        assert_eq!(
            LinkError::Closed.to_string(),
            "the broker connection closed"
        );
        assert_eq!(
            LinkError::OutgoingTooLarge { bytes: 20, max: 10 }.to_string(),
            "A publication of 20 bytes is over the 10-byte packet limit"
        );
        let too_large = LinkError::PacketTooLarge { bytes: 99 }.to_string();
        assert!(
            too_large.starts_with("A message of 99 bytes arrived"),
            "{too_large}"
        );
        assert!(too_large.contains("at most 16842760 bytes"), "{too_large}");
        assert!(
            too_large.contains("mqtt publish --retain --message ''"),
            "{too_large}"
        );
    }
}
