//! The demo's broker: a made-up [`BrokerLink`] that answers the connect and the subscription,
//! then sends readings of a small home, and that confirms every message published to it. It opens
//! no socket, and it sends the same topics whatever the topic filters are.

use mqtt_core::connection::{Qos, Topic, TopicFilter};
use mqtt_core::link::{
    BrokerLink, IncomingPublish, LinkError, LinkEvent, LinkEvents, LinkRequests, Queued,
};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

/// How long the first connect takes.
const CONNECT_TAKES: Duration = Duration::from_millis(300);
/// The readings a burst sends: 5 seconds of them.
const BURST_READINGS: u32 = 10_000;
/// How long the connection lasts before the outage.
const OUTAGE_AFTER: Duration = Duration::from_secs(6);
const OUTAGE_TAKES: Duration = Duration::from_secs(2);
/// The error the outage gives, worded as the operating system words one.
const OUTAGE_ERROR: &str = "connection reset by peer";

/// The topic of the one retained message.
const STATUS_TOPIC: &str = "home/status";
/// Each reading's topic, the name of its value, and the middle of the values it takes.
const SENSORS: [(&str, &str, f64); 5] = [
    ("home/kitchen/temperature", "celsius", 21.4),
    ("home/kitchen/humidity", "percent", 48.0),
    ("home/office/temperature", "celsius", 22.8),
    ("home/office/humidity", "percent", 41.5),
    ("home/garage/temperature", "celsius", 14.2),
];

/// Whether the broker drops its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outage {
    Never,
    /// Once, [`OUTAGE_AFTER`] into the first connection, for [`OUTAGE_TAKES`].
    Once,
}

/// How fast the readings come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Eight a second.
    Steady,
    /// 2,000 a second, and none after [`BURST_READINGS`].
    Burst,
}

impl Pace {
    /// The time from one message to the next.
    fn every(self) -> Duration {
        match self {
            Self::Steady => Duration::from_millis(125),
            Self::Burst => Duration::from_micros(500),
        }
    }

    /// Whether another reading follows the first `sent`.
    fn goes_on(self, sent: u32) -> bool {
        match self {
            Self::Steady => true,
            Self::Burst => sent < BURST_READINGS,
        }
    }
}

/// A broker for one connection.
pub struct DemoBroker {
    outage: Outage,
    pace: Pace,
}

impl DemoBroker {
    /// A broker that sends its readings at [`Pace::Steady`].
    pub fn new(outage: Outage) -> Self {
        Self {
            outage,
            pace: Pace::Steady,
        }
    }

    /// The same broker, its readings at `pace`.
    pub fn at_pace(self, pace: Pace) -> Self {
        Self { pace, ..self }
    }
}

impl BrokerLink for DemoBroker {
    type Requests = DemoRequests;
    type Events = DemoEvents;

    fn split(self) -> (DemoRequests, DemoEvents) {
        let (tx, requests) = mpsc::unbounded_channel();
        let events = DemoEvents {
            requests,
            outage: self.outage,
            pace: self.pace,
            line: Line::Down {
                back_at: Instant::now() + CONNECT_TAKES,
            },
            readings: 0,
            confirmation: None,
        };
        (DemoRequests(tx), events)
    }
}

/// What the client asked for.
enum Request {
    /// One entry per topic filter.
    Subscribe(Vec<Qos>),
    /// A message at this level; the broker keeps nothing of it.
    Publish(Qos),
    Disconnect,
}

/// The request half: hands each request to the event half.
#[derive(Clone)]
pub struct DemoRequests(mpsc::UnboundedSender<Request>);

impl DemoRequests {
    fn queue(&self, request: Request) -> Result<Queued, LinkError> {
        match self.0.send(request) {
            Ok(()) => Ok(Queued::Yes),
            Err(_) => Err(LinkError::Closed),
        }
    }
}

impl LinkRequests for DemoRequests {
    fn subscribe(&self, filters: &[(TopicFilter, Qos)]) -> Result<Queued, LinkError> {
        self.queue(Request::Subscribe(
            filters.iter().map(|(_, qos)| *qos).collect(),
        ))
    }

    fn publish(
        &self,
        _topic: &Topic,
        qos: Qos,
        _retain: bool,
        _payload: Vec<u8>,
    ) -> Result<Queued, LinkError> {
        self.queue(Request::Publish(qos))
    }

    fn disconnect(&self) -> Result<Queued, LinkError> {
        self.queue(Request::Disconnect)
    }
}

/// The connection.
#[derive(Clone, Copy)]
enum Line {
    /// The next CONNACK comes at `back_at`.
    Down { back_at: Instant },
    Up {
        /// When the outage starts, if one does.
        drops_at: Option<Instant>,
        sends: Sends,
    },
}

