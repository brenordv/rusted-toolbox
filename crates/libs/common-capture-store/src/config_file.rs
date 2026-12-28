//! `config.json`: a tool run's saved settings. Each tool has its own config
//! type; this module reads and saves the file for any of them. The file never
//! holds a secret: secret values go to the data folder's secrets file, and the
//! config only says where to find them.

use crate::export::{DiskWriteConfig, DiskWriteMode, ExportFormat};
use crate::paths::DataPaths;
use anyhow::Context;
use common_file_utils::atomic_write::write_via_temp;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

/// The config file's name.
pub const CONFIG_FILE_NAME: &str = "config.json";

const STORED_IN_SECRETS_FILE: &str = "local-db";

/// A tool's saved run configuration: a JSON object marked with the tool's name
/// and a schema version, never holding a secret value.
pub trait ToolConfigFile: Serialize + DeserializeOwned {
    /// The `"tool"` value that marks a `config.json` as this tool's.
    const TOOL_MARKER: &'static str;
    /// The schema version this build reads and writes.
    const SCHEMA_VERSION: u32;

    /// The `"tool"` value this config carries.
    fn tool(&self) -> &str;

    /// The schema version this config carries.
    fn schema_version(&self) -> u32;
}

/// What [`read_config`] found.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfigLoad<C> {
    /// No `config.json` in the folder.
    Missing,
    /// A `config.json` that is not this tool's (no matching `"tool"`, or not
    /// a JSON object at all).
    Foreign,
    Loaded(Box<C>),
}

/// Reads `config.json` from `dir`; logs nothing.
///
/// # Errors
/// Fails when the file cannot be read, when it is marked as this tool's but
/// does not match the config type (the message redacts quoted values and
/// unknown names), or when its schema version is not
/// [`ToolConfigFile::SCHEMA_VERSION`].
pub async fn read_config<C: ToolConfigFile>(dir: &Path) -> anyhow::Result<ConfigLoad<C>> {
    let path = dir.join(CONFIG_FILE_NAME);
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ConfigLoad::Missing);
        }
        Err(error) => {
            return Err(
                anyhow::Error::new(error).context(format!("Failed to read '{}'", path.display()))
            );
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{FEFF}');
    if !is_ours(text, C::TOOL_MARKER) {
        return Ok(ConfigLoad::Foreign);
    }

    let config: C = serde_json::from_str(text).map_err(|error| {
        anyhow::anyhow!(
            "'{}' is an {} config, but it is not valid: {}",
            path.display(),
            C::TOOL_MARKER,
            redact_quoted(&redact_unknown_name(&error.to_string()))
        )
    })?;
    if config.schema_version() != C::SCHEMA_VERSION {
        anyhow::bail!(
            "'{}' has config schema version {}; this build reads version {}",
            path.display(),
            config.schema_version(),
            C::SCHEMA_VERSION
        );
    }
    Ok(ConfigLoad::Loaded(Box::new(config)))
}

/// Whether `text` is a JSON object whose `"tool"` is `marker`. Text that is
/// not JSON at all (another tool's JSONC, a truncated or UTF-16 file) cannot
/// be the tool's config. A leading UTF-8 BOM is ignored.
fn is_ours(text: &str, marker: &str) -> bool {
    let parsed = serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{FEFF}'));
    let Ok(document) = parsed else {
        return false;
    };

    document.get("tool").and_then(serde_json::Value::as_str) == Some(marker)
}

/// Replaces every double-quoted run in a serde message with `"<redacted>"`.
/// serde quotes the offending string value in type errors, and in a config a
/// misplaced string is most often a pasted secret.
fn redact_quoted(message: &str) -> String {
    redact_delimited(message, '"')
}

/// Replaces the name in a serde "unknown field" or "unknown variant" message
/// with `<redacted>`. That name is whatever the file held (a pasted secret, as
/// often as not) and can contain anything, backticks and the word "expected"
/// included, so everything from its opening backtick to the last
/// `` `, expected `` (or `` `, there are no ``) is replaced. The schema's own
/// names after that boundary stay, so the message still says what is valid;
/// with no boundary, the rest of the message goes.
fn redact_unknown_name(message: &str) -> String {
    const OPENERS: [&str; 2] = ["unknown variant `", "unknown field `"];
    const BOUNDARIES: [&str; 2] = ["`, expected", "`, there are no"];

    let Some(name_start) = OPENERS
        .iter()
        .filter_map(|opener| message.find(opener).map(|at| at + opener.len()))
        .min()
    else {
        return message.to_owned();
    };
    let (before, rest) = message.split_at(name_start);
    match BOUNDARIES
        .iter()
        .filter_map(|boundary| rest.rfind(boundary))
        .max()
    {
        Some(name_end) => format!("{before}<redacted>{}", &rest[name_end..]),
        None => format!("{before}<redacted>`"),
    }
}

fn redact_delimited(message: &str, delimiter: char) -> String {
    message
        .split(delimiter)
        .enumerate()
        .map(|(index, part)| if index % 2 == 0 { part } else { "<redacted>" })
        .collect::<Vec<_>>()
        .join(&delimiter.to_string())
}

