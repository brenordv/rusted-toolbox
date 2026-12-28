//! Exporting archived messages to txt, csv, or json files, and the disk-write
//! modes that dump messages while they are captured.

#[cfg(test)]
mod formats;
mod render;
mod writing_sink;

pub use render::format_full_message;
pub use writing_sink::WritingSink;

use crate::store::MessageStore;
use crate::store::schema::message_table_key;
use common_capture_store::export::{ExportLayout, ExportOptions, ExportOutcome};
use common_capture_store::search::SearchQuery;
use common_utils::string_utils::sanitize_string_for_filename;
use eh_core::models::{CapturedMessage, MessageKey};
use render::{METADATA_HEADER, MetadataRow};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// How an event is written with its metadata: the details block, the
/// eight-column row, and `<partition>-<sequence>` in file names.
pub(crate) struct EhLayout {
    /// The event hub name written in the `entity_path` column.
    pub(crate) entity_path: String,
}

impl ExportLayout<CapturedMessage> for EhLayout {
    type Row<'a> = MetadataRow<'a>;

    fn details(&self, record: &CapturedMessage) -> String {
        format_full_message(record)
    }

    fn metadata_header(&self) -> &'static [&'static str] {
        &METADATA_HEADER
    }

    fn metadata_row<'a>(&'a self, record: &'a CapturedMessage) -> MetadataRow<'a> {
        MetadataRow::new(record, &self.entity_path)
    }

    fn csv_fields(&self, row: &MetadataRow<'_>) -> anyhow::Result<Vec<String>> {
        let properties = row.properties_cell()?;
        Ok(row.fields(&properties).map(str::to_owned).to_vec())
    }

    fn file_stem(&self, record: &CapturedMessage) -> String {
        format!(
            "{}-{}",
            sanitize_string_for_filename(&record.key.partition_id),
            record.key.sequence_number
        )
    }
}

impl MessageStore {
    /// Exports every message matching `query`. A file that fails is counted
    /// and the export continues; `progress` is called after each message;
    /// `cancel` is checked between messages, so every file written stays
    /// complete for its format.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or the export log cannot be
    /// updated.
    pub fn export(
        &self,
        query: &SearchQuery,
        options: &ExportOptions,
        progress: impl FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        self.export_where(query, &|_| true, options, progress, cancel)
    }

    /// [`export`](Self::export) of the messages that also pass `also`.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or the export log cannot be
    /// updated.
    pub fn export_where(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&CapturedMessage) -> bool,
        options: &ExportOptions,
        progress: impl FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        let layout = self.layout()?;
        self.archive()
            .export(query, also, options, &layout, progress, cancel)
    }

    /// Writes the message stored under `key` to `destination` in the options'
    /// format, replacing an existing file. The export log is not touched: this
    /// is a copy, not an export run.
    ///
    /// # Errors
    /// Fails when no message is stored under `key`, or the file cannot be
    /// written.
    pub fn export_one(
        &self,
        key: &MessageKey,
        options: &ExportOptions,
        destination: &Path,
    ) -> anyhow::Result<()> {
        let layout = self.layout()?;
        self.archive()
            .export_one(message_table_key(key), options, &layout, destination)
    }

    /// The layout of this archive's exports. The entity path is the bound
    /// event hub's name; it is empty for an archive that was never bound (it
    /// holds no messages either).
    pub(crate) fn layout(&self) -> anyhow::Result<EhLayout> {
        Ok(EhLayout {
            entity_path: self
                .binding()?
                .map(|hub| hub.event_hub_name)
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests;
