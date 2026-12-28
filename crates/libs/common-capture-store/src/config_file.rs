//! `config.json`: a tool run's saved settings. Each tool has its own config
//! type; this module reads and saves the file for any of them. The file never
//! holds a secret: secret values go to the data folder's secrets file, and the
//! config only says where to find them.

use crate::export::{DiskWriteConfig, DiskWriteMode, ExportFormat};
use crate::paths::DataPaths;
use crate::secret_store::SecretsStore;
use anyhow::Context;
use common_file_utils::atomic_write::write_via_temp;
use common_utils::string_utils::SecretString;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tracing::warn;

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
    Ok(match parse_ours(&path, &bytes)? {
        Some(config) => ConfigLoad::Loaded(Box::new(config)),
        None => ConfigLoad::Foreign,
    })
}

/// The config in `bytes`, the content of the file `path`, or `None` when it is
/// not a JSON object whose `"tool"` is the marker of `C`. Text that is not JSON
/// at all (another tool's JSONC, a truncated or UTF-16 file) cannot be the
/// tool's config. A leading UTF-8 BOM is ignored.
///
/// The schema version is compared before the fields: a config of another
/// version can have fields this build does not know.
fn parse_ours<C: ToolConfigFile>(path: &Path, bytes: &[u8]) -> anyhow::Result<Option<C>> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{FEFF}');
    let Ok(document) = serde_json::from_str::<Value>(text) else {
        return Ok(None);
    };
    if document.get("tool").and_then(Value::as_str) != Some(C::TOOL_MARKER) {
        return Ok(None);
    }
    if let Some(version) = document.get("schema_version").and_then(Value::as_u64)
        && version != u64::from(C::SCHEMA_VERSION)
    {
        anyhow::bail!(
            "'{}' has config schema version {version}; this build reads version {}",
            path.display(),
            C::SCHEMA_VERSION
        );
    }

    let config = serde_json::from_str(text).map_err(|error| {
        anyhow::anyhow!(
            "'{}' is an {} config, but it is not valid: {}",
            path.display(),
            C::TOOL_MARKER,
            redact_quoted(&redact_unknown_name(&error.to_string()))
        )
    })?;
    Ok(Some(config))
}

/// Replaces every double-quoted run in a serde message with `"<redacted>"`.
/// serde quotes the offending string value in type errors, and in a config a
/// misplaced string is most often a pasted secret. serde writes a quote inside
/// the value as `\"`, so a backslash and the character after it belong to the
/// value. A run without a closing quote reaches to the end of the message.
fn redact_quoted(message: &str) -> String {
    let mut redacted = String::with_capacity(message.len());
    let mut in_quotes = false;
    let mut characters = message.chars();
    while let Some(character) = characters.next() {
        match (character, in_quotes) {
            ('"', false) => {
                redacted.push_str("\"<redacted>");
                in_quotes = true;
            }
            ('"', true) => {
                redacted.push('"');
                in_quotes = false;
            }
            ('\\', true) => {
                characters.next();
            }
            (_, true) => {}
            (other, false) => redacted.push(other),
        }
    }
    redacted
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

/// Makes the checks a save needs before anything is written: `config` carries
/// [`ToolConfigFile::TOOL_MARKER`] and [`ToolConfigFile::SCHEMA_VERSION`], and
/// a `config.json` already in `dir` is this tool's. Nothing is written until
/// [`PreparedSave::write`] or [`PreparedSave::write_with_secret`].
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
    let mut replaced = Replaced::Nothing;
    if path.exists() {
        let existing = std::fs::read(&path)
            .with_context(|| format!("Failed to read the existing '{}'", path.display()))?;
        replaced = match parse_ours(&path, &existing) {
            Ok(Some(config)) => Replaced::Config(Box::new(config)),
            Ok(None) => anyhow::bail!(
                "'{}' belongs to another tool (it has no \"tool\": \"{}\"); move or rename it \
                 before saving",
                path.display(),
                C::TOOL_MARKER
            ),
            Err(_) => Replaced::Unreadable,
        };
    }
    Ok(PreparedSave {
        path,
        config,
        replaced,
    })
}

