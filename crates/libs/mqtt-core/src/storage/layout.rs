//! How a stored message is written out: the details block, the csv and json row with metadata,
//! and the part of a file name that identifies the message.

use crate::models::MqttMessage;
use common_capture_store::export::{ExportLayout, TIMESTAMP_FORMAT, details_frame, one_line};
use serde::Serialize;

const METADATA_HEADER: [&str; 9] = [
    "sequence",
    "topic",
    "received_at",
    "qos",
    "retain",
    "duplicate",
    "payload_bytes",
    "raw_payload",
    "message_content",
];

/// The export and dump layout of an MQTT message.
#[derive(Clone, Copy, Debug)]
pub struct MqttLayout;

/// The csv row and json object of a message with metadata. Field order is the csv column order
/// and the json key order.
#[derive(Serialize)]
pub struct MqttRow<'a> {
    pub sequence: i64,
    pub topic: &'a str,
    /// RFC 3339 UTC with nanoseconds.
    pub received_at: String,
    pub qos: u8,
    pub retain: bool,
    pub duplicate: bool,
    /// Payload length in bytes before any replacement.
    pub payload_bytes: usize,
    /// Standard base64 of a payload that was not valid UTF-8: json `null` and an empty csv cell
    /// for any other payload.
    pub raw_payload: Option<&'a str>,
    pub message_content: &'a str,
}

impl ExportLayout<MqttMessage> for MqttLayout {
    type Row<'a> = MqttRow<'a>;

    /// The details block: the sequence, the topic on one line, the receive time, the QoS, the
    /// flags, and the payload length, then the body. A message that holds a raw payload adds a
    /// body note and the raw payload as base64.
    fn details(&self, record: &MqttMessage) -> String {
        let raw_payload = match &record.raw_payload {
            Some(raw) => format!(
                "body note: the payload was not valid UTF-8; invalid bytes were replaced with \
                 U+FFFD; the exact bytes are on the raw payload line\n\
                 raw payload (base64): {raw}\n"
            ),
            None => String::new(),
        };
        let fields = format!(
            "sequence: {sequence}\n\
             topic: {topic}\n\
             received at: {received_at}\n\
             qos: {qos}\n\
             retain: {retain}\n\
             duplicate: {duplicate}\n\
             payload bytes: {payload_bytes}\n\
             {raw_payload}",
            sequence = record.sequence,
            topic = one_line(&record.topic),
            received_at = record.received_at.format(TIMESTAMP_FORMAT),
            qos = record.qos.level(),
            retain = record.retain,
            duplicate = record.duplicate,
            payload_bytes = record.payload_bytes,
        );

        details_frame(&fields, &record.body)
    }

