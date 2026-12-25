//! The app's one archive handle ([`common_gui_capture::store_slot`]), over eh's archive.

use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{SearchPage, SearchQuery};
use common_gui_capture::store_slot::{self, ArchiveAccess, SlotStore};
use eh_core::models::{CapturedMessage, MessageKey};
use eh_persistence::store::MessageStore;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The archive the slot holds: a [`MessageStore`], whose clones share one open file.
#[derive(Clone)]
pub struct EhArchive(pub MessageStore);

impl SlotStore for EhArchive {
    fn open(paths: &DataPaths) -> anyhow::Result<Self> {
        MessageStore::open(paths).map(Self)
    }

    fn write_failure(&self) -> Option<String> {
        self.0.write_failure()
    }

    fn is_last_handle(&self) -> bool {
        self.0.is_last_handle()
    }

    async fn close(self) -> anyhow::Result<()> {
        self.0.close().await
    }
}

impl ArchiveAccess<CapturedMessage> for EhArchive {
    fn export_one(
        &self,
        key: &MessageKey,
        options: &ExportOptions,
        destination: &Path,
    ) -> anyhow::Result<()> {
        self.0.export_one(key, options, destination)
    }

    fn search(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&CapturedMessage) -> bool,
    ) -> anyhow::Result<SearchPage<CapturedMessage>> {
        self.0.search_where(query, also)
    }

    fn export(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&CapturedMessage) -> bool,
        options: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        self.0.export_where(query, also, options, progress, cancel)
    }
}

/// The one archive handle every part of the app borrows a clone from.
pub type StoreSlot = store_slot::StoreSlot<EhArchive>;

/// An empty slot on `folder`, whose errors name eh-gui.
pub fn new_slot(folder: DataPaths) -> StoreSlot {
    StoreSlot::new(folder, "eh-gui")
}

#[cfg(test)]
mod tests;