/// Makes the checks a save needs before anything is written: `config` carries
/// [`ToolConfigFile::TOOL_MARKER`] and [`ToolConfigFile::SCHEMA_VERSION`], and
/// a `config.json` already in `dir` is this tool's. Nothing is written until
/// [`PreparedSave::write`].
///
/// # Errors
/// Fails when `config` is not marked as this tool's, and when an existing
/// `config.json` cannot be read or belongs to another tool.
pub fn prepare_save<'a, C: ToolConfigFile>(
    dir: &Path,
    config: &'a C,
) -> anyhow::Result<PreparedSave<'a, C>> {
    if config.tool() != C::TOOL_MARKER || config.schema_version() != C::SCHEMA_VERSION {
        anyhow::bail!(
            "Refusing to save a config without \"tool\": \"{}\" and schema version {}",
            C::TOOL_MARKER,
            C::SCHEMA_VERSION
        );
    }
    let path = dir.join(CONFIG_FILE_NAME);
    if path.exists() {
        let existing = std::fs::read(&path)
            .with_context(|| format!("Failed to read the existing '{}'", path.display()))?;
        if !is_ours(&String::from_utf8_lossy(&existing), C::TOOL_MARKER) {
            anyhow::bail!(
                "'{}' belongs to another tool (it has no \"tool\": \"{}\"); move or rename it \
                 before saving",
                path.display(),
                C::TOOL_MARKER
            );
        }
    }
    Ok(PreparedSave { path, config })
}

/// A save whose checks passed and whose file is not written yet.
#[derive(Debug)]
pub struct PreparedSave<'a, C> {
    path: PathBuf,
    config: &'a C,
}

impl<C: ToolConfigFile> PreparedSave<'_, C> {
    /// Serializes the config (pretty, one trailing newline) and replaces
    /// `config.json` through a temporary file in the same folder.
    ///
    /// # Errors
    /// Fails when the config cannot be serialized or the file cannot be
    /// written; a failed write leaves an existing `config.json` as it was.
    pub fn write(self) -> anyhow::Result<()> {
        let mut document =
            serde_json::to_string_pretty(self.config).context("Failed to serialize the config")?;
        document.push('\n');
        write_via_temp(&self.path, |temp| {
            std::fs::write(temp, &document).context("Failed to write the config")
        })
        .with_context(|| format!("Failed to save '{}'", self.path.display()))
    }
}

/// Marks a secret as kept in the data folder's secrets file. Serialized as
/// `"local-db"`, the only value it accepts; the rejection never quotes what
/// was found, because a mistake here is usually a pasted secret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StoredSecret {
    #[default]
    LocalDb,
}

impl Serialize for StoredSecret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::LocalDb => serializer.serialize_str(STORED_IN_SECRETS_FILE),
        }
    }
}

impl<'de> Deserialize<'de> for StoredSecret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        if value == STORED_IN_SECRETS_FILE {
            Ok(Self::LocalDb)
        } else {
            Err(D::Error::custom(
                "auth.stored must be `local-db`; config.json never holds the secret itself",
            ))
        }
    }
}

/// The disk-write mode and where its files go (relative to the data folder
/// unless absolute).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DiskWriteSettings {
    pub mode: DiskWriteMode,
    pub received_msg_path: String,
    pub content_only: bool,
}

impl Default for DiskWriteSettings {
    fn default() -> Self {
        Self {
            mode: DiskWriteMode::Off,
            received_msg_path: "inbound".to_owned(),
            content_only: false,
        }
    }
}

impl DiskWriteSettings {
    /// The disk-write settings of a capture run, with the received-messages
    /// folder placed in the data folder `paths`.
    pub fn config(&self, paths: &DataPaths) -> DiskWriteConfig {
        DiskWriteConfig {
            mode: self.mode,
            inbound_dir: paths.inbound_dir(&self.received_msg_path),
            content_only: self.content_only,
        }
    }
}

/// Export settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub include_metadata: bool,
    pub condense_output: bool,
    pub use_local_time: bool,
    pub export_folder: String,
    pub skip_already_exported: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Txt,
            include_metadata: true,
            condense_output: false,
            use_local_time: false,
            export_folder: "exports".to_owned(),
            skip_already_exported: true,
        }
    }
}

/// A tool's own storage settings, seen through the three blocks every capture
/// tool has: the data folder, the disk-write settings, and the export
/// settings. Its `Default` is the tool's defaults.
pub trait StorageSettings: Clone + Default {
    /// The data folder, relative to the folder of the `config.json` unless
    /// absolute.
    fn base_data_folder(&self) -> &str;

    fn base_data_folder_mut(&mut self) -> &mut String;

    fn disk_write(&self) -> &DiskWriteSettings;

    fn disk_write_mut(&mut self) -> &mut DiskWriteSettings;

    fn export(&self) -> &ExportSettings;

    fn export_mut(&mut self) -> &mut ExportSettings;
}

#[cfg(test)]
mod tests;
