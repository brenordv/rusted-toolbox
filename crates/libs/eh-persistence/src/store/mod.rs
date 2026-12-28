//! The message archive: one redb database per data folder, bound to one event
//! hub, holding captured messages, a time index, per-partition checkpoints,
//! and the export log.

mod eh_writes;
pub(crate) mod schema;

use crate::{EH_KEYS, EH_TOOL};
use anyhow::{Context, anyhow};
use chrono::{DateTime, Utc};
use common_capture::record::StoreOutcome;
use common_capture_store::archive::{Archive, ArchiveSpec, ArchiveView, MetaRead};
use common_capture_store::paths::DataPaths;
use eh_core::connection::EventHubIdentity;
use eh_core::engine::{Checkpoint, MessageSink};
use eh_core::models::{CapturedMessage, MessageKey};
use redb::{ReadableTable, WriteTransaction};
use schema::{
    CHECKPOINTS, CREATED_ON_KEY, EVENT_HUB_KEY, NAMESPACE_KEY, SCHEMA_VERSION, decode_checkpoint,
    message_table_key,
};

/// The EventHub archive: the shared tables plus `checkpoints`.
pub(crate) static EH_ARCHIVE: ArchiveSpec = ArchiveSpec {
    tool: EH_TOOL,
    keys: EH_KEYS,
    schema_version: SCHEMA_VERSION,
    create_tool_tables,
};

fn create_tool_tables(transaction: &WriteTransaction) -> anyhow::Result<()> {
    transaction.open_table(CHECKPOINTS)?;
    Ok(())
}

/// A handle to an open archive. Clones share one database and one writer
/// thread; the archive file stays locked until the last handle is closed or
/// dropped.
///
/// The synchronous methods read the database directly and block; call them
/// from `spawn_blocking` when on an async runtime. Dropping the last handle
/// also blocks while the writer finishes; async callers use
/// [`close`](Self::close) instead.
#[derive(Clone)]
pub struct MessageStore {
    archive: Archive<CapturedMessage>,
}

impl MessageStore {
    /// Opens the data folder's archive, creating the folder and the file when
    /// missing, and starts its writer thread.
    ///
    /// # Errors
    /// Fails when the folder or file cannot be created, when another process
    /// (or another handle in this one) has the archive open, when the file is
    /// a redb database that is not an archive, or when it has a schema version
    /// this build does not read.
    pub fn open(paths: &DataPaths) -> anyhow::Result<Self> {
        Ok(Self {
            archive: Archive::open(paths, &EH_ARCHIVE)?,
        })
    }

    /// Returns the message stored under `key`, or `None`.
    ///
    /// # Errors
    /// Fails when the archive cannot be read or the stored value does not
    /// decode.
    pub fn get(&self, key: &MessageKey) -> anyhow::Result<Option<CapturedMessage>> {
        self.archive.get(message_table_key(key))
    }

    /// Stops the writer, closes the database, and releases the file lock,
    /// returning any error from closing. Only the last handle can close. When
    /// a checkpoint read whose caller stopped waiting still holds the
    /// database, this returns at once and the lock is released when that read
    /// finishes.
    ///
    /// # Errors
    /// Fails when other handles to the archive are still open (this handle is
    /// consumed either way), when the writer had died, or when redb reports an
    /// error while closing.
    pub async fn close(self) -> anyhow::Result<()> {
        self.archive.close().await
    }

    /// Why the archive takes no more writes through this handle and its
    /// clones: the cause of the batch that failed, or of the writer thread's
    /// death. `None` while writes still work. Reads work either way.
    pub fn write_failure(&self) -> Option<String> {
        self.archive.write_failure()
    }

    /// Whether no clone of this handle is alive, so [`close`](Self::close)
    /// on it would release the archive.
    pub fn is_last_handle(&self) -> bool {
        self.archive.is_last_handle()
    }

