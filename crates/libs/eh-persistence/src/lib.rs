//! Everything EventHub tools keep on disk: the message archive (a redb
//! database per data folder), search over it, the txt/csv/json exporters, the
//! disk-write modes, `config.json` with its local secrets store, and the
//! spec of the workspace of saved connection profiles.

pub mod config;
pub mod export;
mod search;
pub mod secret_names;
pub mod store;

use common_capture_store::names::{KeyNames, ToolNames};
use common_capture_store::workspace::WorkspaceSpec;

/// The data folder a config names unless told otherwise, relative to the folder its
/// `config.json` is in.
pub const DEFAULT_DATA_FOLDER: &str = ".eh-data";

/// The EventHub tools' binaries and their file names in a data folder.
pub const EH_TOOL: ToolNames = ToolNames {
    cli: "eh",
    gui: "eh-gui",
    archive_file: "archive.redb",
    secrets_file: "secrets.redb",
};

/// The workspace of eh's connection profiles: `EH_WORKSPACE` names it, the default is
/// `<home>/.rusted-toolbox/eh/profiles`, and profiles in `<home>/.eh/profiles`, where eh kept
/// them before 2.0.0, are adopted. eh-gui shares it: eh owns the profiles.
pub const EH_WORKSPACE: WorkspaceSpec = WorkspaceSpec {
    env_var: "EH_WORKSPACE",
    tool_folder: "eh",
    legacy_home_folder: Some(".eh"),
    data_label: "eh's profiles",
};

/// How messages name the two parts of an event's key.
pub const EH_KEYS: KeyNames = KeyNames {
    source: "partition",
    number: "sequence",
};

/// Tests of the shared workspace under [`EH_WORKSPACE`] and with eh's config.
#[cfg(test)]
mod workspace {
    mod tests;
}
