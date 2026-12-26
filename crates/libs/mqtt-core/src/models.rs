//! The message model: a PUBLISH as it arrived, and the same once its sink has numbered it.

use crate::connection::Qos;
use crate::link::IncomingPublish;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use common_capture::record::{CaptureRecord, ListRecord};
use serde::{Deserialize, Serialize};
use std::fmt;

/// How `body` was made from the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PayloadKind {
    /// Valid UTF-8, reproduced exactly.
    Utf8,
    /// Not valid UTF-8; invalid sequences replaced with U+FFFD in `body`, and the bytes kept in
    /// `raw_payload`.
    LossyUtf8,
}

/// One PUBLISH as it arrived, before the sink numbers it. `Debug` shows the QoS, the flags, the
/// payload kind, and the lengths of the topic and the body, never their text.
#[derive(Clone)]
pub struct ReceivedMessage {
    pub topic: String,
    pub qos: Qos,
    pub retain: bool,
    pub duplicate: bool,
    pub received_at: DateTime<Utc>,
    pub body: String,
    pub payload_kind: PayloadKind,
    pub payload_bytes: usize,
    pub raw_payload: Option<String>,
}

impl ReceivedMessage {
    /// Decodes the payload as UTF-8. A payload that is not valid UTF-8 is decoded lossily and
    /// flagged, and its bytes go to `raw_payload` as standard base64. The text is not escaped
    /// for a terminal.
    pub fn from_publish(publish: IncomingPublish, received_at: DateTime<Utc>) -> Self {
        let payload_bytes = publish.payload.len();
        let (body, payload_kind, raw_payload) = match String::from_utf8(publish.payload) {
            Ok(body) => (body, PayloadKind::Utf8, None),
            Err(error) => {
                let bytes = error.as_bytes();
                (
                    String::from_utf8_lossy(bytes).into_owned(),
                    PayloadKind::LossyUtf8,
                    Some(STANDARD.encode(bytes)),
                )
            }
        };
        Self {
            topic: publish.topic,
            qos: publish.qos,
            retain: publish.retain,
            duplicate: publish.dup,
            received_at,
            body,
            payload_kind,
            payload_bytes,
            raw_payload,
        }
    }

    /// The stored message, numbered. The sink calls it inside its write, so the sequence is
    /// archive-wide.
    pub fn with_sequence(self, sequence: i64) -> MqttMessage {
        MqttMessage {
            sequence,
            topic: self.topic,
            qos: self.qos,
            retain: self.retain,
            duplicate: self.duplicate,
            received_at: self.received_at,
            body: self.body,
            payload_kind: self.payload_kind,
            payload_bytes: self.payload_bytes,
            raw_payload: self.raw_payload,
        }
    }
}

impl fmt::Debug for ReceivedMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReceivedMessage")
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .field("duplicate", &self.duplicate)
            .field("payload_kind", &self.payload_kind)
            .field("topic_bytes", &self.topic.len())
            .field("body_bytes", &self.body.len())
            .field("payload_bytes", &self.payload_bytes)
            .finish()
    }
}

/// One stored PUBLISH. The field names are the archive's serialized form. `Debug` shows what
/// [`ReceivedMessage`]'s does, plus the sequence.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct MqttMessage {
    /// Archive-wide, assigned by the sink in the archive's write transaction.
    pub sequence: i64,
    pub topic: String,
    pub qos: Qos,
    pub retain: bool,
    /// The DUP flag: the broker says it may have sent this message before.
    pub duplicate: bool,
    /// Local receive time, millisecond precision.
    pub received_at: DateTime<Utc>,
    pub body: String,
    pub payload_kind: PayloadKind,
    /// Payload length in bytes before any replacement.
    pub payload_bytes: usize,
    /// The payload as standard base64 when it was not valid UTF-8; `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_payload: Option<String>,
}

impl fmt::Debug for MqttMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MqttMessage")
            .field("sequence", &self.sequence)
            .field("qos", &self.qos)
            .field("retain", &self.retain)
            .field("duplicate", &self.duplicate)
            .field("payload_kind", &self.payload_kind)
            .field("topic_bytes", &self.topic.len())
            .field("body_bytes", &self.body.len())
            .field("payload_bytes", &self.payload_bytes)
            .finish()
    }
}

impl CaptureRecord for MqttMessage {
    fn key_parts(&self) -> (&str, i64) {
        (&self.topic, self.sequence)
    }

    fn filter_time(&self) -> Option<DateTime<Utc>> {
        Some(self.received_at)
    }

    fn captured_at(&self) -> DateTime<Utc> {
        self.received_at
    }

    fn body(&self) -> &str {
        &self.body
    }
}

impl ListRecord for MqttMessage {
    type Key = (String, i64);

    fn key(&self) -> (String, i64) {
        (self.topic.clone(), self.sequence)
    }

    fn row_key(&self) -> String {
        format!("s{}", self.sequence)
    }

