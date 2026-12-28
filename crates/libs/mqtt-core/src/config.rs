//! `config.json`: the settings of a connection profile. mqtt reads and saves it only in a
//! profile folder. The file never holds the password: that goes to the secrets file of the
//! profile's data folder, and the config only marks it as stored.

use crate::connection::{
    BrokerTarget, DEFAULT_HOST, DEFAULT_PORT, DEFAULT_TLS_PORT, Qos, TargetInput, TlsChoice,
    TopicFilter, auth_label, check_password_pairing,
};
use crate::session::{SessionConfig, ViewDelivery};
use crate::storage::archive::DEFAULT_DATA_FOLDER;
use anyhow::{Context, anyhow, bail};
use common_capture::filters::CaptureFilters;
use common_capture_store::config_file::{
    CONFIG_FILE_NAME, ConfigLoad, DiskWriteSettings, ExportSettings, SecretsInUse, StorageSettings,
    StoredSecret, ToolConfigFile, prepare_save, read_config,
};
use common_capture_store::export::DiskWriteConfig;
use common_capture_store::paths::DataPaths;
use common_capture_store::secret_store::SecretsStore;
use common_capture_store::workspace::Profile;
use common_utils::string_utils::SecretString;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use tracing::info;

/// The `tool` value that marks a `config.json` as mqtt's.
pub const TOOL_MARKER: &str = "mqtt";
/// The config schema version this build reads and writes.
pub const CONFIG_SCHEMA_VERSION: u32 = 1;

/// The topic filter a read subscribes to unless told otherwise: every topic.
const DEFAULT_READ_TOPIC: &str = "#";

/// A saved profile configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MqttConfig {
    /// Always [`TOOL_MARKER`]; a `config.json` without it belongs to another tool.
    pub tool: String,
    pub schema_version: u32,
    pub target: TargetConfig,
    #[serde(default)]
    pub read: ReadConfig,
    #[serde(default)]
    pub storage: StorageConfig,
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

/// The broker. It holds no client id and no keep-alive: the first is new for each run and the
/// second is fixed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TargetConfig {
    pub host: String,
    /// `None`: 1883, or 8883 with TLS.
    pub port: Option<u16>,
    pub tls: TlsConfig,
    pub auth: AuthConfig,
}

impl Default for TargetConfig {
    fn default() -> Self {
        Self {
            host: DEFAULT_HOST.to_owned(),
            port: None,
            tls: TlsConfig::default(),
            auth: AuthConfig::default(),
        }
    }
}

impl TargetConfig {
    /// The port a connection uses: the configured one, else 1883, or 8883 with TLS.
    pub fn effective_port(&self) -> u16 {
        match (self.port, &self.tls) {
            (Some(port), _) => port,
            (None, TlsConfig::Off) => DEFAULT_PORT,
            (None, TlsConfig::SystemRoots | TlsConfig::CaFile { .. }) => DEFAULT_TLS_PORT,
        }
    }
}

/// Who connects.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AuthConfig {
    pub username: Option<String>,
    /// `"local-db"` when the password is in the secrets file; `None` when there is no password.
    /// Never the password itself.
    pub stored: Option<StoredSecret>,
}

/// How the connection is protected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum TlsConfig {
    #[default]
    Off,
    SystemRoots,
    /// The system's roots plus the CA certificate in this PEM file. A relative path is relative
    /// to the profile folder.
    CaFile {
        path: String,
    },
}

impl TlsConfig {
    /// The TLS setting of a connection. A relative CA file path is placed in the folder of
    /// `profile`, and stays as it is without one.
    fn choice(&self, profile: Option<&Profile>) -> TlsChoice {
        match self {
            Self::Off => TlsChoice::Off,
            Self::SystemRoots => TlsChoice::SystemRoots,
            Self::CaFile { path } => TlsChoice::CaFile(match profile {
                Some(profile) => profile.dir().join(path),
                None => PathBuf::from(path),
            }),
        }
    }
}

/// What a read subscribes to. Every topic filter gets the one QoS.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReadConfig {
    /// At least one topic filter.
    pub topics: Vec<String>,
    /// 0, 1, or 2.
    pub qos: u8,
    pub filters: CaptureFilters,
}

impl Default for ReadConfig {
    fn default() -> Self {
        Self {
            topics: vec![DEFAULT_READ_TOPIC.to_owned()],
            qos: Qos::AtMostOnce.level(),
            filters: CaptureFilters::default(),
        }
    }
}