    /// The event hub the archive is bound to, or `None` before the first
    /// bind.
    pub(crate) fn binding(&self) -> anyhow::Result<Option<EventHubIdentity>> {
        self.archive.read(|view| read_binding(view))
    }

    pub(crate) fn archive(&self) -> &Archive<CapturedMessage> {
        &self.archive
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_archive(archive: Archive<CapturedMessage>) -> Self {
        Self { archive }
    }

    #[cfg(test)]
    pub(crate) fn message_count(&self) -> anyhow::Result<u64> {
        use common_capture_store::test_support::raw::MESSAGES;
        use redb::ReadableTableMetadata;

        let read = self.begin_read()?;
        let messages = read.open_table(MESSAGES)?;

        Ok(messages.len()?)
    }

    #[cfg(test)]
    pub(crate) fn begin_read(&self) -> anyhow::Result<redb::ReadTransaction> {
        common_capture_store::test_support::raw::begin_read(&self.archive)
    }

    #[cfg(test)]
    pub(crate) fn database(&self) -> std::sync::Arc<redb::Database> {
        common_capture_store::test_support::raw::database(&self.archive)
    }
}

impl MessageSink for MessageStore {
    async fn bind(&self, hub: &EventHubIdentity) -> anyhow::Result<()> {
        let hub = hub.clone();
        self.archive
            .write(move |txn| eh_writes::bind(txn, &hub))
            .await
    }

    async fn store(
        &self,
        message: &CapturedMessage,
        checkpoint: &Checkpoint,
        dedup: bool,
    ) -> anyhow::Result<StoreOutcome> {
        let message = message.clone();
        let checkpoint = checkpoint.clone();
        self.archive
            .write(move |txn| eh_writes::store(txn, &message, &checkpoint, dedup))
            .await
    }

    /// Reads on a blocking thread that holds only the database, never a store
    /// handle, so a read whose caller stopped waiting never counts as an open
    /// handle.
    async fn load_checkpoint(&self, partition_id: &str) -> anyhow::Result<Option<Checkpoint>> {
        let partition_id = partition_id.to_owned();
        self.archive
            .read_detached(move |view| read_checkpoint(view, &partition_id))
            .await
    }
}

fn read_checkpoint(
    view: &ArchiveView<'_>,
    partition_id: &str,
) -> anyhow::Result<Option<Checkpoint>> {
    let checkpoints = view
        .transaction()
        .open_table(CHECKPOINTS)
        .context("Failed to open the archive's checkpoints table")?;
    let stored = checkpoints
        .get(partition_id)
        .context("Failed to read a checkpoint")?;

    stored
        .map(|guard| decode_checkpoint(partition_id, guard.value()))
        .transpose()
}

/// Reads the bound event hub from the archive's meta table.
pub(crate) fn read_binding(meta: &impl MetaRead) -> anyhow::Result<Option<EventHubIdentity>> {
    let namespace = meta
        .meta(NAMESPACE_KEY)
        .context("Failed to read the archive's namespace")?;
    let event_hub = meta
        .meta(EVENT_HUB_KEY)
        .context("Failed to read the archive's event hub")?;
    let created_on = meta
        .meta(CREATED_ON_KEY)
        .context("Failed to read the archive's event hub creation time")?
        .map(|stored| {
            DateTime::parse_from_rfc3339(&stored)
                .map(|time| time.with_timezone(&Utc))
                .context("The archive's event hub creation time could not be read")
        })
        .transpose()?;

    match (namespace, event_hub) {
        (Some(fully_qualified_namespace), Some(event_hub_name)) => Ok(Some(EventHubIdentity {
            fully_qualified_namespace,
            event_hub_name,
            created_on,
        })),
        (None, None) if created_on.is_none() => Ok(None),
        (None, None) | (Some(_), None) | (None, Some(_)) => {
            Err(anyhow!("The archive's event hub binding is incomplete"))
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod tests;
