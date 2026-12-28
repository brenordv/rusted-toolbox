//! `config.json`: a tool run's settings saved in the working directory and
//! recalled on the next run. The file never holds a secret: connection
//! strings and client secrets go to the data folder's secrets file, and the
//! config only says where to find them.

use crate::DEFAULT_DATA_FOLDER;
use crate::secret_names::{CONNECTION_STRING_SECRET, client_secret_name};
use anyhow::Context;
use common_azure::auth::{AuthMethod, CredentialKind};
use common_capture::filters::CaptureFilters;
use common_capture_store::config_file::{
    CONFIG_FILE_NAME, ConfigLoad, DiskWriteSettings, ExportSettings, SecretsInUse, StorageSettings,
    StoredSecret, ToolConfigFile, prepare_save, read_config,
};
use common_capture_store::export::DiskWriteConfig;
use common_capture_store::paths::DataPaths;
use common_capture_store::secret_store::SecretsStore;
use common_utils::string_utils::SecretString;
use eh_core::connection::{DEFAULT_CONSUMER_GROUP, EventHubTarget, target_names};
use eh_core::engine::EngineConfig;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;
use tracing::info;

/// The `tool` value that marks a `config.json` as this tool's.
pub const TOOL_MARKER: &str = "eh";
/// The config schema version this build reads and writes.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// A saved run configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolConfig {
    /// Always [`TOOL_MARKER`]; a `config.json` without it belongs to another
    /// tool.
    pub tool: String,
    pub schema_version: u32,
    pub target: TargetConfig,
    #[serde(default)]
    pub capture: CaptureConfig,
    #[serde(default)]
    pub storage: StorageConfig,
}

/// The event hub to read and how to authenticate to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub event_hub: Option<String>,
    #[serde(default = "default_consumer_group")]
    pub consumer_group: String,
    pub auth: AuthMethodConfig,
}

/// How to authenticate. No variant can hold a secret value, so no config can
/// leak one through serialization.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "kebab-case", deny_unknown_fields)]
pub enum AuthMethodConfig {
    /// The connection string is in the secrets file.
    ConnectionString {
        stored: StoredSecret,
    },
    Credential {
        credential: CredentialKindConfig,
    },
    /// The connection string is fetched from Key Vault on every run; only the
    /// reference is saved.
    KeyVaultConnectionString {
        vault_url: String,
        secret_name: String,
        credential: CredentialKindConfig,
    },
}

/// The Entra ID credential to use. A client secret, when needed, is in the
/// secrets file under the client id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum CredentialKindConfig {
    DeveloperTools,
    ManagedIdentity,
    ClientSecret {
        tenant_id: String,
        client_id: String,
    },
}

/// Capture settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CaptureConfig {
    /// Partitions to read; `None` reads all of them.
    pub partitions: Option<Vec<String>>,
    pub ignore_checkpoint: bool,
    /// Receiver prefetch credits; `None` keeps the SDK default.
    pub prefetch: Option<u32>,
    pub feedback_interval_secs: u64,
    pub filters: CaptureFilters,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            partitions: None,
            ignore_checkpoint: false,
            prefetch: None,
            feedback_interval_secs: 1,
            filters: CaptureFilters::default(),
        }
    }
}

/// Where data lives and how it is written out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StorageConfig {
    pub base_data_folder: String,
    pub disk_write: DiskWriteSettings,
    pub export: ExportSettings,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            base_data_folder: DEFAULT_DATA_FOLDER.to_owned(),
            disk_write: DiskWriteSettings::default(),
            export: ExportSettings::default(),
        }
    }
}

impl StorageSettings for StorageConfig {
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

impl ToolConfigFile for ToolConfig {
    const TOOL_MARKER: &'static str = TOOL_MARKER;
    const SCHEMA_VERSION: u32 = CONFIG_SCHEMA_VERSION;

    fn tool(&self) -> &str {
        &self.tool
    }

    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

fn default_consumer_group() -> String {
    DEFAULT_CONSUMER_GROUP.to_owned()
}

impl ToolConfig {
    /// A config for `target` with every other setting at its default.
    pub fn new(target: TargetConfig) -> Self {
        Self {
            tool: TOOL_MARKER.to_owned(),
            schema_version: CONFIG_SCHEMA_VERSION,
            target,
            capture: CaptureConfig::default(),
            storage: StorageConfig::default(),
        }
    }