impl ReadConfig {
    /// The subscriptions of a read: each topic filter with the one QoS.
    ///
    /// # Errors
    /// Fails for a QoS that is not 0, 1, or 2, for an empty list, and for a topic filter that
    /// does not parse. The text names the field and its position, never a topic.
    fn subscriptions(&self) -> anyhow::Result<Vec<(TopicFilter, Qos)>> {
        let qos = Qos::try_from(self.qos).map_err(|issue| anyhow!("read.qos: {issue}"))?;
        if self.topics.is_empty() {
            bail!("read.topics: at least one topic filter is needed");
        }
        self.topics
            .iter()
            .enumerate()
            .map(|(index, topic)| {
                TopicFilter::parse(topic)
                    .map(|filter| (filter, qos))
                    .map_err(|issue| anyhow!("read.topics[{index}]: {issue}"))
            })
            .collect()
    }
}

/// Where a password given for this run came from.
#[derive(Clone, Copy, Debug)]
pub enum PasswordSource {
    Flag,
    Environment,
    /// Typed into a window's password field.
    Typed,
}

impl PasswordSource {
    /// "flag", "environment", or "typed", for log fields.
    fn label(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Environment => "environment",
            Self::Typed => "typed",
        }
    }
}

/// Secret values given for this run. `Debug` shows only where the password came from.
#[derive(Clone, Default)]
pub struct SensitiveValues {
    pub password: Option<(SecretString, PasswordSource)>,
}

impl SensitiveValues {
    /// The password given for this run. An empty one counts as none, as it does when a target
    /// is resolved.
    fn given_password(&self) -> Option<(&SecretString, PasswordSource)> {
        self.password
            .as_ref()
            .filter(|(password, _)| !password.expose().is_empty())
            .map(|(password, source)| (password, *source))
    }
}

impl fmt::Debug for SensitiveValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SensitiveValues")
            .field(
                "password",
                &self.password.as_ref().map(|(_, source)| source),
            )
            .finish()
    }
}

/// The name a password is stored under in the secrets file: `password:<host>:<port>:<user>`,
/// with the host trimmed and in ASCII lowercase and the port a connection uses. A `%` in the
/// host is written as `%25` and a `:` (an IPv6 address) as `%3A`, so the first two `:` after
/// `password:` always end the host and the port, and two brokers never share a name.
pub fn password_secret_name(target: &TargetConfig, username: &str) -> String {
    let host = secret_host(target).replace('%', "%25").replace(':', "%3A");
    secret_name(&host, target, username)
}

/// The name with the host as it is, which a password for a host with a `%` or a `:` can have in
/// an existing secrets file. Two brokers can share it: `fe80::1`, port 1883, user `2:ana` and
/// `fe80::1:1883`, port 2, user `ana` give one name.
fn unencoded_secret_name(target: &TargetConfig, username: &str) -> String {
    secret_name(&secret_host(target), target, username)
}

/// Whether the name of this broker's password is also the unencoded name of another broker, whose
/// host holds a `:`: the host has none, and a part of `username` between two `:` reads as the
/// other broker's port. The host `2001`, port 1883, user `:5:1884:ana` and the host
/// `2001:1883::5`, port 1884, user `ana` are such a pair.
fn names_unencoded_host(target: &TargetConfig, username: &str) -> bool {
    !target.host.contains(':')
        && username
            .rsplit(':')
            .skip(1)
            .any(|part| part.parse::<u16>().is_ok())
}

fn secret_name(host: &str, target: &TargetConfig, username: &str) -> String {
    format!("password:{host}:{}:{username}", target.effective_port())
}

fn secret_host(target: &TargetConfig) -> String {
    target.host.trim().to_ascii_lowercase()
}

/// The password stored in `secrets` for the broker of `target` and `username`, or `None`. It is
/// read under [`password_secret_name`], then, for a host with a `%` or a `:`, under the same name
/// with the host not encoded.
///
/// # Errors
/// Fails when the secrets file cannot be read.
pub fn find_password(
    secrets: &SecretsStore,
    target: &TargetConfig,
    username: &str,
) -> anyhow::Result<Option<SecretString>> {
    let name = password_secret_name(target, username);
    if let Some(password) = secrets.get(&name)? {
        return Ok(Some(password));
    }
    let unencoded = unencoded_secret_name(target, username);
    if unencoded == name {
        return Ok(None);
    }
    secrets.get(&unencoded)
}

