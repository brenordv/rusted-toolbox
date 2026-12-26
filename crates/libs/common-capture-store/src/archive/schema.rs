//! The archive's shared tables and the encoding of what they store.
//!
//! A stored record is the serde_json form of the tool's record type, so a
//! change to that type can change the on-disk format. The rule: adding an
//! `Option` field, or a field with `#[serde(default)]`, keeps the tool's
//! schema version; stored types never use `deny_unknown_fields`, so an older
//! build ignores fields it does not know; a rename, a removal, a type change,
//! or a new variant of a stored enum needs a new schema version.

use crate::names::KeyNames;
use anyhow::Context;
use common_capture::record::CaptureRecord;
use redb::TableDefinition;

/// Archive metadata: the schema version and whatever the tool records.
pub(crate) const META: TableDefinition<&str, &str> = TableDefinition::new("meta");
/// Captured records keyed by (source, number).
pub(crate) const MESSAGES: TableDefinition<(&str, i64), &[u8]> = TableDefinition::new("messages");
/// Time index: (record time in unix ms, source, number).
pub(crate) const BY_TIME: TableDefinition<(i64, &str, i64), ()> = TableDefinition::new("by_time");
/// When each record was last exported (unix ms).
pub(crate) const EXPORT_LOG: TableDefinition<(&str, i64), i64> = TableDefinition::new("export_log");

pub(crate) const SCHEMA_VERSION_KEY: &str = "schema_version";

/// The time-index key of a record without a time. A real time can never be
/// this many milliseconds, since it lies outside chrono's range, and it sorts
/// before every real time.
pub(crate) const NO_TIME: i64 = i64::MIN;

/// The time-index key of `record`.
pub(crate) fn time_key<R: CaptureRecord>(record: &R) -> i64 {
    record
        .filter_time()
        .map_or(NO_TIME, |time| time.timestamp_millis())
}

pub(crate) fn encode_record<R: CaptureRecord>(
    record: &R,
    keys: &KeyNames,
) -> anyhow::Result<Vec<u8>> {
    serde_json::to_vec(record).with_context(|| {
        let (source, number) = record.key_parts();
        format!(
            "Failed to encode the message at {}",
            keys.describe(source, number)
        )
    })
}

pub(crate) fn decode_record<R: CaptureRecord>(
    keys: &KeyNames,
    source: &str,
    number: i64,
    bytes: &[u8],
) -> anyhow::Result<R> {
    serde_json::from_slice(bytes).with_context(|| {
        format!(
            "The archived message at {} could not be decoded",
            keys.describe(source, number)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_record::record;

    #[test]
    fn a_message_without_enqueued_time_sorts_before_every_real_time() {
        let mut message = record("3", 42, "x");
        message.time = None;

        assert_eq!(time_key(&message), NO_TIME);
        assert!(time_key(&message) < time_key(&record("3", 42, "x")));
    }
}