    fn metadata_header(&self) -> &'static [&'static str] {
        &METADATA_HEADER
    }

    fn metadata_row<'a>(&'a self, record: &'a MqttMessage) -> MqttRow<'a> {
        MqttRow {
            sequence: record.sequence,
            topic: &record.topic,
            received_at: record.received_at.format(TIMESTAMP_FORMAT).to_string(),
            qos: record.qos.level(),
            retain: record.retain,
            duplicate: record.duplicate,
            payload_bytes: record.payload_bytes,
            raw_payload: record.raw_payload.as_deref(),
            message_content: &record.body,
        }
    }

    fn csv_fields(&self, row: &MqttRow<'_>) -> anyhow::Result<Vec<String>> {
        Ok(vec![
            row.sequence.to_string(),
            row.topic.to_owned(),
            row.received_at.clone(),
            row.qos.to_string(),
            row.retain.to_string(),
            row.duplicate.to_string(),
            row.payload_bytes.to_string(),
            row.raw_payload.unwrap_or_default().to_owned(),
            row.message_content.to_owned(),
        ])
    }

    /// The sequence alone. The topic is text from the broker, so it never reaches a file name.
    fn file_stem(&self, record: &MqttMessage) -> String {
        record.sequence.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::Qos;
    use crate::link::IncomingPublish;
    use crate::models::ReceivedMessage;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use chrono::{DateTime, TimeZone, Utc};
    use common_capture_store::export::{ExportFormat, write_record_file};
    use rstest::rstest;

    fn at() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 7, 2, 12, 34, 56).unwrap() + chrono::Duration::milliseconds(789)
    }

    fn message(topic: &str, payload: &[u8]) -> MqttMessage {
        let publish = IncomingPublish {
            topic: topic.to_owned(),
            qos: Qos::AtLeastOnce,
            retain: false,
            dup: true,
            payload: payload.to_vec(),
        };
        ReceivedMessage::from_publish(publish, at()).with_sequence(42)
    }

    fn written(message: &MqttMessage, format: ExportFormat, include_metadata: bool) -> String {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("one");
        write_record_file(&path, message, &MqttLayout, format, include_metadata, false).unwrap();
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn the_details_block_lists_the_fields_then_the_body() {
        let block = MqttLayout.details(&message("sensors/kitchen/temperature", b"21.50"));

        assert_eq!(
            block,
            "---| DETAILS      |----------------------------------------------------------\n\
             sequence: 42\n\
             topic: sensors/kitchen/temperature\n\
             received at: 2026-07-02T12:34:56.789000000Z\n\
             qos: 1\n\
             retain: false\n\
             duplicate: true\n\
             payload bytes: 5\n\
             \n\
             ---| MESSAGE BODY |----------------------------------------------------------\n\
             21.50\n\
             ---|          EOF |----------------------------------------------------------\n"
        );
    }

    #[test]
    fn the_details_block_of_a_binary_payload_adds_the_note_and_the_exact_bytes() {
        let bytes = [0xff, 0x00, b'a'];

        let block = MqttLayout.details(&message("t", &bytes));

        assert!(
            block.contains(
                "payload bytes: 3\n\
                 body note: the payload was not valid UTF-8; invalid bytes were replaced with \
                 U+FFFD; the exact bytes are on the raw payload line\n\
                 raw payload (base64): /wBh\n\
                 \n\
                 ---| MESSAGE BODY |"
            ),
            "{block}"
        );
        let raw = block
            .lines()
            .find_map(|line| line.strip_prefix("raw payload (base64): "))
            .unwrap();
        assert_eq!(STANDARD.decode(raw).unwrap(), bytes);
    }

    #[test]
    fn line_breaks_in_a_topic_stay_on_the_topic_line() {
        let block = MqttLayout.details(&message("a\nqos: 2\r\nsequence: 999", b"x"));

        assert!(
            block.contains("topic: a\\nqos: 2\\r\\nsequence: 999\n"),
            "{block}"
        );
        assert_eq!(block.matches("\nqos: ").count(), 1);
        assert_eq!(block.matches("sequence: 42\n").count(), 1);
    }

    #[test]
    fn txt_with_metadata_is_the_details_block() {
        let source = message("t", b"body");

        assert_eq!(
            written(&source, ExportFormat::Txt, true),
            MqttLayout.details(&source)
        );
    }

    #[test]
    fn csv_with_metadata_has_the_nine_columns_and_quotes_the_topic() {
        let text = written(&message("a,\"b\"", b"hello"), ExportFormat::Csv, true);

        assert_eq!(
            text,
            "sequence,topic,received_at,qos,retain,duplicate,payload_bytes,raw_payload,\
             message_content\n\
             42,\"a,\"\"b\"\"\",2026-07-02T12:34:56.789000000Z,1,false,true,5,,hello\n"
        );
    }

    #[test]
    fn csv_with_metadata_fills_the_raw_payload_of_a_binary_message() {
        let text = written(&message("t", &[0xff, 0x00]), ExportFormat::Csv, true);

        assert!(
            text.ends_with("42,t,2026-07-02T12:34:56.789000000Z,1,false,true,2,/wA=,\u{fffd}\0\n"),
            "{text}"
        );
    }

    #[test]
    fn json_with_metadata_keeps_the_key_order_and_the_types() {
        let text = written(
            &message("sensors/kitchen", b"hello"),
            ExportFormat::Json,
            true,
        );

        assert_eq!(
            text,
            "{\n  \"sequence\": 42,\n  \"topic\": \"sensors/kitchen\",\n  \
             \"received_at\": \"2026-07-02T12:34:56.789000000Z\",\n  \"qos\": 1,\n  \
             \"retain\": false,\n  \"duplicate\": true,\n  \"payload_bytes\": 5,\n  \
             \"raw_payload\": null,\n  \"message_content\": \"hello\"\n}"
        );
    }

    #[test]
    fn json_with_metadata_holds_the_raw_payload_of_a_binary_message() {
        let text = written(&message("t", &[0xff, 0x00]), ExportFormat::Json, true);

        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["raw_payload"], "/wA=");
        assert_eq!(parsed["payload_bytes"], 2);
    }

    #[test]
    fn json_without_metadata_holds_only_the_body() {
        let text = written(&message("t", &[0xff]), ExportFormat::Json, false);

        assert_eq!(text, "{\n  \"message_content\": \"\u{fffd}\"\n}");
    }

    #[test]
    fn the_header_names_the_fields_of_the_row_in_order() {
        let source = message("t", &[0xff]);
        let row = MqttLayout.metadata_row(&source);

        let object = serde_json::to_string(&row).unwrap();
        let keys: Vec<usize> = MqttLayout
            .metadata_header()
            .iter()
            .map(|name| object.find(&format!("\"{name}\":")).unwrap())
            .collect();

        assert!(keys.is_sorted(), "{object}");
        assert_eq!(
            MqttLayout.csv_fields(&row).unwrap().len(),
            MqttLayout.metadata_header().len()
        );
    }

    #[rstest]
    #[case::climbing("../../etc/x".to_owned())]
    #[case::levels("a/b/c".to_owned())]
    #[case::long("t".repeat(1000))]
    fn the_file_stem_is_the_sequence_whatever_the_topic(#[case] topic: String) {
        assert_eq!(MqttLayout.file_stem(&message(&topic, b"x")), "42");
    }
}