impl MqttConfig {
    /// A config for `target` with every other setting at its default.
    pub fn new(target: TargetConfig) -> Self {
        Self {
            tool: TOOL_MARKER.to_owned(),
            schema_version: CONFIG_SCHEMA_VERSION,
            target,
            read: ReadConfig::default(),
            storage: StorageConfig::default(),
        }
    }

    /// The config a run without a profile starts from: every setting at its default.
    pub fn defaults() -> Self {
        Self::new(TargetConfig::default())
    }

    /// What resolves into this config's broker target. A password in `given` wins; without
    /// one, a password the config marks as stored is read from `secrets` under the name of this
    /// broker and user name. `client_id` is for this run only. A relative CA file path is placed
    /// in the folder of `profile`.
    ///
    /// Logs the "Resolved the broker target" line at `info`, with how the connection signs in,
    /// where the password came from ("flag", "environment", "typed", "stored", or "none"), and the
    /// TLS setting. The line holds no user name.
    ///
    /// # Errors
    /// Fails when the config marks a password as stored and it has no user name, when `secrets`
    /// holds no password for this broker and user name, and when the secrets file cannot be
    /// read. The text never holds a user name or a password.
    pub fn target_input(
        &self,
        profile: Option<&Profile>,
        given: &SensitiveValues,
        secrets: Option<&SecretsStore>,
        client_id: Option<String>,
    ) -> anyhow::Result<TargetInput> {
        let auth = &self.target.auth;
        let (password, password_from) = match (given.given_password(), auth.stored) {
            (Some((password, source)), _) => (Some(password.clone()), source.label()),
            (None, Some(StoredSecret::LocalDb)) => (Some(self.stored_password(secrets)?), "stored"),
            (None, None) => (None, "none"),
        };
        let tls = self.target.tls.choice(profile);
        info!(
            auth = auth_label(auth.username.is_some(), password.is_some()),
            password_from,
            tls = tls.label(),
            "Resolved the broker target"
        );

        Ok(TargetInput {
            host: Some(self.target.host.clone()),
            port: self.target.port,
            tls,
            username: auth.username.clone(),
            password,
            client_id,
        })
    }

    /// Whether [`target_input`](Self::target_input) reads the secrets file: the config marks a
    /// password as stored and `given` holds none.
    pub fn needs_stored_secret(&self, given: &SensitiveValues) -> bool {
        self.target.auth.stored.is_some() && given.given_password().is_none()
    }

    /// The session settings of a read of this config on `target`: each topic filter with the
    /// one QoS, the filters, and `view`.
    ///
    /// # Errors
    /// Fails for a QoS that is not 0, 1, or 2, for an empty topic list, and for a topic filter
    /// that does not parse.
    pub fn session_config(
        &self,
        target: BrokerTarget,
        view: ViewDelivery,
    ) -> anyhow::Result<SessionConfig> {
        Ok(SessionConfig {
            target,
            subscriptions: self.read.subscriptions()?,
            initial_filters: self.read.filters.clone(),
            view,
        })
    }

    /// The disk-write settings of a read of this config, with the folder of the received
    /// messages placed in the data folder `paths`.
    pub fn disk_write_config(&self, paths: &DataPaths) -> DiskWriteConfig {
        self.storage.disk_write.config(paths)
    }

    /// The name the password of this config is stored under: `None` unless the config marks a
    /// password as stored and has a user name.
    fn stored_password_name(&self) -> Option<String> {
        let auth = &self.target.auth;
        match (auth.stored, &auth.username) {
            (Some(StoredSecret::LocalDb), Some(username)) => {
                Some(password_secret_name(&self.target, username))
            }
            (Some(StoredSecret::LocalDb), None) | (None, _) => None,
        }
    }

    /// The password entry of this config that a save removes once the profile no longer uses it.
    /// It leaves out an entry that another profile can still read: one with a name that
    /// [`names_unencoded_host`] accepts, and every entry under an unencoded name.
    fn secrets_in_use(&self) -> SecretsInUse {
        let shared = match &self.target.auth.username {
            Some(username) => names_unencoded_host(&self.target, username),
            None => false,
        };
        SecretsInUse {
            data_folder: self.storage.base_data_folder.clone(),
            names: self
                .stored_password_name()
                .filter(|_| !shared)
                .into_iter()
                .collect(),
        }
    }

