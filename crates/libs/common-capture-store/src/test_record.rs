//! A record with nothing but the fields `CaptureRecord` reads, its export
//! layout, and the archive spec the tests open.

use crate::archive::{Archive, ArchiveSpec};
use crate::export::ExportLayout;
use crate::names::{KeyNames, ToolNames};
use crate::paths::DataPaths;
use chrono::{DateTime, TimeZone, Utc};
use common_capture::record::CaptureRecord;
use redb::WriteTransaction;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TestRecord {
    pub(crate) source: String,
    pub(crate) number: i64,
    pub(crate) time: Option<DateTime<Utc>>,
    pub(crate) captured: DateTime<Utc>,
    pub(crate) body: String,
}

impl CaptureRecord for TestRecord {
    fn key_parts(&self) -> (&str, i64) {
        (&self.source, self.number)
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

/// A time on 2026-07-02.
pub(crate) fn instant(hour: u32, minute: u32, second: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 7, 2, hour, minute, second)
        .unwrap()
}

/// A record whose time is `number` seconds after 12:00:00 and which was
/// captured `number` seconds after 12:30:00.
pub(crate) fn record(source: &str, number: i64, body: &str) -> TestRecord {
    let offset = chrono::Duration::seconds(number);
    TestRecord {
        source: source.to_owned(),
        number,
        time: Some(instant(12, 0, 0) + offset),
        captured: instant(12, 30, 0) + offset,
        body: body.to_owned(),
    }
}

pub(crate) struct TestLayout;

#[derive(Serialize)]
pub(crate) struct TestRow<'a> {
    source: &'a str,
    body: &'a str,
}

impl ExportLayout<TestRecord> for TestLayout {
    type Row<'a> = TestRow<'a>;

    fn details(&self, record: &TestRecord) -> String {
        format!("details:{}", record.body)
    }

    fn metadata_header(&self) -> &'static [&'static str] {
        &["source", "body"]
    }

    fn metadata_row<'a>(&'a self, record: &'a TestRecord) -> TestRow<'a> {
        TestRow {
            source: &record.source,
            body: &record.body,
        }
    }

    fn csv_fields(&self, row: &TestRow<'_>) -> anyhow::Result<Vec<String>> {
        Ok(vec![row.source.to_owned(), row.body.to_owned()])
    }

    fn file_stem(&self, record: &TestRecord) -> String {
        record.number.to_string()
    }
}

fn no_tool_tables(_transaction: &WriteTransaction) -> anyhow::Result<()> {
    Ok(())
}

pub(crate) static TEST_SPEC: ArchiveSpec = ArchiveSpec {
    tool: ToolNames {
        cli: "t",
        gui: "t-gui",
        archive_file: "t-archive.redb",
        secrets_file: "t-secrets.redb",
    },
    keys: KeyNames {
        source: "source",
        number: "number",
    },
    schema_version: "t-1",
    create_tool_tables: no_tool_tables,
};

/// A second tool's spec, with its own file names.
pub(crate) static OTHER_SPEC: ArchiveSpec = ArchiveSpec {
    tool: ToolNames {
        cli: "u",
        gui: "u-gui",
        archive_file: "u-archive.redb",
        secrets_file: "u-secrets.redb",
    },
    keys: KeyNames {
        source: "source",
        number: "number",
    },
    schema_version: "u-1",
    create_tool_tables: no_tool_tables,
};

/// A new archive of [`TEST_SPEC`] in a temporary data folder.
pub(crate) fn new_archive() -> (tempfile::TempDir, DataPaths, Archive<TestRecord>) {
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));
    let archive = Archive::open(&paths, &TEST_SPEC).unwrap();
    (root, paths, archive)
}

/// A new archive that holds `records`.
pub(crate) async fn archive_with(
    records: &[TestRecord],
) -> (tempfile::TempDir, Archive<TestRecord>) {
    let (root, _paths, archive) = new_archive();
    for record in records {
        let record = record.clone();
        archive
            .write(move |txn| txn.insert(&record, false))
            .await
            .unwrap();
    }
    (root, archive)
}
