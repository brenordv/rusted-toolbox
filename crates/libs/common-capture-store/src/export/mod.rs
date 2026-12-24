//! Exporting archived records to txt, csv, or json files, and the disk-write
//! modes that dump records while they are captured.

mod disk;
mod formats;
mod render;

pub use disk::{DiskWriteConfig, DiskWriteMode, DiskWriter};
pub use formats::write_record_file;
pub use render::{TIMESTAMP_FORMAT, details_frame, one_line};

use crate::archive::Archive;
use crate::archive::schema::EXPORT_LOG;
use crate::search::SearchQuery;
use anyhow::Context;
use chrono::Utc;
use common_capture::record::CaptureRecord;
use redb::ReadableTable;
use render::{file_timestamp, month_and_day};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tracing::{info, warn};

/// Records read per archive page during an export.
const EXPORT_PAGE: usize = 512;
/// Per-file export failures logged one by one before the rest are only
/// counted.
const LOGGED_FAILURES: u64 = 20;

/// The file format of an export.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Txt,
    Csv,
    Json,
}

impl ExportFormat {
    /// The file extension for this format, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}

/// How and where archived records are exported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportOptions {
    pub format: ExportFormat,
    /// Write the details (txt) or the metadata columns (csv, json) along with
    /// the body.
    pub include_metadata: bool,
    /// One file per month instead of one file per message.
    pub condense_output: bool,
    /// Date folders and file names in local time instead of UTC.
    pub use_local_time: bool,
    pub export_folder: PathBuf,
    /// Skip messages the export log says were already exported (an individual
    /// file that no longer exists is exported again).
    pub skip_already_exported: bool,
}

/// The counts of an export run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportOutcome {
    pub exported: u64,
    pub skipped: u64,
    pub failed: u64,
    /// The first failure, with its file path, when any file failed.
    pub first_error: Option<String>,
    /// The run stopped early because its cancel flag was set; matching
    /// messages after that point were not exported.
    pub cancelled: bool,
}

impl ExportOutcome {
    /// Counts a failed file: the first 20 are logged with their path, then
    /// one note says the rest are only counted.
    pub(crate) fn record_failure(&mut self, path: &Path, error: &anyhow::Error) {
        self.failed += 1;
        let rendered = format!("{error:#}");
        if self.failed <= LOGGED_FAILURES {
            warn!(path = %path.display(), error = %rendered, "Failed to write a message file");
        } else if self.failed == LOGGED_FAILURES + 1 {
            warn!("More message files failed; they are counted but no longer logged");
        }
        self.first_error
            .get_or_insert_with(|| format!("{}: {rendered}", path.display()));
    }
}

/// How one tool writes a record with its metadata. The body-only forms are
/// the same for every tool and need no layout.
pub trait ExportLayout<R>: Sync {
    /// The json object written with metadata, and the source of the csv row.
    /// Its field order is the json key order.
    type Row<'a>: Serialize
    where
        Self: 'a,
        R: 'a;

    /// The details block: a txt export with metadata, and a dump that is not
    /// content-only.
    fn details(&self, record: &R) -> String;

    /// The csv header with metadata.
    fn metadata_header(&self) -> &'static [&'static str];

    /// The row of `record`.
    fn metadata_row<'a>(&'a self, record: &'a R) -> Self::Row<'a>;

    /// The csv cells of `row`, in header order.
    ///
    /// # Errors
    /// Fails when a cell cannot be built.
    fn csv_fields(&self, row: &Self::Row<'_>) -> anyhow::Result<Vec<String>>;

    /// What follows the timestamp in the name of an individual export file or
    /// a dump file. It must be safe as part of a file name, whatever text the
    /// record holds.
    fn file_stem(&self, record: &R) -> String;
}

impl<R: CaptureRecord> Archive<R> {
    /// Exports every record that passes `query.filters` and `also`, laid out
    /// by `layout`. A file that fails is counted and the export continues;
    /// `progress` is called after each record; `cancel` is checked between
    /// records, so every file written stays complete for its format.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or the export log cannot be
    /// updated.
    pub fn export<L: ExportLayout<R>>(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&R) -> bool,
        options: &ExportOptions,
        layout: &L,
        mut progress: impl FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        let mut outcome = ExportOutcome::default();
        let mut page_query = SearchQuery {
            filters: query.filters.clone(),
            limit: NonZeroUsize::new(EXPORT_PAGE),
            after: query.after.clone(),
        };
        let started = Instant::now();
        info!(
            folder = %options.export_folder.display(),
            format = ?options.format,
            "Starting an export"
        );

