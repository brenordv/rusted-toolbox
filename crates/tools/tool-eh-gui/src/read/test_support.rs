//! Messages for the Read model's tests.

use chrono::Utc;
use eh_core::models::{BodyKind, CapturedMessage, MessageKey};
use std::collections::BTreeMap;

/// A captured message on `partition` at `sequence` with `body`.
pub fn captured(partition: &str, sequence: i64, body: &str) -> CapturedMessage {
    let now = Utc::now();
    CapturedMessage {
        key: MessageKey {
            partition_id: partition.to_owned(),
            sequence_number: sequence,
        },
        offset: Some((sequence * 10).to_string()),
        partition_key: None,
        enqueued_time: Some(now),
        processed_at: now,
        message_id: None,
        correlation_id: None,
        content_type: None,
        properties: BTreeMap::new(),
        body: body.to_owned(),
        body_kind: BodyKind::Utf8,
    }
}
