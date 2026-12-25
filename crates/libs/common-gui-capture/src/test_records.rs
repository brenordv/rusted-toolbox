//! Records for the message list's tests.

use chrono::{DateTime, Utc};
use common_capture::record::{CaptureRecord, ListRecord};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A captured record of one source, numbered within it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestRecord {
    pub source: String,
    pub sequence: i64,
    pub enqueued_time: Option<DateTime<Utc>>,
    pub processed_at: DateTime<Utc>,
    pub message_id: Option<String>,
    pub correlation_id: Option<String>,
    pub body: String,
}

impl CaptureRecord for TestRecord {
    fn key_parts(&self) -> (&str, i64) {
        (&self.source, self.sequence)
    }

    fn filter_time(&self) -> Option<DateTime<Utc>> {
        self.enqueued_time
    }

    fn captured_at(&self) -> DateTime<Utc> {
        self.processed_at
    }

    fn body(&self) -> &str {
        &self.body
    }
}

impl ListRecord for TestRecord {
    type Key = (String, i64);

    fn key(&self) -> Self::Key {
        (self.source.clone(), self.sequence)
    }

    fn row_key(&self) -> String {
        format!("p{}-s{}", self.source, self.sequence)
    }

    fn search_fields(&self) -> impl Iterator<Item = &str> {
        [&self.message_id, &self.correlation_id]
            .into_iter()
            .filter_map(|id| id.as_deref())
    }
}

/// A captured record of `source` at `sequence` with `body`.
pub fn captured(source: &str, sequence: i64, body: &str) -> TestRecord {
    captured_with_ids(source, sequence, body, None, None)
}

pub fn captured_with_ids(
    source: &str,
    sequence: i64,
    body: &str,
    message_id: Option<&str>,
    correlation_id: Option<&str>,
) -> TestRecord {
    let now = Utc::now();
    TestRecord {
        source: source.to_owned(),
        sequence,
        enqueued_time: Some(now),
        processed_at: now,
        message_id: message_id.map(str::to_owned),
        correlation_id: correlation_id.map(str::to_owned),
        body: body.to_owned(),
    }
}

/// [`captured`], shared as the list holds it.
pub fn message(source: &str, sequence: i64, body: &str) -> Arc<TestRecord> {
    Arc::new(captured(source, sequence, body))
}

pub fn message_with_ids(
    source: &str,
    sequence: i64,
    body: &str,
    message_id: Option<&str>,
    correlation_id: Option<&str>,
) -> Arc<TestRecord> {
    Arc::new(captured_with_ids(
        source,
        sequence,
        body,
        message_id,
        correlation_id,
    ))
}
