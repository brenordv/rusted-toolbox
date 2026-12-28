//! Rows, pages, and a real search cursor for the archive section's tests, and an archive that
//! notes what it was asked for.

use crate::store_slot::{ArchiveAccess, SlotStore};
use crate::test_records::{TestRecord, captured};
use common_capture_store::archive::{Archive, ArchiveSpec};
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::names::{KeyNames, ToolNames};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{SearchCursor, SearchPage, SearchQuery};
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static SPEC: ArchiveSpec = ArchiveSpec {
    tool: ToolNames {
        cli: "t",
        gui: "t-gui",
        archive_file: "t-archive.redb",
        secrets_file: "t-secrets.redb",
    },
    keys: KeyNames {
        source: "source",
        number: "sequence",
    },
    schema_version: "t-1",
    create_tool_tables: |_| Ok(()),
};

/// `count` records of source "0" numbered from 0.
pub(crate) fn messages(count: usize) -> Vec<TestRecord> {
    (0..count)
        .map(|sequence| captured("0", sequence as i64, &format!("body {sequence}")))
        .collect()
}

/// A page of `items` followed by `next`.
pub(crate) fn page(items: Vec<TestRecord>, next: Option<SearchCursor>) -> SearchPage<TestRecord> {
    SearchPage {
        items,
        next,
        scanned: 0,
    }
}

/// A cursor from a real archive; the model treats it as opaque.
pub(crate) fn cursor() -> SearchCursor {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(&DataPaths::new(dir.path().join("data")), &SPEC).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        for message in messages(2) {
            archive
                .write(move |txn| txn.insert(&message, false))
                .await
                .unwrap();
        }
    });
    let first = SearchQuery {
        limit: NonZeroUsize::new(1),
        ..SearchQuery::default()
    };
    archive.search(&first, &|_| true).unwrap().next.unwrap()
}

/// What a [`FakeArchive`] was asked for: `passed` are the sequences its caller's condition let
/// through.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    Search {
        query: SearchQuery,
        passed: Vec<i64>,
    },
    Export {
        query: SearchQuery,
        passed: Vec<i64>,
    },
}

/// An archive of `records` in memory. It applies only the caller's own condition, answers every
/// search with one page, and notes each call.
#[derive(Clone)]
pub(crate) struct FakeArchive {
    records: Arc<Vec<TestRecord>>,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl FakeArchive {
    pub(crate) fn of(records: Vec<TestRecord>) -> Self {
        Self {
            records: Arc::new(records),
            asked: Arc::default(),
        }
    }

    pub(crate) fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    fn passing(&self, also: &dyn Fn(&TestRecord) -> bool) -> Vec<TestRecord> {
        self.records
            .iter()
            .filter(|record| also(record))
            .cloned()
            .collect()
    }
}

fn sequences(records: &[TestRecord]) -> Vec<i64> {
    records.iter().map(|record| record.sequence).collect()
}

impl SlotStore for FakeArchive {
    fn open(_: &DataPaths) -> anyhow::Result<Self> {
        Ok(Self::of(Vec::new()))
    }

    fn write_failure(&self) -> Option<String> {
        None
    }

    fn is_last_handle(&self) -> bool {
        true
    }

    async fn close(self) -> anyhow::Result<()> {
        Ok(())
    }
}

impl ArchiveAccess<TestRecord> for FakeArchive {
    fn export_one(&self, key: &(String, i64), _: &ExportOptions, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("No message is stored under {}", key.1)
    }

    fn search(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&TestRecord) -> bool,
    ) -> anyhow::Result<SearchPage<TestRecord>> {
        let items = self.passing(also);
        self.asked.lock().unwrap().push(Asked::Search {
            query: query.clone(),
            passed: sequences(&items),
        });
        Ok(page(items, None))
    }

    fn export(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&TestRecord) -> bool,
        _: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        let items = self.passing(also);
        self.asked.lock().unwrap().push(Asked::Export {
            query: query.clone(),
            passed: sequences(&items),
        });
        let mut outcome = ExportOutcome::default();
        for _ in &items {
            if cancel.load(Ordering::Relaxed) {
                outcome.cancelled = true;
                break;
            }
            outcome.exported += 1;
            progress(&outcome);
        }
        Ok(outcome)
    }
}