    /// The client id whose secret the config needs, from the event hub
    /// credential or the Key Vault credential.
    pub fn client_secret_id(&self) -> Option<&str> {
        let kind = match &self.target.auth {
            AuthMethodConfig::ConnectionString { .. } => return None,
            AuthMethodConfig::Credential { credential }
            | AuthMethodConfig::KeyVaultConnectionString { credential, .. } => credential,
        };
        match kind {
            CredentialKindConfig::ClientSecret { client_id, .. } => Some(client_id),
            CredentialKindConfig::DeveloperTools | CredentialKindConfig::ManagedIdentity => None,
        }
    }

    /// The client id whose secret this config needs but `target` lacks:
    /// the config uses a client-secret credential and the target was
    /// resolved without its secret. `None` when nothing is missing.
    pub fn missing_client_secret(&self, target: &EventHubTarget) -> Option<&str> {
        match (self.client_secret_id(), &target.client_secret) {
            (Some(client_id), None) => Some(client_id),
            (Some(_), Some(_)) | (None, _) => None,
        }
    }

    /// The disk-write settings for a capture run of this config, with the
    /// received-messages folder placed in the data folder `paths`.
    pub fn disk_write_config(&self, paths: &DataPaths) -> DiskWriteConfig {
        self.storage.disk_write.config(paths)
    }

    /// The engine settings for a capture run of this config against `target`.
    pub fn engine_config(&self, target: EventHubTarget) -> EngineConfig {
        let capture = &self.capture;
        EngineConfig {
            target,
            partitions: capture.partitions.clone(),
            initial_filters: capture.filters.clone(),
            ignore_checkpoint: capture.ignore_checkpoint,
            prefetch: capture.prefetch,
            feedback_interval: Duration::from_secs(capture.feedback_interval_secs),
        }
    }

    /// The secrets this config reads from the secrets file of its data folder.
    fn secrets_in_use(&self) -> SecretsInUse {
        let mut names = BTreeSet::new();
        match self.target.auth {
            AuthMethodConfig::ConnectionString { .. } => {
                names.insert(CONNECTION_STRING_SECRET.to_owned());
            }
            AuthMethodConfig::Credential { .. }
            | AuthMethodConfig::KeyVaultConnectionString { .. } => {}
        }
        if let Some(client_id) = self.client_secret_id() {
            names.insert(client_secret_name(client_id));
        }
        SecretsInUse {
            data_folder: self.storage.base_data_folder.clone(),
            names,
        }
    }
}

impl From<&CredentialKindConfig> for CredentialKind {
    fn from(kind: &CredentialKindConfig) -> Self {
        match kind {
            CredentialKindConfig::DeveloperTools => Self::DeveloperTools,
            CredentialKindConfig::ManagedIdentity => Self::ManagedIdentity,
            CredentialKindConfig::ClientSecret {
                tenant_id,
                client_id,
            } => Self::ClientSecret {
                tenant_id: tenant_id.clone(),
                client_id: client_id.clone(),
            },
        }
    }
}

/// Secret values entered for this run, to be kept in the secrets file.
#[derive(Clone, Debug, Default)]
pub struct SensitiveValues {
    pub connection_string: Option<SecretString>,
    pub client_secret: Option<SecretString>,
}

/// Reads `config.json` from `dir`, logging what it found. A `config.json`
/// that is not this tool's (no `"tool": "eh"`, or not a JSON object at all)
/// is [`ConfigLoad::Foreign`]; it is ignored.
///
/// # Errors
/// Fails when the file cannot be read, or when it is marked as this tool's
/// but does not match the config schema.
pub async fn load_config(dir: &Path) -> anyhow::Result<ConfigLoad<ToolConfig>> {
    let loaded = read_config::<ToolConfig>(dir).await?;
    let path = dir.join(CONFIG_FILE_NAME);
    match &loaded {
        ConfigLoad::Missing => {}
        ConfigLoad::Foreign => {
            info!(path = %path.display(), "Ignoring a config.json that is not an eh config");
        }
        ConfigLoad::Loaded(config) => info!(
            path = %path.display(),
            namespace = config.target.namespace.as_deref().unwrap_or(""),
            event_hub = config.target.event_hub.as_deref().unwrap_or(""),
            auth = auth_method_name(&config.target.auth),
            "Loaded config.json"
        ),
    }
    Ok(loaded)
}

fn auth_method_name(auth: &AuthMethodConfig) -> &'static str {
    match auth {
        AuthMethodConfig::ConnectionString { .. } => "connection-string",
        AuthMethodConfig::Credential { .. } => "credential",
        AuthMethodConfig::KeyVaultConnectionString { .. } => "key-vault-connection-string",
    }
}

/// Saves `config` as `dir/config.json` and its secret to `secrets`, the secrets file of its data
/// folder.
///
/// The secret is written first, so the config never points at a missing one. Once the config is
/// written, a secret that only the replaced `config.json` used is removed, unless that one had
/// another data folder. Every other secret in the file stays: another config can use it.
///
/// # Errors
/// Fails without writing anything when `config` is not marked as this tool's,
/// when an existing `config.json` belongs to another tool or cannot be
/// parsed, when a Key Vault config comes with a connection string (the
/// fetched value must never reach disk), when connection-string auth has no
/// connection string given or stored, or when a client secret is given but no
/// client-secret credential uses it. Also fails when writing fails; the secrets file is then as
/// it was, or the error says that the new secret can still be in it.
pub fn save_config(
    dir: &Path,
    config: &ToolConfig,
    secrets: &SecretsStore,
    sensitive: &SensitiveValues,
) -> anyhow::Result<()> {
    let prepared = prepare_save(dir, config)?;
    check_auth_savable(config, secrets, sensitive)?;

    let (name, value) = match &config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => (
            Some(CONNECTION_STRING_SECRET.to_owned()),
            &sensitive.connection_string,
        ),
        AuthMethodConfig::Credential { .. } | AuthMethodConfig::KeyVaultConnectionString { .. } => {
            (
                config.client_secret_id().map(client_secret_name),
                &sensitive.client_secret,
            )
        }
    };
    prepared.write_with_secret(
        secrets,
        name.as_deref().zip(value.as_ref()),
        ToolConfig::secrets_in_use,
    )?;
    info!(
        path = %dir.join(CONFIG_FILE_NAME).display(),
        auth = auth_method_name(&config.target.auth),
        "Saved config.json"
    );
    Ok(())
}

