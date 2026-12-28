//! The mqtt archive: its names and files in a data folder, and the sink a session stores
//! through, which numbers each message inside the archive's write.

use crate::models::{MqttMessage, ReceivedMessage};
use crate::session::MessageSink;
use crate::storage::layout::MqttLayout;
use anyhow::anyhow;
use common_capture::filters::CaptureFilters;
use common_capture::record::{CaptureRecord, StoreOutcome};
use common_capture_store::archive::{Applied, Archive, ArchiveSpec, ArchiveTxn, MetaRead};
use common_capture_store::export::{DiskWriteConfig, DiskWriter, ExportOutcome};
use common_capture_store::names::{KeyNames, ToolNames, display_source};
use common_capture_store::paths::DataPaths;
use tracing::warn;

/// mqtt's binaries and its file names in a data folder. The files are mqtt's own, so a folder
/// that another capture tool also uses keeps the two tools' files apart.
pub const MQTT_TOOL: ToolNames = ToolNames {
    cli: "mqtt",
    gui: "mqtt-gui",
    archive_file: "mqtt-archive.redb",
    secrets_file: "mqtt-secrets.redb",
};

/// How messages name the two parts of a stored message's key: "topic t, sequence n".
pub const MQTT_KEYS: KeyNames = KeyNames {
    source: "topic",
    number: "sequence",
};

/// The data folder a run uses unless told otherwise.
pub const DEFAULT_DATA_FOLDER: &str = ".mqtt-data";

/// The mqtt archive: the shared tables and no table of its own.
pub static MQTT_ARCHIVE: ArchiveSpec = ArchiveSpec {
    tool: MQTT_TOOL,
    keys: MQTT_KEYS,
    schema_version: "mqtt-1",
    create_tool_tables: |_| Ok(()),
};

/// The `meta` key that holds the highest sequence stored, as decimal text.
pub const LAST_SEQUENCE_KEY: &str = "last_sequence";

/// Opens the data folder's mqtt archive, creating the folder and the file when missing. This
/// blocks.
///
/// # Errors
/// Fails when the folder or the file cannot be created, when the archive is already open, and
/// when the file is not an mqtt archive of this schema version.
pub fn open_archive(paths: &DataPaths) -> anyhow::Result<Archive<MqttMessage>> {
    Archive::open(paths, &MQTT_ARCHIVE)
}

/// A [`MessageSink`] that numbers and stores each message in the archive, and writes dumps of
/// the stored messages that pass the current filters. Clones share the archive, the filters, and
/// the at-end list.
#[derive(Clone)]
pub struct ArchiveSink {
    archive: Archive<MqttMessage>,
    disk: DiskWriter<MqttMessage, MqttLayout>,
}

impl ArchiveSink {
    pub fn new(
        archive: Archive<MqttMessage>,
        disk: DiskWriteConfig,
        filters: CaptureFilters,
    ) -> Self {
        let disk = DiskWriter::new(archive.clone(), MqttLayout, disk, filters);
        Self { archive, disk }
    }

    /// Replaces the filters a message must pass to be dumped; dumps already written stay.
    pub fn set_filters(&self, filters: CaptureFilters) {
        self.disk.set_filters(filters);
    }

    /// Writes the run's dumps in at-end mode (nothing to do in the other modes), calling
    /// `progress` after each. A file that fails is counted and the rest are still written.
    ///
    /// # Errors
    /// Fails when the archive cannot be read; the messages stay queued, so a later call writes
    /// them all again.
    pub async fn finish(
        &self,
        progress: impl FnMut(&ExportOutcome) + Send + 'static,
    ) -> anyhow::Result<ExportOutcome> {
        self.disk.finish(progress).await
    }

    /// Closes the archive and releases its file.
    ///
    /// # Errors
    /// Fails when other handles to the archive (other clones of this sink included) are still
    /// open, or the archive fails to close.
    pub async fn close(self) -> anyhow::Result<()> {
        let Self { archive, disk } = self;
        drop(disk);
        archive.close().await
    }
}

