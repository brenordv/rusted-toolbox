//! The app's one archive handle ([`common_gui_capture::store_slot`]), over mqtt's archive.

use common_capture_store::archive::Archive;
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{SearchPage, SearchQuery};
use common_gui_capture::store_slot::{self, ArchiveAccess, SlotStore};
use mqtt_core::models::MqttMessage;
use mqtt_core::storage::archive::open_archive;
use mqtt_core::storage::layout::MqttLayout;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The archive the slot holds, whose clones share one open file.
#[derive(Clone)]
pub struct MqttArchive(pub Archive<MqttMessage>);

impl SlotStore for MqttArchive {
    fn open(paths: &DataPaths) -> anyhow::Result<Self> {
        open_archive(paths).map(Self)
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

impl ArchiveAccess<MqttMessage> for MqttArchive {
    fn export_one(
        &self,
        (topic, sequence): &(String, i64),
        options: &ExportOptions,
        destination: &Path,
    ) -> anyhow::Result<()> {
        self.0
            .export_one((topic, *sequence), options, &MqttLayout, destination)
    }

    fn search(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&MqttMessage) -> bool,
    ) -> anyhow::Result<SearchPage<MqttMessage>> {
        self.0.search(query, also)
    }

    fn export(
        &self,
        query: &SearchQuery,
        also: &dyn Fn(&MqttMessage) -> bool,
        options: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        self.0
            .export(query, also, options, &MqttLayout, progress, cancel)
    }
}

/// The one archive handle every part of the app borrows a clone from.
pub type StoreSlot = store_slot::StoreSlot<MqttArchive>;

/// An empty slot on `folder`, whose errors name mqtt-gui.
pub fn new_slot(folder: DataPaths) -> StoreSlot {
    StoreSlot::new(folder, "mqtt-gui")
}

#[cfg(test)]
mod tests;