/// The auth rules of a save: what `sensitive` and `secrets` must hold for `config`'s auth.
fn check_auth_savable(
    config: &ToolConfig,
    secrets: &SecretsStore,
    sensitive: &SensitiveValues,
) -> anyhow::Result<()> {
    match &config.target.auth {
        AuthMethodConfig::KeyVaultConnectionString { .. }
            if sensitive.connection_string.is_some() =>
        {
            anyhow::bail!(
                "A Key Vault config keeps only the vault reference; the connection string it \
                 fetches is never saved"
            )
        }
        AuthMethodConfig::ConnectionString { .. }
            if sensitive.connection_string.is_none()
                && secrets.get(CONNECTION_STRING_SECRET)?.is_none() =>
        {
            anyhow::bail!(
                "There is no connection string to save: none was given and none is stored"
            )
        }
        AuthMethodConfig::ConnectionString { .. }
        | AuthMethodConfig::Credential { .. }
        | AuthMethodConfig::KeyVaultConnectionString { .. } => {}
    }
    if sensitive.client_secret.is_some() && config.client_secret_id().is_none() {
        anyhow::bail!("A client secret was given, but the config uses no client-secret credential");
    }
    Ok(())
}

/// Rebuilds the event hub target `config` describes, with its secrets read
/// from `secrets`.
///
/// # Errors
/// Fails when the config uses a stored connection string and the secrets
/// file does not hold one, or when the secrets file cannot be read.
pub fn resolve_target(
    config: &ToolConfig,
    secrets: &SecretsStore,
) -> anyhow::Result<EventHubTarget> {
    resolve_target_with(config, SensitiveValues::default(), Some(secrets))
}

/// Whether resolving `config` needs the secrets file: it uses a connection
/// string or a client secret that `given` does not hold.
pub fn needs_stored_secret(config: &ToolConfig, given: &SensitiveValues) -> bool {
    let connection_string = match config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => given.connection_string.is_none(),
        AuthMethodConfig::Credential { .. } | AuthMethodConfig::KeyVaultConnectionString { .. } => {
            false
        }
    };
    let client_secret = config.client_secret_id().is_some() && given.client_secret.is_none();

    connection_string || client_secret
}

/// Rebuilds the event hub target `config` describes. A secret in `given`
/// wins; a secret the config uses that `given` lacks is read from `secrets`.
///
/// # Errors
/// Fails when the config uses a connection string that is neither given nor
/// stored, or when the secrets file cannot be read.
pub fn resolve_target_with(
    config: &ToolConfig,
    given: SensitiveValues,
    secrets: Option<&SecretsStore>,
) -> anyhow::Result<EventHubTarget> {
    let target = build_target(config, given, secrets)?;
    info!(
        auth = auth_method_name(&config.target.auth),
        client_secret_present = target.client_secret.is_some(),
        "Resolved the target"
    );
    Ok(target)
}

