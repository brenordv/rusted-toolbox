//! Checks against a real broker. Every test is ignored by default; the readme has the command
//! and the environment variables.

use common_capture::filters::CaptureFilters;
use common_capture::pacing::Pacing;
use mqtt_core::connection::{BrokerTarget, Qos, TargetInput, TlsChoice, Topic, TopicFilter};
use mqtt_core::models::{MqttMessage, ReceivedMessage};
use mqtt_core::publisher::{PublishBody, PublishEnd, PublishPlan, publish};
use mqtt_core::session::{
    MessageSink, Session, SessionChannels, SessionCommand, SessionConfig, SessionEnd, SessionEvent,
    SessionSummary, ViewDelivery,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;

const PLAIN_BROKER: &str = "MQTT_TEST_BROKER";
const TLS_BROKER: &str = "MQTT_TEST_BROKER_TLS";
const SELF_SIGNED_BROKER: &str = "MQTT_TEST_BROKER_SELF_SIGNED";
const SELF_SIGNED_CA: &str = "MQTT_TEST_BROKER_CA";
const PATIENCE: Duration = Duration::from_secs(15);

/// The broker address in `variable`, split into host and port.
fn broker(variable: &str) -> Option<(String, u16)> {
    let address = std::env::var(variable).ok()?;
    let (host, port) = address
        .rsplit_once(':')
        .unwrap_or_else(|| panic!("{variable} must be host:port"));
    let port = port
        .parse()
        .unwrap_or_else(|_| panic!("{variable} must end in a port number"));
    Some((host.to_owned(), port))
}

async fn target(address: &(String, u16), tls: TlsChoice) -> BrokerTarget {
    BrokerTarget::resolve(TargetInput {
        host: Some(address.0.clone()),
        port: Some(address.1),
        tls,
        ..TargetInput::default()
    })
    .await
    .unwrap()
}

async fn plain_target() -> BrokerTarget {
    let address = broker(PLAIN_BROKER)
        .unwrap_or_else(|| panic!("set {PLAIN_BROKER} to the host:port of a broker"));
    target(&address, TlsChoice::Off).await
}

/// A topic no other run uses.
fn fresh_topic(name: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("mqtt-core-live/{}-{nanos}/{name}", std::process::id())
}

#[derive(Clone, Default)]
struct CountingSink(std::sync::Arc<AtomicI64>);

impl MessageSink for CountingSink {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        Ok(received.with_sequence(self.0.fetch_add(1, Ordering::Relaxed)))
    }
}

struct Reader {
    channels: SessionChannels,
    run: JoinHandle<anyhow::Result<SessionSummary>>,
}

impl Reader {
    /// Starts a session on `filter` and returns once the broker granted the subscription.
    async fn subscribed(target: BrokerTarget, filter: &str) -> Self {
        let config = SessionConfig {
            target,
            subscriptions: vec![(TopicFilter::parse(filter).unwrap(), Qos::AtLeastOnce)],
            initial_filters: CaptureFilters::default(),
            view: ViewDelivery::Lossless,
        };
        let (channels, run) = Session::build(config, CountingSink::default());
        let mut reader = Self {
            channels,
            run: tokio::spawn(run),
        };
        loop {
            match reader.next().await {
                Some(SessionEvent::Subscribed { refused, .. }) => {
                    assert!(refused.is_empty(), "the broker refused the filter");
                    return reader;
                }
                Some(_) => {}
                None => panic!("the session ended before it subscribed"),
            }
        }
    }

    async fn next(&mut self) -> Option<SessionEvent> {
        tokio::time::timeout(PATIENCE, self.channels.events.recv())
            .await
            .expect("the session went quiet")
    }

    async fn message(&mut self) -> MqttMessage {
        loop {
            match self.next().await {
                Some(SessionEvent::Message { message, .. }) => return *message,
                Some(_) => {}
                None => panic!("the session ended before a message arrived"),
            }
        }
    }

    /// Whether a message arrives within `wait`.
    async fn hears_one_within(&mut self, wait: Duration) -> bool {
        let heard = async {
            loop {
                match self.channels.events.recv().await {
                    Some(SessionEvent::Message { .. }) => return true,
                    Some(_) => {}
                    None => return false,
                }
            }
        };
        tokio::time::timeout(wait, heard).await.unwrap_or(false)
    }

    async fn stop(self) -> SessionSummary {
        self.channels
            .commands
            .send(SessionCommand::Stop)
            .await
            .unwrap();
        self.run.await.unwrap().unwrap()
    }
}

