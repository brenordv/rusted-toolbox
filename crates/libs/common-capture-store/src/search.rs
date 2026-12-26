//! Searching the archive by time window, message text, and a caller's own
//! condition.

use crate::archive::Archive;
use crate::archive::schema::{BY_TIME, MESSAGES, NO_TIME, decode_record, time_key};
use anyhow::Context;
use common_capture::filters::CaptureFilters;
use common_capture::record::CaptureRecord;
use redb::ReadableTable;
use std::num::NonZeroUsize;
use std::ops::Bound;
use std::sync::Arc;

/// What to look for in the archive. The filters keep exactly the semantics
/// they have during capture; an unset filter matches everything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchQuery {
    pub filters: CaptureFilters,
    /// Most messages per page; `None` returns every match in one page, which
    /// suits small archives and tests.
    pub limit: Option<NonZeroUsize>,
    /// Continue after this position (the `next` of the previous page).
    pub after: Option<SearchCursor>,
}

/// A position in the archive's time order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchCursor {
    time_ms: i64,
    source: String,
    number: i64,
}

/// One page of search results, in time order (records without a time first).
#[derive(Debug)]
pub struct SearchPage<R> {
    pub items: Vec<R>,
    /// Where the next page starts; `None` when no further message matches.
    pub next: Option<SearchCursor>,
    /// Index entries examined to build this page.
    pub scanned: u64,
}

/// A record condition that can cross threads; pass it to `search` and `export` as
/// `&*predicate`.
pub type RecordPredicate<R> = Arc<dyn Fn(&R) -> bool + Send + Sync>;

impl<R: CaptureRecord> Archive<R> {
    /// Returns the next page of records that pass `query.filters` and `also`,
    /// in time order. `also` runs inside the scan, after the filters and
    /// before the limit, so a page holds up to `limit` records that pass
    /// both. It must answer for every record the archive holds: a panic in it
    /// panics the search. Each call reads its own snapshot, so a record
    /// overwritten between pages can move across the cursor.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or a stored record does not
    /// decode.
    pub fn search(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&R) -> bool,
    ) -> anyhow::Result<SearchPage<R>> {
        let keys = &self.spec().keys;
        let read = self.begin_read()?;
        let by_time = read
            .open_table(BY_TIME)
            .context("Failed to open the archive's time index")?;
        let messages = read
            .open_table(MESSAGES)
            .context("Failed to open the archive's messages table")?;
        let (lower, upper) = scan_bounds(&query.filters);
        let start = match &query.after {
            Some(cursor) => {
                Bound::Excluded((cursor.time_ms, cursor.source.as_str(), cursor.number))
            }
            None => Bound::Included((lower, "", i64::MIN)),
        };

        let mut page = SearchPage {
            items: Vec::new(),
            next: None,
            scanned: 0,
        };
        let entries = by_time
            .range((start, Bound::Unbounded))
            .context("Failed to scan the archive's time index")?;
        for entry in entries {
            let (key, _) = entry.context("Failed to read the archive's time index")?;
            let (time_ms, source, number) = key.value();
            if upper.is_some_and(|upper| time_ms > upper) {
                break;
            }
            page.scanned += 1;

            let stored = messages
                .get((source, number))
                .context("Failed to read a stored message")?
                .with_context(|| {
                    format!(
                        "The archive's time index lists {}, but the message is missing",
                        keys.describe(source, number)
                    )
                })?;
            let record: R = decode_record(keys, source, number, stored.value())?;
            if !query.filters.matches(&record) || !also(&record) {
                continue;
            }
            if query
                .limit
                .is_some_and(|limit| page.items.len() == limit.get())
            {
                page.next = page.items.last().map(cursor_of);
                break;
            }
            page.items.push(record);
        }

        Ok(page)
    }
}

/// The time-index range that can hold a match: from the lower bound (or the
/// first real time when only an upper bound is set) to the upper bound, both
/// floored to milliseconds, so the range is always a superset of the matches.
fn scan_bounds(filters: &CaptureFilters) -> (i64, Option<i64>) {
    let lower = match (filters.time.is_some(), filters.lower_time_bound()) {
        (_, Some(bound)) => bound.timestamp_millis(),
        (true, None) => NO_TIME + 1,
        (false, None) => NO_TIME,
    };
    let upper = filters
        .upper_time_bound()
        .map(|bound| bound.timestamp_millis());

    (lower, upper)
}

fn cursor_of<R: CaptureRecord>(record: &R) -> SearchCursor {
    let (source, number) = record.key_parts();
    SearchCursor {
        time_ms: time_key(record),
        source: source.to_owned(),
        number,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_record::{TestRecord, archive_with, instant, record};

    fn at(source: &str, number: i64, time: chrono::DateTime<chrono::Utc>) -> TestRecord {
        let mut record = record(source, number, "x");
        record.time = Some(time);
        record
    }

    fn keys(page: &SearchPage<TestRecord>) -> Vec<(String, i64)> {
        page.items
            .iter()
            .map(|record| (record.source.clone(), record.number))
            .collect()
    }

    #[tokio::test]
    async fn search_applies_the_predicate_before_the_limit() {
        let records: Vec<TestRecord> = (0..6).map(|number| record("s", number, "x")).collect();
        let (_root, archive) = archive_with(&records).await;
        let even = |record: &TestRecord| record.number % 2 == 0;
        let first_query = SearchQuery {
            limit: NonZeroUsize::new(2),
            ..SearchQuery::default()
        };

        let first = archive.search(&first_query, &even).unwrap();
        let second_query = SearchQuery {
            after: first.next.clone(),
            ..first_query
        };
        let second = archive.search(&second_query, &even).unwrap();

        assert_eq!(keys(&first), vec![("s".to_owned(), 0), ("s".to_owned(), 2)]);
        assert!(first.next.is_some());
        assert_eq!(keys(&second), vec![("s".to_owned(), 4)]);
        assert_eq!(second.next, None);
    }

    #[tokio::test]
    async fn search_walks_every_match_once_across_a_shared_millisecond_with_a_predicate() {
        let shared = instant(12, 0, 5);
        let mut records = vec![
            at("0", 1, instant(12, 0, 1)),
            at("0", 2, shared),
            at("1", 2, shared),
            at("2", 2, shared),
            at("3", 2, shared),
            at("0", 3, instant(12, 0, 9)),
        ];
        let mut timeless = record("1", 1, "no time");
        timeless.time = None;
        records.push(timeless);
        let (_root, archive) = archive_with(&records).await;
        let mut query = SearchQuery {
            limit: NonZeroUsize::new(2),
            ..SearchQuery::default()
        };

        let mut walked = Vec::new();
        let mut pages = 0;
        loop {
            let page = archive.search(&query, &|_| true).unwrap();
            pages += 1;
            walked.extend(keys(&page));
            match page.next {
                Some(next) => query.after = Some(next),
                None => break,
            }
        }

        assert_eq!(pages, 4);
        assert_eq!(
            walked,
            vec![
                ("1".to_owned(), 1),
                ("0".to_owned(), 1),
                ("0".to_owned(), 2),
                ("1".to_owned(), 2),
                ("2".to_owned(), 2),
                ("3".to_owned(), 2),
                ("0".to_owned(), 3),
            ]
        );
    }
}
