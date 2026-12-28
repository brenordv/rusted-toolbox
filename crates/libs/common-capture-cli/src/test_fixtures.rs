//! What this crate's tests share: the words of two tools and a config type.

use crate::tool::ToolWords;
use common_capture_store::config_file::{
    DiskWriteSettings, ExportSettings, StorageSettings, ToolConfigFile,
};
use serde::{Deserialize, Serialize};

/// The words the eh tool passes.
pub(crate) const EH_WORDS: ToolWords = ToolWords {
    name: "eh",
    read_command: "eh read",
    save_flags: "<target flags>",
    unit: "event",
    time_verb: "enqueued",
    units: "events",
    data_folder: ".eh-data",
    profile_help: "Use the saved profile NAME (its config.json and data folder) instead of this \
                   folder's config.json; with --save-config, save to it, creating it if needed",
};

/// Words that no tool uses, so a text that names a tool without them stands out.
pub(crate) const ZZ_WORDS: ToolWords = ToolWords {
    name: "zz",
    read_command: "zz",
    save_flags: "zz",
    unit: "zz",
    time_verb: "zz",
    units: "zz",
    data_folder: "zz",
    profile_help: "zz",
};

/// A config marked `"eh"`, schema version 1, with the parts of eh's config
/// that these tests read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TestConfig {
    pub tool: String,
    pub schema_version: u32,
    pub target: TestTarget,
    #[serde(default)]
    pub storage: TestStorage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TestTarget {
    pub namespace: String,
    pub event_hub: Option<String>,
}

impl ToolConfigFile for TestConfig {
    const TOOL_MARKER: &'static str = "eh";
    const SCHEMA_VERSION: u32 = 1;

    fn tool(&self) -> &str {
        &self.tool
    }

    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

/// Storage settings with eh's defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TestStorage {
    pub base_data_folder: String,
    pub disk_write: DiskWriteSettings,
    pub export: ExportSettings,
}

impl Default for TestStorage {
    fn default() -> Self {
        Self {
            base_data_folder: ".eh-data".to_owned(),
            disk_write: DiskWriteSettings::default(),
            export: ExportSettings::default(),
        }
    }
}

impl StorageSettings for TestStorage {
    fn base_data_folder(&self) -> &str {
        &self.base_data_folder
    }

    fn base_data_folder_mut(&mut self) -> &mut String {
        &mut self.base_data_folder
    }

    fn disk_write(&self) -> &DiskWriteSettings {
        &self.disk_write
    }

    fn disk_write_mut(&mut self) -> &mut DiskWriteSettings {
        &mut self.disk_write
    }

    fn export(&self) -> &ExportSettings {
        &self.export
    }

    fn export_mut(&mut self) -> &mut ExportSettings {
        &mut self.export
    }
}
