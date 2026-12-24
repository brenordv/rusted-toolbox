//! The disk-write modes: text files of the stored records that pass the
//! capture filters, written right away or when the run finishes.

use crate::archive::Archive;
use crate::export::{ExportLayout, ExportOutcome};
use anyhow::{Context, anyhow};
use common_capture::filters::CaptureFilters;
use common_capture::record::{CaptureRecord, StoreOutcome};
use common_file_utils::permissions::{create_dir_all_owner_only, open_owner_only};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::watch;

/// When captured messages are also written to text files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskWriteMode {
    /// Only the archive.
    #[default]
    Off,
    /// Each message as it is stored.
    Immediate,
    /// Every message of the run when [`DiskWriter::finish`] is called.
    AtEnd,
}

/// Where and how message dumps are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskWriteConfig {
    pub mode: DiskWriteMode,
    /// The folder dumps go to; each day gets a `YYYY-MM-DD` subfolder.
    pub inbound_dir: PathBuf,
    /// Write only the body instead of the details block.
    pub content_only: bool,
}

/// Writes dumps of newly stored records that pass the current filters, right
/// away or at [`finish`](Self::finish). Clones share the filters and the
/// at-end list.
pub struct DiskWriter<R: CaptureRecord, L: ExportLayout<R>> {
    archive: Archive<R>,
    layout: Arc<L>,
    config: Arc<DiskWriteConfig>,
    filters: Arc<watch::Sender<CaptureFilters>>,
    pending: Arc<Mutex<Vec<(String, i64)>>>,
}

impl<R: CaptureRecord, L: ExportLayout<R>> Clone for DiskWriter<R, L> {
    fn clone(&self) -> Self {
        Self {
            archive: self.archive.clone(),
            layout: Arc::clone(&self.layout),
            config: Arc::clone(&self.config),
            filters: Arc::clone(&self.filters),
            pending: Arc::clone(&self.pending),
        }
    }
}

