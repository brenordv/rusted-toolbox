//! What the tests that read the log share: the captured log, the port that hands a session's
//! output to a test, and the scripts of a broker that works.

use common_gui_capture::bridge::UiPort;
use mqtt_core::connection::Qos;
use mqtt_core::link::scripted::{ScriptedLink, Step};
use mqtt_core::link::{IncomingPublish, LinkEvent};
use mqtt_core::session::{SessionEvent, SessionSummary};
use mqtt_gui::services::log_done;
use mqtt_gui::state::{EngineDone, Input, UiDelivery};
use std::io::Write;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Default)]
pub struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuffer {
    /// Removes and returns what was logged since the last call.
    pub fn take(&self) -> String {
        let bytes = std::mem::take(&mut *self.0.lock().unwrap());
        String::from_utf8(bytes).unwrap()
    }
}

/// The lines of `logs` at `info` or above.
pub fn info_and_above(logs: &str) -> Vec<&str> {
    logs.lines()
        .filter(|line| {
            [" INFO ", " WARN ", " ERROR "]
                .iter()
                .any(|level| line.contains(level))
        })
        .collect()
}

/// Hands a session's output to the test as the app's port hands it to the window.
pub struct ChannelPort(pub mpsc::UnboundedSender<Input>);

impl UiPort<SessionEvent, SessionSummary> for ChannelPort {
    fn deliver(&self, delivery: UiDelivery, ack: oneshot::Sender<()>) {
        self.0.send(Input::Delivery(delivery)).unwrap();
        ack.send(()).unwrap();
    }

    fn done(&self, done: EngineDone) {
        log_done(&done);
        self.0.send(Input::SessionDone(done)).unwrap();
    }
}

/// Whether `input` delivers a message.
pub fn holds_a_message(input: &Input) -> bool {
    match input {
        Input::Delivery(delivery) => delivery
            .events
            .iter()
            .any(|event| matches!(event, SessionEvent::Message { .. })),
        _ => false,
    }
}

/// A broker that grants one topic filter and sends `payload` on `topic`.
pub fn one_message_link(topic: &str, payload: &str) -> ScriptedLink {
    ScriptedLink::new([
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::SubAck {
            granted: vec![Some(Qos::AtMostOnce)],
        }),
        Step::Event(LinkEvent::Publish(IncomingPublish {
            topic: topic.to_owned(),
            qos: Qos::AtMostOnce,
            retain: false,
            dup: false,
            payload: payload.as_bytes().to_vec(),
        })),
        Step::Pending,
    ])
}

/// A broker that takes one message at QoS 1 and confirms it.
pub fn confirming_link() -> ScriptedLink {
    ScriptedLink::new([
        Step::Event(LinkEvent::ConnAck {
            session_present: false,
        }),
        Step::Event(LinkEvent::PublishWritten),
        Step::Event(LinkEvent::PubAck),
        Step::Pending,
    ])
}
