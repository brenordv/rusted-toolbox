//! Everything EventHub tools keep on disk: the message archive (a redb
//! database per data folder), search over it, the txt/csv/json exporters, the
//! disk-write modes, `config.json` with its local secrets store, and the
//! workspace of saved connection profiles.

pub mod config;
pub mod export;
mod search;
pub mod secret_names;
pub mod store;
pub mod workspace;

use common_capture_store::names::{KeyNames, ToolNames};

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

/// How messages name the two parts of an event's key.
pub const EH_KEYS: KeyNames = KeyNames {
    source: "partition",
    number: "sequence",
};