async fn publish_one(target: &BrokerTarget, topic: &str, body: &[u8], retain: bool) {
    let plan = PublishPlan::new(
        Topic::parse(topic).unwrap(),
        PublishBody::Fixed(body.to_vec()),
        1,
        Pacing::batched(),
        Qos::AtLeastOnce,
        retain,
    )
    .unwrap();

    let summary = publish(target, &plan, &AtomicBool::new(false), |_| {}).await;

    assert_eq!(summary.end, PublishEnd::Completed);
    assert_eq!((summary.sent, summary.confirmed), (1, 1));
}

#[tokio::test]
#[ignore = "needs a broker in MQTT_TEST_BROKER"]
async fn a_qos_1_publication_is_read_back_by_a_session_subscribed_first() {
    let target = plain_target().await;
    let topic = fresh_topic("round-trip");
    let mut reader = Reader::subscribed(target.clone(), &topic).await;

    publish_one(&target, &topic, b"hello from the live suite", false).await;
    let message = reader.message().await;
    let summary = reader.stop().await;

    assert_eq!(message.topic, topic);
    assert_eq!(message.body, "hello from the live suite");
    assert!(!message.retain);
    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.stats.stored, 1);
}

#[tokio::test]
#[ignore = "needs a broker in MQTT_TEST_BROKER"]
async fn a_retained_message_reaches_a_new_session_and_an_empty_one_clears_it() {
    let target = plain_target().await;
    let topic = fresh_topic("retained");

    publish_one(&target, &topic, b"kept by the broker", true).await;
    let mut reader = Reader::subscribed(target.clone(), &topic).await;
    let retained = reader.message().await;
    reader.stop().await;
    publish_one(&target, &topic, b"", true).await;
    let mut later = Reader::subscribed(target.clone(), &topic).await;
    let heard = later.hears_one_within(Duration::from_secs(2)).await;
    later.stop().await;

    assert_eq!(retained.body, "kept by the broker");
    assert!(retained.retain);
    assert!(!heard, "the retained message was not cleared");
}

#[tokio::test]
#[ignore = "needs a broker in MQTT_TEST_BROKER"]
async fn a_20_kib_payload_round_trips() {
    let target = plain_target().await;
    let topic = fresh_topic("large");
    let body = vec![b'k'; 20 * 1024];
    let mut reader = Reader::subscribed(target.clone(), &topic).await;

    publish_one(&target, &topic, &body, false).await;
    let message = reader.message().await;
    reader.stop().await;

    assert_eq!(message.payload_bytes, 20 * 1024);
    assert_eq!(message.body.as_bytes(), body);
}

#[tokio::test]
#[ignore = "needs a TLS broker in MQTT_TEST_BROKER_TLS"]
async fn a_session_with_the_system_roots_connects_to_a_tls_broker() {
    let Some(address) = broker(TLS_BROKER) else {
        panic!("set {TLS_BROKER} to the host:port of a TLS broker with a public certificate");
    };
    let target = target(&address, TlsChoice::SystemRoots).await;

    let reader = Reader::subscribed(target, &fresh_topic("tls")).await;
    let summary = reader.stop().await;

    assert_eq!(summary.end, SessionEnd::Stopped);
    assert_eq!(summary.connections, 1);
}

#[tokio::test]
#[ignore = "needs MQTT_TEST_BROKER_SELF_SIGNED and MQTT_TEST_BROKER_CA"]
async fn a_self_signed_broker_fails_the_system_roots_and_connects_with_its_certificate() {
    let (Some(address), Ok(ca)) = (broker(SELF_SIGNED_BROKER), std::env::var(SELF_SIGNED_CA))
    else {
        panic!(
            "set {SELF_SIGNED_BROKER} to the host:port of a broker with a self-signed \
             certificate and {SELF_SIGNED_CA} to the path of that certificate"
        );
    };
    let system_roots = SessionConfig {
        target: target(&address, TlsChoice::SystemRoots).await,
        subscriptions: vec![(TopicFilter::parse("#").unwrap(), Qos::AtMostOnce)],
        initial_filters: CaptureFilters::default(),
        view: ViewDelivery::Lossless,
    };
    let (_channels, run) = Session::build(system_roots, CountingSink::default());

    let refused = tokio::time::timeout(PATIENCE, run)
        .await
        .expect("the session did not end")
        .unwrap();
    let with_ca = target(&address, TlsChoice::CaFile(PathBuf::from(ca))).await;
    let reader = Reader::subscribed(with_ca, &fresh_topic("self-signed")).await;
    let summary = reader.stop().await;

    assert!(
        matches!(&refused.end, SessionEnd::Failed(text) if text.starts_with("TLS failed")),
        "{:?}",
        refused.end
    );
    assert_eq!(refused.connections, 0);
    assert_eq!(summary.end, SessionEnd::Stopped);
}
