//! Archives whose writes fail on demand, for tests of what follows a failed
//! write: a store over a backend that can be switched to fail, and a store
//! whose writer thread dies on its first batch.

use super::{EH_ARCHIVE, MessageStore};
use common_capture_store::paths::DataPaths;
use common_capture_store::test_support::{archive_with_dead_writer, failing_archive};
use eh_core::connection::EventHubIdentity;
use eh_core::engine::MessageSink;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// An in-memory archive named `memory-archive`, bound to the event hub
/// `orders.servicebus.windows.net/orders`, whose writes fail with "simulated
/// disk failure" once the returned flag is set.
///
/// # Errors
/// Fails when the in-memory database cannot be created or bound.
pub async fn failing_store() -> anyhow::Result<(MessageStore, Arc<AtomicBool>)> {
    let (archive, failing) = failing_archive(&EH_ARCHIVE)?;
    let store = MessageStore::from_archive(archive);
    store
        .bind(&EventHubIdentity {
            fully_qualified_namespace: "orders.servicebus.windows.net".to_owned(),
            event_hub_name: "orders".to_owned(),
            created_on: None,
        })
        .await?;
    Ok((store, failing))
}

/// Opens the archive file of `paths`, creating the data folder when missing,
/// with a writer thread that panics with "simulated writer bug" on its first
/// batch. The file holds the lock a real open would, and no archive tables
/// until a real open creates them.
///
/// # Errors
/// Fails when the data folder or the file cannot be opened, or the writer
/// thread cannot start.
pub fn store_with_dead_writer(paths: &DataPaths) -> anyhow::Result<MessageStore> {
    Ok(MessageStore::from_archive(archive_with_dead_writer(
        paths,
        &EH_ARCHIVE,
    )?))
}