        loop {
            let page = self.search(&page_query, also)?;
            let logged = if options.skip_already_exported {
                self.exported_keys(&page.items)?
            } else {
                HashSet::new()
            };
            let mut exported = Vec::new();
            let mut cancelled = false;
            for record in &page.items {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                let path = export_path(options, record, layout);
                let key = owned_key(record);
                if logged.contains(&key) && (options.condense_output || path.exists()) {
                    outcome.skipped += 1;
                } else {
                    let written = write_record_file(
                        &path,
                        record,
                        layout,
                        options.format,
                        options.include_metadata,
                        options.condense_output,
                    );
                    match written {
                        Ok(()) => {
                            outcome.exported += 1;
                            exported.push(key);
                        }
                        Err(error) => outcome.record_failure(&path, &error),
                    }
                }
                progress(&outcome);
            }
            self.record_exports(&exported)?;

            outcome.cancelled = cancelled;
            match page.next {
                Some(next) if !cancelled => page_query.after = Some(next),
                _ => break,
            }
        }

        info!(
            exported = outcome.exported,
            skipped = outcome.skipped,
            failed = outcome.failed,
            elapsed_ms = started.elapsed().as_millis(),
            "Finished an export"
        );
        Ok(outcome)
    }

    /// Writes the record stored under `key` to `destination` in the options'
    /// format, replacing an existing file. The export log is not touched: this
    /// is a copy, not an export run.
    ///
    /// # Errors
    /// Fails when no record is stored under `key`, or the file cannot be
    /// written.
    pub fn export_one<L: ExportLayout<R>>(
        &self,
        key: (&str, i64),
        options: &ExportOptions,
        layout: &L,
        destination: &Path,
    ) -> anyhow::Result<()> {
        let record = self.get(key)?.with_context(|| {
            format!(
                "No message is stored at {}",
                self.spec().keys.describe(key.0, key.1)
            )
        })?;

        write_record_file(
            destination,
            &record,
            layout,
            options.format,
            options.include_metadata,
            false,
        )
    }

    fn exported_keys(&self, records: &[R]) -> anyhow::Result<HashSet<(String, i64)>> {
        let read = self.begin_read()?;
        let export_log = read
            .open_table(EXPORT_LOG)
            .context("Failed to open the archive's export log")?;
        let mut keys = HashSet::new();
        for record in records {
            if export_log
                .get(record.key_parts())
                .context("Failed to read the export log")?
                .is_some()
            {
                keys.insert(owned_key(record));
            }
        }
        Ok(keys)
    }

    /// Records `keys` as exported now, in one durable write.
    fn record_exports(&self, keys: &[(String, i64)]) -> anyhow::Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let now = Utc::now().timestamp_millis();
        let transaction = self
            .database()
            .begin_write()
            .context("Failed to start an export-log write")?;
        {
            let mut export_log = transaction
                .open_table(EXPORT_LOG)
                .context("Failed to open the archive's export log")?;
            for (source, number) in keys {
                export_log
                    .insert((source.as_str(), *number), now)
                    .context("Failed to update the export log")?;
            }
        }
        transaction.commit().with_context(|| {
            format!(
                "Failed to commit the export log of '{}'",
                self.path().display()
            )
        })
    }
}

fn owned_key<R: CaptureRecord>(record: &R) -> (String, i64) {
    let (source, number) = record.key_parts();
    (source.to_owned(), number)
}

/// `<folder>/<YYYY-MM>/messages-<YYYY-MM>.<ext>` when condensed, otherwise
/// `<folder>/<YYYY-MM>/<DD>/<timestamp>-<file stem>.<ext>`, dated by when the
/// record was captured.
fn export_path<R: CaptureRecord, L: ExportLayout<R>>(
    options: &ExportOptions,
    record: &R,
    layout: &L,
) -> PathBuf {
    let extension = options.format.extension();
    let captured_at = record.captured_at();
    let (month, day) = month_and_day(captured_at, options.use_local_time);
    let month_folder = options.export_folder.join(&month);

    if options.condense_output {
        month_folder.join(format!("messages-{month}.{extension}"))
    } else {
        month_folder.join(day).join(format!(
            "{}-{}.{extension}",
            file_timestamp(captured_at, options.use_local_time),
            layout.file_stem(record)
        ))
    }
}

#[cfg(test)]
mod tests;