/// The `config.json` a save replaces.
#[derive(Debug)]
enum Replaced<C> {
    /// The folder has none.
    Nothing,
    Config(Box<C>),
    /// It is this tool's, but it does not parse or has another schema version.
    Unreadable,
}

/// What a config uses of the secrets file in its data folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretsInUse {
    /// The data folder as the config spells it.
    pub data_folder: String,
    /// The names of the secrets a save removes once the config that replaces
    /// this one does not use them.
    pub names: BTreeSet<String>,
}

/// A save whose checks passed and whose file is not written yet.
#[derive(Debug)]
pub struct PreparedSave<'a, C> {
    path: PathBuf,
    config: &'a C,
    replaced: Replaced<C>,
}

impl<C: ToolConfigFile> PreparedSave<'_, C> {
    /// Stores `new_secret` (its name and value) in `secrets`, writes the
    /// config, then removes the secrets that only the replaced config used.
    /// `secrets` is the secrets file of the config's data folder, and
    /// `in_use` says what a config uses of it.
    ///
    /// Several configs can keep their secrets in one data folder, so a secret
    /// is removed only when the replaced config names it and has the same data
    /// folder. A replaced config that cannot be read removes nothing, and
    /// neither that nor a failed removal fails the save: both are logged at
    /// `warn` with the path of the config.
    ///
    /// # Errors
    /// Fails when the secrets file cannot be read or written, and when the
    /// config cannot be written. The secrets file is then as it was: a value
    /// that `new_secret` replaced is back, and a new one is gone. When that
    /// fails too, the error says so. No error holds the name or the value of a
    /// secret.
    pub fn write_with_secret(
        self,
        secrets: &SecretsStore,
        new_secret: Option<(&str, &SecretString)>,
        in_use: impl Fn(&C) -> SecretsInUse,
    ) -> anyhow::Result<()> {
        let earlier = match new_secret {
            Some((name, value)) => {
                let earlier = secrets.get(name)?;
                secrets.put(name, value)?;
                Some((name, earlier))
            }
            None => None,
        };
        if let Err(error) = self.write_file() {
            let Some((name, earlier)) = earlier else {
                return Err(error);
            };
            let put_back = match earlier {
                Some(value) => secrets.put(name, &value),
                None => secrets.remove(name),
            };
            return Err(match put_back {
                Ok(()) => error,
                Err(put_back) => error.context(format!(
                    "'{}' was not saved, and the new secret can still be in the secrets file \
                     ({put_back:#})",
                    self.path.display()
                )),
            });
        }

        for name in self.unused_names(&in_use) {
            // Best-effort: the config is saved, and an entry it does not name does no harm.
            if let Err(error) = secrets.remove(&name) {
                warn!(
                    path = %self.path.display(),
                    error = %format!("{error:#}"),
                    "Saved config.json, but an old secret it no longer uses can remain in the \
                     secrets file"
                );
            }
        }
        Ok(())
    }

    /// The secrets that the replaced config used and this one does not.
    fn unused_names(&self, in_use: &impl Fn(&C) -> SecretsInUse) -> BTreeSet<String> {
        let replaced = match &self.replaced {
            Replaced::Nothing => return BTreeSet::new(),
            Replaced::Config(replaced) => in_use(replaced),
            Replaced::Unreadable => {
                warn!(
                    path = %self.path.display(),
                    "The replaced config.json could not be read, so no stored secret was removed"
                );
                return BTreeSet::new();
            }
        };
        let current = in_use(self.config);
        if replaced.data_folder != current.data_folder {
            return BTreeSet::new();
        }
        &replaced.names - &current.names
    }

    /// Serializes the config (pretty, one trailing newline) and replaces
    /// `config.json` through a temporary file in the same folder.
    ///
    /// # Errors
    /// Fails when the config cannot be serialized or the file cannot be
    /// written; a failed write leaves an existing `config.json` as it was.
    pub fn write(self) -> anyhow::Result<()> {
        self.write_file()
    }

    fn write_file(&self) -> anyhow::Result<()> {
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