/// What the broker sends next, and when.
#[derive(Clone, Copy)]
enum Sends {
    /// Nothing: no subscription yet, the last reading went out, or the session disconnected.
    Nothing,
    /// The retained message, which follows the subscription.
    Status(Instant),
    Reading(Instant),
}

impl Sends {
    fn at(self) -> Option<Instant> {
        match self {
            Self::Nothing => None,
            Self::Status(at) | Self::Reading(at) => Some(at),
        }
    }
}

/// The event half: the broker itself.
pub struct DemoEvents {
    requests: mpsc::UnboundedReceiver<Request>,
    /// The outage still to come.
    outage: Outage,
    pace: Pace,
    line: Line,
    /// How many readings went out.
    readings: u32,
    /// The confirmation of the message just taken, which comes right after it.
    confirmation: Option<LinkEvent>,
}

impl LinkEvents for DemoEvents {
    async fn next(&mut self) -> Result<LinkEvent, LinkError> {
        if let Some(confirmation) = self.confirmation.take() {
            return Ok(confirmation);
        }
        match self.line {
            Line::Down { back_at } => {
                sleep_until(back_at).await;
                Ok(self.connected())
            }
            Line::Up { drops_at, sends } => tokio::select! {
                biased;
                request = self.requests.recv() => self.answer(request, drops_at),
                _ = reached(drops_at) => {
                    self.line = Line::Down { back_at: Instant::now() + OUTAGE_TAKES };
                    Err(LinkError::Transient(OUTAGE_ERROR.to_owned()))
                }
                at = reached(sends.at()) => {
                    Ok(LinkEvent::Publish(self.message(sends, at, drops_at)))
                }
            },
        }
    }
}

impl DemoEvents {
    fn connected(&mut self) -> LinkEvent {
        let drops_at = match self.outage {
            Outage::Never => None,
            Outage::Once => Some(Instant::now() + OUTAGE_AFTER),
        };
        self.outage = Outage::Never;
        self.line = Line::Up {
            drops_at,
            sends: Sends::Nothing,
        };
        LinkEvent::ConnAck {
            session_present: false,
        }
    }

    /// The broker's answer to `request`; `None` when the request half is gone.
    fn answer(
        &mut self,
        request: Option<Request>,
        drops_at: Option<Instant>,
    ) -> Result<LinkEvent, LinkError> {
        match request {
            Some(Request::Subscribe(granted)) => {
                self.line = Line::Up {
                    drops_at,
                    sends: Sends::Status(Instant::now()),
                };
                Ok(LinkEvent::SubAck {
                    granted: granted.into_iter().map(Some).collect(),
                })
            }
            Some(Request::Publish(qos)) => {
                self.confirmation = match qos {
                    Qos::AtMostOnce => None,
                    Qos::AtLeastOnce => Some(LinkEvent::PubAck),
                    Qos::ExactlyOnce => Some(LinkEvent::PubComp),
                };
                Ok(LinkEvent::PublishWritten)
            }
            Some(Request::Disconnect) => {
                self.line = Line::Up {
                    drops_at: None,
                    sends: Sends::Nothing,
                };
                Ok(LinkEvent::DisconnectWritten)
            }
            None => Err(LinkError::Closed),
        }
    }

    /// The message `sends` names, due at `at`. The next reading is due one step of the pace
    /// later, whenever this one went out: the clock is coarser than the burst's steps.
    fn message(&mut self, sends: Sends, at: Instant, drops_at: Option<Instant>) -> IncomingPublish {
        let message = match sends {
            Sends::Nothing | Sends::Reading(_) => {
                let message = reading(self.readings);
                self.readings = self.readings.wrapping_add(1);
                message
            }
            Sends::Status(_) => status(),
        };
        let sends = if self.pace.goes_on(self.readings) {
            Sends::Reading(at + self.pace.every())
        } else {
            Sends::Nothing
        };
        self.line = Line::Up { drops_at, sends };
        message
    }
}

fn publish(topic: &str, body: String, retain: bool) -> IncomingPublish {
    IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain,
        dup: false,
        payload: body.into_bytes(),
    }
}

/// The one retained message.
pub(super) fn status() -> IncomingPublish {
    publish(STATUS_TOPIC, r#"{"state":"online"}"#.to_owned(), true)
}

/// Reading `number`: the sensors take turns, and each value moves up and down by at most 0.6.
pub(super) fn reading(number: u32) -> IncomingPublish {
    let sensors = SENSORS.len() as u32;
    let (topic, value, middle) = SENSORS[(number % sensors) as usize];
    let drift = f64::from(number / sensors * 7 % 13) / 10.0 - 0.6;
    let body = format!("{{\"{value}\":{:.1}}}", middle + drift);
    publish(topic, body, false)
}

/// Resolves at `at` and returns it; never for `None`.
async fn reached(at: Option<Instant>) -> Instant {
    match at {
        Some(at) => {
            sleep_until(at).await;
            at
        }
        None => std::future::pending().await,
    }
}