impl<R: CaptureRecord, L: ExportLayout<R> + Send + 'static> DiskWriter<R, L> {
    pub fn new(
        archive: Archive<R>,
        layout: L,
        config: DiskWriteConfig,
        filters: CaptureFilters,
    ) -> Self {
        Self {
            archive,
            layout: Arc::new(layout),
            config: Arc::new(config),
            filters: Arc::new(watch::Sender::new(filters)),
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Replaces the filters a message must pass to be written; messages
    /// already written stay.
    pub fn set_filters(&self, filters: CaptureFilters) {
        self.filters.send_replace(filters);
    }

    /// Call after `record` was stored with `outcome`. Nothing happens when
    /// the record was not newly stored or does not pass the filters;
    /// otherwise its dump is written (immediate mode) or its key is kept for
    /// [`finish`](Self::finish) (at-end mode).
    ///
    /// # Errors
    /// Fails when an immediate dump cannot be written, or the at-end list is
    /// unusable after a panic.
    pub async fn after_store(&self, record: &R, outcome: StoreOutcome) -> anyhow::Result<()> {
        let passes = self.filters.borrow().matches(record);
        if !outcome.newly_stored || !passes {
            return Ok(());
        }

        match self.config.mode {
            DiskWriteMode::Off => {}
            DiskWriteMode::Immediate => {
                let path = dump_path(&self.config.inbound_dir, record, &*self.layout);
                let content = dump_content(record, &*self.layout, self.config.content_only);
                tokio::task::spawn_blocking(move || write_dump(&path, &content))
                    .await
                    .context("Writing a message file stopped unexpectedly")??;
            }
            DiskWriteMode::AtEnd => {
                let (source, number) = record.key_parts();
                self.pending()?.push((source.to_owned(), number));
            }
        }
        Ok(())
    }

    /// Writes the run's dumps in at-end mode (nothing to do in the other
    /// modes), calling `progress` after each. A file that fails is counted and
    /// the rest are still written.
    ///
    /// # Errors
    /// Fails when the archive cannot be read; the messages stay queued, so a
    /// later call writes them all again.
    pub async fn finish(
        &self,
        mut progress: impl FnMut(&ExportOutcome) + Send + 'static,
    ) -> anyhow::Result<ExportOutcome> {
        match self.config.mode {
            DiskWriteMode::Off | DiskWriteMode::Immediate => Ok(ExportOutcome::default()),
            DiskWriteMode::AtEnd => {
                let keys = std::mem::take(&mut *self.pending()?);
                let retry = keys.clone();
                let archive = self.archive.clone();
                let layout = Arc::clone(&self.layout);
                let config = Arc::clone(&self.config);
                let written = tokio::task::spawn_blocking(move || {
                    write_pending(&archive, &*layout, &config, &keys, &mut progress)
                })
                .await
                .context("Writing the at-end message files stopped unexpectedly")
                .and_then(|outcome| outcome);
                if written.is_err() {
                    let mut pending = self.pending()?;
                    let queued_since = std::mem::replace(&mut *pending, retry);
                    pending.extend(queued_since);
                }
                written
            }
        }
    }

    fn pending(&self) -> anyhow::Result<MutexGuard<'_, Vec<(String, i64)>>> {
        self.pending.lock().map_err(|_| {
            anyhow!("The list of messages to write at the end is unusable after a panic")
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn pending_list(&self) -> Arc<Mutex<Vec<(String, i64)>>> {
        Arc::clone(&self.pending)
    }
}

fn write_pending<R: CaptureRecord, L: ExportLayout<R>>(
    archive: &Archive<R>,
    layout: &L,
    config: &DiskWriteConfig,
    keys: &[(String, i64)],
    progress: &mut impl FnMut(&ExportOutcome),
) -> anyhow::Result<ExportOutcome> {
    let mut outcome = ExportOutcome::default();
    for (source, number) in keys {
        let record = archive.get((source, *number))?.with_context(|| {
            format!(
                "The message at {} is missing from the archive",
                archive.spec().keys.describe(source, *number)
            )
        })?;
        let path = dump_path(&config.inbound_dir, &record, layout);
        match write_dump(&path, &dump_content(&record, layout, config.content_only)) {
            Ok(()) => outcome.exported += 1,
            Err(error) => outcome.record_failure(&path, &error),
        }
        progress(&outcome);
    }
    Ok(outcome)
}

/// `<inbound>/<YYYY-MM-DD>/<capture time>--<file stem>.txt`, in UTC.
fn dump_path<R: CaptureRecord, L: ExportLayout<R>>(
    inbound_dir: &Path,
    record: &R,
    layout: &L,
) -> PathBuf {
    let captured_at = record.captured_at();
    inbound_dir
        .join(captured_at.format("%Y-%m-%d").to_string())
        .join(format!(
            "{}--{}.txt",
            captured_at.format("%Y-%m-%dT%H-%M-%S%.3f"),
            layout.file_stem(record)
        ))
}

fn dump_content<R: CaptureRecord, L: ExportLayout<R>>(
    record: &R,
    layout: &L,
    content_only: bool,
) -> String {
    if content_only {
        record.body().to_owned()
    } else {
        layout.details(record)
    }
}

/// Writes a dump owner-only (0o600 in a 0o700 folder on Unix): dumps hold the
/// same bodies as the archive, even when the inbound folder is outside the
/// data folder.
fn write_dump(path: &Path, content: &str) -> anyhow::Result<()> {
    let write = || -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            create_dir_all_owner_only(parent).context("Failed to create the folder")?;
        }
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        let mut file = open_owner_only(&mut options, path).context("Failed to open the file")?;
        file.write_all(content.as_bytes())
            .context("Failed to write the file")
    };

    write().with_context(|| format!("Failed to write the message file '{}'", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::DataPaths;
    use crate::test_record::{TEST_SPEC, TestLayout, TestRecord, record};
    use crate::test_support::raw;
    use common_capture::filters::TextFilter;

    struct Fixture {
        root: tempfile::TempDir,
        archive: Archive<TestRecord>,
        disk: DiskWriter<TestRecord, TestLayout>,
    }

    impl Fixture {
        fn dumps(&self) -> Vec<String> {
            let mut names = Vec::new();
            if let Ok(days) = std::fs::read_dir(self.root.path().join("inbound")) {
                for day in days {
                    for file in std::fs::read_dir(day.unwrap().path()).unwrap() {
                        names.push(file.unwrap().file_name().to_string_lossy().into_owned());
                    }
                }
            }
            names.sort();
            names
        }

        fn dump(&self, name: &str) -> String {
            std::fs::read_to_string(
                self.root
                    .path()
                    .join("inbound")
                    .join("2026-07-02")
                    .join(name),
            )
            .unwrap()
        }

        async fn store(&self, record: &TestRecord) {
            let stored = record.clone();
            let outcome = self
                .archive
                .write(move |txn| txn.insert(&stored, true))
                .await
                .unwrap();
            self.disk.after_store(record, outcome).await.unwrap();
        }
    }

    fn fixture(mode: DiskWriteMode, content_only: bool, filters: CaptureFilters) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let archive = Archive::open(&DataPaths::new(root.path().join("data")), &TEST_SPEC).unwrap();
        let disk = DiskWriter::new(
            archive.clone(),
            TestLayout,
            DiskWriteConfig {
                mode,
                inbound_dir: root.path().join("inbound"),
                content_only,
            },
            filters,
        );
        Fixture {
            root,
            archive,
            disk,
        }
    }

    fn contains(text: &str) -> CaptureFilters {
        CaptureFilters {
            time: None,
            text: Some(TextFilter::Contains(vec![text.to_owned()])),
        }
    }

    #[tokio::test]
    async fn the_disk_writer_dumps_only_new_records_that_pass_the_filters() {
        let fixture = fixture(DiskWriteMode::Immediate, true, contains("keep"));
        let kept = record("s", 1, "keep me");

        fixture.store(&kept).await;
        fixture.store(&kept).await;
        fixture.store(&record("s", 2, "drop me")).await;

        assert_eq!(
            fixture.dumps(),
            vec!["2026-07-02T12-30-01.000--1.txt".to_owned()]
        );
    }

    #[tokio::test]
    async fn the_disk_writer_requeues_after_a_failed_finish() {
        let fixture = fixture(DiskWriteMode::AtEnd, true, CaptureFilters::default());
        let first = record("s", 1, "one");
        fixture.store(&first).await;
        raw::remove_record(&fixture.archive, ("s", 1)).unwrap();

        let failed = fixture.disk.finish(|_| {}).await.unwrap_err();
        fixture
            .archive
            .write(move |txn| txn.insert(&first, false))
            .await
            .unwrap();
        fixture.store(&record("s", 2, "two")).await;
        let second = fixture.disk.finish(|_| {}).await.unwrap();

        assert!(
            failed
                .to_string()
                .contains("The message at source s, number 1 is missing from the archive"),
            "{failed:#}"
        );
        assert_eq!(second.exported, 2);
        assert_eq!(
            fixture.dumps(),
            vec![
                "2026-07-02T12-30-01.000--1.txt".to_owned(),
                "2026-07-02T12-30-02.000--2.txt".to_owned(),
            ]
        );
    }

    #[rstest::rstest]
    #[case::content_only(true, "body")]
    #[case::details(false, "details:body")]
    #[tokio::test]
    async fn the_details_dump_and_content_only_dump_differ_as_configured(
        #[case] content_only: bool,
        #[case] expected: &str,
    ) {
        let fixture = fixture(
            DiskWriteMode::Immediate,
            content_only,
            CaptureFilters::default(),
        );

        fixture.store(&record("s", 1, "body")).await;

        assert_eq!(fixture.dump("2026-07-02T12-30-01.000--1.txt"), expected);
    }

    #[tokio::test]
    async fn a_poisoned_at_end_list_fails_the_next_store_and_finish() {
        let fixture = fixture(DiskWriteMode::AtEnd, true, CaptureFilters::default());
        let pending = fixture.disk.pending_list();
        std::thread::spawn(move || {
            let _guard = pending.lock().unwrap();
            panic!("poison the list");
        })
        .join()
        .unwrap_err();
        let outcome = StoreOutcome { newly_stored: true };

        let store_error = fixture
            .disk
            .after_store(&record("s", 1, "x"), outcome)
            .await
            .unwrap_err();
        let finish_error = fixture.disk.finish(|_| {}).await.unwrap_err();

        assert!(
            store_error.to_string().contains("unusable after a panic"),
            "{store_error:#}"
        );
        assert!(
            finish_error.to_string().contains("unusable after a panic"),
            "{finish_error:#}"
        );
    }

    #[tokio::test]
    async fn an_immediate_dump_that_cannot_be_written_names_the_file() {
        let fixture = fixture(DiskWriteMode::Immediate, true, CaptureFilters::default());
        std::fs::write(fixture.root.path().join("inbound"), "a file, not a folder").unwrap();
        let outcome = StoreOutcome { newly_stored: true };

        let error = fixture
            .disk
            .after_store(&record("s", 1, "x"), outcome)
            .await
            .unwrap_err();

        assert!(
            format!("{error:#}").contains("Failed to write the message file"),
            "{error:#}"
        );
    }

    #[tokio::test]
    async fn off_mode_writes_nothing_and_finishes_empty() {
        let fixture = fixture(DiskWriteMode::Off, true, CaptureFilters::default());

        fixture.store(&record("s", 1, "x")).await;
        let outcome = fixture.disk.finish(|_| {}).await.unwrap();

        assert!(fixture.dumps().is_empty());
        assert_eq!(outcome, ExportOutcome::default());
    }
}