impl MessageSink for ArchiveSink {
    /// One archive write numbers the message, stores it, and moves the counter; then the
    /// message's dump is written or queued. A dump that cannot be written fails the call, and
    /// the message stays in the archive.
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        let (message, outcome) = self
            .archive
            .write(move |txn| store_numbered(txn, received))
            .await?;
        self.disk.after_store(&message, outcome).await?;
        Ok(message)
    }

    /// One archive write numbers and stores the whole batch, up to the first message the archive
    /// refuses; then the dump of each stored message is written or queued. The refusal is the
    /// error, else the first dump that could not be written. A dump that fails beside another
    /// error is logged.
    async fn store_all(
        &self,
        batch: Vec<ReceivedMessage>,
    ) -> (Vec<MqttMessage>, Option<anyhow::Error>) {
        let written = self.archive.write(move |txn| store_batch(txn, batch)).await;
        let (numbered, mut error) = match written {
            Ok(written) => written,
            Err(error) => return (Vec::new(), Some(error)),
        };

        let mut stored = Vec::with_capacity(numbered.len());
        for (message, outcome) in numbered {
            if let Err(failed) = self.disk.after_store(&message, outcome).await {
                if error.is_some() {
                    warn!(error = %format!("{failed:#}"), "A message file could not be written");
                } else {
                    error = Some(failed);
                }
            }
            stored.push(message);
        }
        (stored, error)
    }
}

/// What [`store_batch`] wrote, in order, and the refusal that ended it early.
type StoredBatch = (Vec<(MqttMessage, StoreOutcome)>, Option<anyhow::Error>);

/// Stores `batch` in its order with [`store_numbered`] and stops at the first refusal. The
/// refusal is part of the value: the messages before it are written and must be committed.
///
/// # Errors
/// Fails only when the archive cannot be read or written, which fails the whole batch.
fn store_batch(
    txn: &mut ArchiveTxn<'_, MqttMessage>,
    batch: Vec<ReceivedMessage>,
) -> anyhow::Result<Applied<StoredBatch>> {
    let mut stored = Vec::with_capacity(batch.len());
    for received in batch {
        match store_numbered(txn, received)? {
            Applied::Done(numbered) => stored.push(numbered),
            Applied::Refused(refused) => return Ok(Applied::Done((stored, Some(refused)))),
        }
    }
    Ok(Applied::Done((stored, None)))
}

/// Stores `received` at the sequence after the archive's last one and writes that sequence back
/// as the last, all in the write's own transaction, so every sink on one archive draws from one
/// counter. This is the only place a sequence is chosen and the only writer of
/// [`LAST_SEQUENCE_KEY`].
///
/// A counter that is not a number, a counter below zero, a counter that cannot grow, and a message already stored at
/// the next sequence are refusals, decided before the first write: only this request fails.
///
/// # Errors
/// Fails only when the archive cannot be read or written, which fails the whole batch.
fn store_numbered(
    txn: &mut ArchiveTxn<'_, MqttMessage>,
    received: ReceivedMessage,
) -> anyhow::Result<Applied<(MqttMessage, StoreOutcome)>> {
    let last = match txn.meta(LAST_SEQUENCE_KEY)? {
        None => 0,
        Some(stored) => match stored.parse::<i64>() {
            Ok(last) if last >= 0 => last,
            Ok(_) => {
                return Ok(Applied::Refused(anyhow!(
                    "The mqtt archive's last sequence is below zero; the archive is damaged"
                )));
            }
            Err(_) => {
                return Ok(Applied::Refused(anyhow!(
                    "The mqtt archive's last sequence is not a number; the archive is damaged"
                )));
            }
        },
    };
    let Some(sequence) = last.checked_add(1) else {
        return Ok(Applied::Refused(anyhow!(
            "The mqtt archive's last sequence is the largest number it can hold; the archive is \
             damaged"
        )));
    };
    let message = received.with_sequence(sequence);

    let outcome = match txn.insert(&message, true)? {
        Applied::Refused(refused) => return Ok(Applied::Refused(refused)),
        Applied::Done(outcome) => outcome,
    };
    if !outcome.newly_stored {
        let (topic, sequence) = message.key_parts();
        return Ok(Applied::Refused(anyhow!(
            "The mqtt archive already holds topic {}, sequence {sequence}; the archive is damaged",
            display_source(topic)
        )));
    }
    txn.set_meta(LAST_SEQUENCE_KEY, &sequence.to_string())?;

    Ok(Applied::Done((message, outcome)))
}

#[cfg(test)]
mod tests;