    fn search_fields(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.topic.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const TOPIC_MARKER: &str = "marker/topic-sentinel";
    const BODY_MARKER: &str = "marker-body-sentinel";

    fn at() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 2, 12, 34, 56).unwrap()
    }

    fn publish(payload: &[u8]) -> IncomingPublish {
        IncomingPublish {
            topic: TOPIC_MARKER.to_owned(),
            qos: Qos::AtLeastOnce,
            retain: true,
            dup: true,
            payload: payload.to_vec(),
        }
    }

    #[test]
    fn from_publish_keeps_utf8_exactly_and_copies_the_flags() {
        let received = ReceivedMessage::from_publish(publish("21.5 °C".as_bytes()), at());

        assert_eq!(received.topic, TOPIC_MARKER);
        assert_eq!(received.body, "21.5 °C");
        assert_eq!(received.payload_kind, PayloadKind::Utf8);
        assert_eq!(received.payload_bytes, "21.5 °C".len());
        assert_eq!(received.raw_payload, None);
        assert_eq!(received.qos, Qos::AtLeastOnce);
        assert!(received.retain);
        assert!(received.duplicate);
        assert_eq!(received.received_at, at());
    }

    #[test]
    fn from_publish_replaces_invalid_utf8_and_keeps_the_bytes_as_base64() {
        let bytes = [b'o', b'k', 0xff, 0xfe, b'!'];

        let received = ReceivedMessage::from_publish(publish(&bytes), at());

        assert_eq!(received.body, "ok\u{fffd}\u{fffd}!");
        assert_eq!(received.payload_kind, PayloadKind::LossyUtf8);
        assert_eq!(received.payload_bytes, 5);
        let raw = received.raw_payload.unwrap();
        assert_eq!(STANDARD.decode(raw).unwrap(), bytes);
    }

    #[test]
    fn with_sequence_keeps_every_field() {
        let received = ReceivedMessage::from_publish(publish(&[0xff]), at());

        let message = received.clone().with_sequence(42);

        assert_eq!(message.sequence, 42);
        assert_eq!(message.topic, received.topic);
        assert_eq!(message.qos, received.qos);
        assert_eq!(message.retain, received.retain);
        assert_eq!(message.duplicate, received.duplicate);
        assert_eq!(message.received_at, received.received_at);
        assert_eq!(message.body, received.body);
        assert_eq!(message.payload_kind, received.payload_kind);
        assert_eq!(message.payload_bytes, received.payload_bytes);
        assert_eq!(message.raw_payload, received.raw_payload);
    }

    fn stored(payload: &[u8]) -> MqttMessage {
        let mut publish = publish(payload);
        publish.topic = "sensors/kitchen".to_owned();
        ReceivedMessage::from_publish(publish, at()).with_sequence(42)
    }

    #[test]
    fn the_serialized_form_of_a_text_message_is_fixed() {
        let message = stored(b"hello");

        let json = serde_json::to_string(&message).unwrap();

        assert_eq!(
            json,
            r#"{"sequence":42,"topic":"sensors/kitchen","qos":1,"retain":true,"duplicate":true,"received_at":"2026-07-02T12:34:56Z","body":"hello","payload_kind":"Utf8","payload_bytes":5}"#
        );
        assert_eq!(serde_json::from_str::<MqttMessage>(&json).unwrap(), message);
    }

    #[test]
    fn the_serialized_form_of_a_binary_message_adds_the_raw_payload() {
        let message = stored(&[0xff, 0x00]);

        let json = serde_json::to_string(&message).unwrap();

        assert_eq!(
            json,
            r#"{"sequence":42,"topic":"sensors/kitchen","qos":1,"retain":true,"duplicate":true,"received_at":"2026-07-02T12:34:56Z","body":"�\u0000","payload_kind":"LossyUtf8","payload_bytes":2,"raw_payload":"/wA="}"#
        );
        assert_eq!(serde_json::from_str::<MqttMessage>(&json).unwrap(), message);
    }

    #[test]
    fn a_stored_qos_of_3_fails_to_load_naming_the_value() {
        let json = serde_json::to_string(&stored(b"x"))
            .unwrap()
            .replace(r#""qos":1"#, r#""qos":3"#);

        let error = serde_json::from_str::<MqttMessage>(&json)
            .unwrap_err()
            .to_string();

        assert!(error.contains("QoS must be 0, 1, or 2, not 3"), "{error}");
    }

    #[test]
    fn the_capture_record_is_keyed_by_topic_and_sequence() {
        let message = stored(b"hello");

        assert_eq!(message.key_parts(), ("sensors/kitchen", 42));
        assert_eq!(message.filter_time(), Some(at()));
        assert_eq!(message.captured_at(), at());
        assert_eq!(CaptureRecord::body(&message), "hello");
    }

    #[test]
    fn the_list_record_rows_by_sequence_and_searches_the_topic() {
        let message = stored(b"hello");

        assert_eq!(message.key(), ("sensors/kitchen".to_owned(), 42));
        assert_eq!(message.row_key(), "s42");
        assert_eq!(
            message.search_fields().collect::<Vec<_>>(),
            ["sensors/kitchen"]
        );
    }

    #[test]
    fn debug_text_holds_neither_the_topic_nor_the_body() {
        let received = ReceivedMessage::from_publish(publish(BODY_MARKER.as_bytes()), at());
        let message = received.clone().with_sequence(7);

        for shown in [format!("{received:?}"), format!("{message:?}")] {
            assert!(!shown.contains(TOPIC_MARKER), "{shown}");
            assert!(!shown.contains(BODY_MARKER), "{shown}");
            assert!(shown.contains("body_bytes: 20"), "{shown}");
        }
        assert!(format!("{message:?}").contains("sequence: 7"));
    }
}
