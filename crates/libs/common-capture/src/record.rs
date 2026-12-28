//! The record traits the capture building blocks bind to, and the answer a
//! sink gives for one stored record.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Debug;
use std::hash::Hash;

/// A captured message as a capture tool filters, stores, searches, and exports it.
pub trait CaptureRecord: Clone + Send + Sync + Serialize + DeserializeOwned + 'static {
    /// The archive key: a source and a number unique within it.
    fn key_parts(&self) -> (&str, i64);

    /// The record's own time, which the time filters compare; a record with `None` fails
    /// every time filter.
    fn filter_time(&self) -> Option<DateTime<Utc>>;

    /// When the tool captured the record (local clock).
    fn captured_at(&self) -> DateTime<Utc>;

    /// The text the keyword and regex filters match.
    fn body(&self) -> &str;
}

/// What a message list needs from a record beyond [`CaptureRecord`].
pub trait ListRecord: CaptureRecord {
    /// The type of a record's identity in the archive.
    type Key: Clone + Eq + Hash + Debug + Send + Sync + 'static;

    /// The record's identity in the archive.
    fn key(&self) -> Self::Key;

    /// The record's key in a list and in logs.
    fn row_key(&self) -> String;

    /// The text a quick search matches besides the body.
    fn search_fields(&self) -> impl Iterator<Item = &str>;
}

/// What a sink did with one record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreOutcome {
    /// `false` when the sink already held the record (dedup on).
    pub newly_stored: bool,
}

#[cfg(test)]
pub(crate) mod test_record {
    //! A record with nothing but the fields [`CaptureRecord`] reads.

    use super::CaptureRecord;
    use chrono::{DateTime, Utc};
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub(crate) struct TestRecord {
        pub(crate) source: String,
        pub(crate) sequence: i64,
        pub(crate) time: Option<DateTime<Utc>>,
        pub(crate) captured: DateTime<Utc>,
        pub(crate) body: String,
    }

    impl CaptureRecord for TestRecord {
        fn key_parts(&self) -> (&str, i64) {
            (&self.source, self.sequence)
        }

        fn filter_time(&self) -> Option<DateTime<Utc>> {
            self.time
        }

        fn captured_at(&self) -> DateTime<Utc> {
            self.captured
        }

        fn body(&self) -> &str {
            &self.body
        }
    }
}
