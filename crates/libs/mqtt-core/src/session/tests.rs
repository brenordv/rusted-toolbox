//! Session tests over a scripted link and an in-memory sink, all on a paused clock.

use super::*;
use crate::connection::TargetInput;
use crate::link::scripted::{ScriptedLink, ScriptedRequests, Step};
use crate::link::{IncomingPublish, LinkError, LinkEvent};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

mod batching;
mod connecting;
mod stopping;
mod views;

#[test]
fn the_capture_commands_are_stop_and_update_filters() {
    let filters = CaptureFilters {
        time: None,
        text: common_capture::filters::TextFilter::keywords(["marker"]),
    };

    let stop = <SessionCommand as CaptureCommand>::stop();
    let update = <SessionCommand as CaptureCommand>::update_filters(filters.clone());

    assert!(matches!(stop, SessionCommand::Stop));
    assert!(matches!(update, SessionCommand::UpdateFilters(sent) if sent == filters));
}

/// A sink that keeps messages in memory and numbers them from a starting value.
#[derive(Clone)]
struct MemorySink {
    stored: Arc<Mutex<Vec<MqttMessage>>>,
    next: Arc<AtomicI64>,
    failing: Arc<AtomicBool>,
}

impl MemorySink {
    fn starting_at(first: i64) -> Self {
        Self {
            stored: Arc::default(),
            next: Arc::new(AtomicI64::new(first)),
            failing: Arc::default(),
        }
    }

    fn fail_from_now(&self) {
        self.failing.store(true, Ordering::Relaxed);
    }

    fn stored(&self) -> Vec<MqttMessage> {
        self.stored.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.stored.lock().unwrap().len()
    }
}

impl MessageSink for MemorySink {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        if self.failing.load(Ordering::Relaxed) {
            anyhow::bail!("the disk is full");
        }
        let message = received.with_sequence(self.next.fetch_add(1, Ordering::Relaxed));
        self.stored.lock().unwrap().push(message.clone());
        Ok(message)
    }
}

/// What a test session is built from.
struct Setup {
    steps: Vec<Step>,
    view: ViewDelivery,
    filters: Vec<&'static str>,
    qos: Qos,
    initial_filters: CaptureFilters,
    input: TargetInput,
    first_sequence: i64,
}

impl Setup {
    fn new(steps: Vec<Step>) -> Self {
        Self {
            steps,
            view: ViewDelivery::Lossless,
            filters: vec!["a/#"],
            qos: Qos::AtMostOnce,
            initial_filters: CaptureFilters::default(),
            input: TargetInput::default(),
            first_sequence: 1,
        }
    }

    fn lossy(mut self) -> Self {
        self.view = ViewDelivery::Lossy;
        self
    }

    async fn config(&self) -> SessionConfig {
        SessionConfig {
            target: BrokerTarget::resolve(self.input.clone()).await.unwrap(),
            subscriptions: self
                .filters
                .iter()
                .map(|filter| (TopicFilter::parse(filter).unwrap(), self.qos))
                .collect(),
            initial_filters: self.initial_filters.clone(),
            view: self.view,
        }
    }

    async fn start(self) -> Running {
        let config = self.config().await;
        let link = ScriptedLink::new(self.steps);
        let requests = link.handle();
        let sink = MemorySink::starting_at(self.first_sequence);
        let (channels, run) = Session::build_with(config, sink.clone(), link);
        Running {
            commands: channels.commands,
            events: channels.events,
            stats: channels.stats,
            run: tokio::spawn(run),
            link: requests,
            sink,
        }
    }
}

/// A session running in its own task.
struct Running {
    commands: mpsc::Sender<SessionCommand>,
    events: mpsc::Receiver<SessionEvent>,
    stats: watch::Receiver<StatsSnapshot>,
    run: JoinHandle<anyhow::Result<SessionSummary>>,
    link: ScriptedRequests,
    sink: MemorySink,
}

impl Running {
    async fn next(&mut self) -> SessionEvent {
        self.events
            .recv()
            .await
            .expect("the session ended before its next event")
    }

    /// Reads `count` events.
    async fn take(&mut self, count: usize) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        for _ in 0..count {
            events.push(self.next().await);
        }
        events
    }

    /// The events queued right now.
    fn queued(&mut self) -> Vec<SessionEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    async fn stop(&self) {
        self.commands.send(SessionCommand::Stop).await.unwrap();
    }

    async fn summary(self) -> SessionSummary {
        self.run.await.unwrap().unwrap()
    }
}

fn connack() -> Step {
    Step::Event(LinkEvent::ConnAck {
        session_present: false,
    })
}

/// A SUBACK that grants every filter at QoS 0.
fn suback(filters: usize) -> Step {
    Step::Event(LinkEvent::SubAck {
        granted: vec![Some(Qos::AtMostOnce); filters],
    })
}

fn suback_of(granted: &[Option<Qos>]) -> Step {
    Step::Event(LinkEvent::SubAck {
        granted: granted.to_vec(),
    })
}

fn message(topic: &str, body: &str) -> Step {
    Step::Event(LinkEvent::Publish(IncomingPublish {
        topic: topic.to_owned(),
        qos: Qos::AtMostOnce,
        retain: false,
        dup: false,
        payload: body.as_bytes().to_vec(),
    }))
}

fn transient(text: &str) -> Step {
    Step::Error(LinkError::Transient(text.to_owned()))
}

fn wait_ms(millis: u64) -> Step {
    Step::Wait(Duration::from_millis(millis))
}

async fn sleep_ms(millis: u64) {
    tokio::time::sleep(Duration::from_millis(millis)).await;
}

/// A short name for each event, for asserting an order.
fn names(events: &[SessionEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|event| match event {
            SessionEvent::Connected { .. } => "Connected",
            SessionEvent::Subscribed { .. } => "Subscribed",
            SessionEvent::Message { .. } => "Message",
            SessionEvent::Skipped { .. } => "Skipped",
            SessionEvent::ConnectionLost { .. } => "ConnectionLost",
            SessionEvent::Unstable { .. } => "Unstable",
        })
        .collect()
}

fn sequence_of(event: &SessionEvent) -> i64 {
    match event {
        SessionEvent::Message { message, .. } => message.sequence,
        other => panic!("expected a message, got {other:?}"),
    }
}