/// `config` with the namespace and event hub that the connection string in `given` names
/// filling the ones `config` leaves out. It stays borrowed, unchanged, unless the config uses a
/// connection string, `given` holds one, and a name is missing; a name the config has is kept.
/// No secrets file is read and nothing is logged.
///
/// # Errors
/// Fails when the given connection string cannot be parsed, names another namespace than the
/// config's, or names no event hub while the config has none. The error never contains the
/// connection string.
pub fn with_typed_names<'a>(
    config: &'a ToolConfig,
    given: &SensitiveValues,
) -> anyhow::Result<Cow<'a, ToolConfig>> {
    let string_given = match config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => given.connection_string.is_some(),
        AuthMethodConfig::Credential { .. } | AuthMethodConfig::KeyVaultConnectionString { .. } => {
            false
        }
    };
    let names_missing = config.target.namespace.is_none() || config.target.event_hub.is_none();
    if !string_given || !names_missing {
        return Ok(Cow::Borrowed(config));
    }

    let target = build_target(config, given.clone(), None)?;
    // Only a Key Vault target has no names before its fetch, and the config uses a connection
    // string here.
    let Some(names) = target_names(&target) else {
        return Ok(Cow::Borrowed(config));
    };
    let (namespace, event_hub) = names?;
    let mut named = config.clone();
    named.target.namespace.get_or_insert(namespace);
    named.target.event_hub.get_or_insert(event_hub);
    Ok(Cow::Owned(named))
}

/// `given` with each secret `config` uses that `given` lacks read from `secrets`: the
/// connection string under connection-string auth, the client secret under a client-secret
/// credential. A secret `given` holds is kept as it is.
///
/// # Errors
/// Fails when a secret the config uses is neither in `given` nor in `secrets` (the error names
/// only its kind, never a value), or when the secrets file cannot be read.
pub fn with_stored_secrets(
    config: &ToolConfig,
    given: SensitiveValues,
    secrets: &SecretsStore,
) -> anyhow::Result<SensitiveValues> {
    let connection_string = match config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => Some(
            given_or_stored(
                given.connection_string,
                Some(secrets),
                CONNECTION_STRING_SECRET,
            )?
            .context("The connection string is not in the secrets file")?,
        ),
        AuthMethodConfig::Credential { .. } | AuthMethodConfig::KeyVaultConnectionString { .. } => {
            given.connection_string
        }
    };
    let client_secret = match config.client_secret_id() {
        Some(client_id) => Some(
            given_or_stored(
                given.client_secret,
                Some(secrets),
                &client_secret_name(client_id),
            )?
            .context("The client secret for this client id is not in the secrets file")?,
        ),
        None => given.client_secret,
    };
    Ok(SensitiveValues {
        connection_string,
        client_secret,
    })
}

/// The event hub target `config` describes, with a secret in `given` winning over the one in
/// `secrets`. Logs nothing.
fn build_target(
    config: &ToolConfig,
    given: SensitiveValues,
    secrets: Option<&SecretsStore>,
) -> anyhow::Result<EventHubTarget> {
    let auth = match &config.target.auth {
        AuthMethodConfig::ConnectionString { .. } => AuthMethod::ConnectionString {
            connection_string: given_or_stored(
                given.connection_string,
                secrets,
                CONNECTION_STRING_SECRET,
            )?
            .context(
                "config.json expects the connection string in the data folder's secrets file, \
                 but it is not there; save the config again with the connection string",
            )?,
        },
        AuthMethodConfig::Credential { credential } => AuthMethod::Credential {
            kind: credential.into(),
        },
        AuthMethodConfig::KeyVaultConnectionString {
            vault_url,
            secret_name,
            credential,
        } => AuthMethod::KeyVaultConnectionString {
            vault_url: vault_url.clone(),
            secret_name: secret_name.clone(),
            credential: credential.into(),
        },
    };
    let client_secret = match config.client_secret_id() {
        Some(client_id) => {
            given_or_stored(given.client_secret, secrets, &client_secret_name(client_id))?
        }
        None => None,
    };

    Ok(EventHubTarget {
        auth,
        client_secret,
        fully_qualified_namespace: config.target.namespace.clone(),
        event_hub_name: config.target.event_hub.clone(),
        consumer_group: config.target.consumer_group.clone(),
    })
}

/// `given` when it holds the secret, else the one stored under `name`.
fn given_or_stored(
    given: Option<SecretString>,
    secrets: Option<&SecretsStore>,
    name: &str,
) -> anyhow::Result<Option<SecretString>> {
    match given {
        Some(secret) => Ok(Some(secret)),
        None => stored(secrets, name),
    }
}

/// The secret stored under `name`, or `None` when there is no secrets file.
fn stored(secrets: Option<&SecretsStore>, name: &str) -> anyhow::Result<Option<SecretString>> {
    match secrets {
        Some(secrets) => secrets.get(name),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