    /// The password the config marks as stored, read from `secrets`.
    fn stored_password(&self, secrets: Option<&SecretsStore>) -> anyhow::Result<SecretString> {
        let username = self.target.auth.username.as_deref();
        check_password_pairing(username, true).map_err(|issue| anyhow!(issue))?;
        let stored = match (secrets, username) {
            (Some(secrets), Some(username)) => find_password(secrets, &self.target, username)?,
            (None, _) | (_, None) => None,
        };
        stored.context(
            "The profile says a password is stored for this broker and user name, but the \
             secrets file has none; give it with --password or MQTT_PASSWORD",
        )
    }
}

impl ToolConfigFile for MqttConfig {
    const TOOL_MARKER: &'static str = TOOL_MARKER;
    const SCHEMA_VERSION: u32 = CONFIG_SCHEMA_VERSION;

    fn tool(&self) -> &str {
        &self.tool
    }

    fn schema_version(&self) -> u32 {
        self.schema_version
    }
}

/// Reads the `config.json` of `profile` and checks what serde cannot: the topic filters and the
/// QoS of a read. Logs "Loaded config.json" at `info` for a config it loaded.
///
/// # Errors
/// Fails when the file cannot be read, when it is marked as mqtt's but is not a valid config or
/// has another schema version, and when a topic filter or the QoS breaks its rule. The text
/// names the field. It shows no text value and no unknown name from the file; a number or a
/// boolean can show.
pub async fn load_config(profile: &Profile) -> anyhow::Result<ConfigLoad<MqttConfig>> {
    let loaded = read_config::<MqttConfig>(profile.dir()).await?;
    match &loaded {
        ConfigLoad::Missing | ConfigLoad::Foreign => {}
        ConfigLoad::Loaded(config) => {
            let path = config_path(profile);
            config.read.subscriptions().with_context(|| {
                format!(
                    "'{}' is an mqtt config, but it is not valid",
                    path.display()
                )
            })?;
            info!(path = %path.display(), "Loaded config.json");
        }
    }
    Ok(loaded)
}

/// Saves `config` as the `config.json` of `profile`, whose folder exists, and its password to
/// `secrets`.
///
/// The password in `given` is stored only when the config marks a password as stored. It is
/// written first, so the config never marks a password that is not there. Once the config is
/// written, the password that only the replaced `config.json` used is removed from `secrets`,
/// unless that config had another data folder. Every other password stays: another profile can use
/// it. A password under a name with an unencoded `%` or `:` in the host is never removed. Logs
/// "Saved config.json" at `info`.
///
/// # Errors
/// Fails without writing anything when `config` is not marked as mqtt's, when the `config.json`
/// in the folder belongs to another tool, when a password is given or marked as stored and the
/// config has no user name, when a password is marked as stored and none is given or stored for
/// this broker and user name, and when the CA file path is empty. Also fails when a write
/// fails; `secrets` is then as it was, or the error says that the new password can still be in it.
pub fn save_config(
    profile: &Profile,
    config: &MqttConfig,
    secrets: &SecretsStore,
    given: &SensitiveValues,
) -> anyhow::Result<()> {
    let prepared = prepare_save(profile.dir(), config)?;
    let auth = &config.target.auth;
    let given = given.given_password();
    check_password_pairing(
        auth.username.as_deref(),
        auth.stored.is_some() || given.is_some(),
    )
    .map_err(|issue| anyhow!(issue))?;
    let stored_name = config.stored_password_name();
    if let (Some(_), Some(username)) = (auth.stored, &auth.username)
        && given.is_none()
        && find_password(secrets, &config.target, username)?.is_none()
    {
        bail!(
            "There is no password to save: none was given and none is stored for this broker and \
             user name"
        );
    }
    match &config.target.tls {
        TlsConfig::Off | TlsConfig::SystemRoots => {}
        TlsConfig::CaFile { path } => {
            if path.trim().is_empty() {
                bail!("target.tls: the CA file path is empty");
            }
        }
    }

    prepared.write_with_secret(
        secrets,
        stored_name
            .as_deref()
            .zip(given.map(|(password, _)| password)),
        MqttConfig::secrets_in_use,
    )?;
    info!(
        path = %config_path(profile).display(),
        auth = auth_label(auth.username.is_some(), auth.stored.is_some()),
        "Saved config.json"
    );
    Ok(())
}

fn config_path(profile: &Profile) -> PathBuf {
    Path::new(profile.dir()).join(CONFIG_FILE_NAME)
}

#[cfg(test)]
mod tests;
