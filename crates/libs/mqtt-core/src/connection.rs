//! The broker target: every value a connection needs, checked before rumqttc sees it.

use anyhow::{Context, anyhow, bail};
use common_utils::string_utils::SecretString;
use common_utils_ext::new_guid::new_guid;
use rumqttc::mqttbytes::{valid_filter, valid_topic};
use rumqttc::{MqttOptions, TlsConfiguration, Transport};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncReadExt;

#[cfg(test)]
mod tests;

/// The largest payload a publication may carry.
pub const MAX_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;
/// The longest topic MQTT allows.
pub const MAX_TOPIC_BYTES: usize = 65_535;
/// rumqttc's outgoing limit, which it checks on the whole PUBLISH packet: payload, topic, and up
/// to 9 bytes of fixed header, topic length, and packet id. Sized so that every publication a
/// publish plan accepts fits.
pub const MAX_OUTGOING_PACKET_BYTES: usize = MAX_PAYLOAD_BYTES + MAX_TOPIC_BYTES + 9;
/// The largest incoming packet, checked by rumqttc on the remaining length, topic included. Equal
/// to the outgoing limit, so anything this crate can publish, it can read.
pub const MAX_INCOMING_PACKET_BYTES: usize = MAX_OUTGOING_PACKET_BYTES;
pub const DEFAULT_HOST: &str = "localhost";
pub const DEFAULT_PORT: u16 = 1883;
pub const DEFAULT_TLS_PORT: u16 = 8883;
/// The keep-alive of every connection. Fixed in code: no flag, no config field.
pub const KEEP_ALIVE: Duration = Duration::from_secs(30);
/// The longest CA file read, so a wrong path to a large file fails fast.
pub const MAX_CA_FILE_BYTES: u64 = 1024 * 1024;

/// The longest string MQTT can carry: its length prefix is 16 bits.
const MAX_MQTT_STRING_BYTES: usize = 65_535;
const PEM_CERTIFICATE_HEADER: &str = "-----BEGIN CERTIFICATE-----";

/// How the connection is protected.
#[derive(Clone, PartialEq, Eq)]
pub enum TlsMode {
    Off,
    /// Server-authenticated TLS against the system's trusted roots.
    SystemRoots,
    /// The system's roots plus one extra CA, read from a PEM file at resolve time. The system
    /// roots stay trusted: this is "also trust", never pinning.
    CustomCa {
        path: PathBuf,
        pem: Vec<u8>,
    },
}

impl TlsMode {
    /// "off", "system roots", or "custom CA", for log fields and headers.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::SystemRoots => "system roots",
            Self::CustomCa { .. } => "custom CA",
        }
    }

    pub fn is_on(&self) -> bool {
        match self {
            Self::Off => false,
            Self::SystemRoots | Self::CustomCa { .. } => true,
        }
    }
}

impl fmt::Debug for TlsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::SystemRoots => f.write_str("SystemRoots"),
            Self::CustomCa { path, pem } => f
                .debug_struct("CustomCa")
                .field("path", path)
                .field("pem_bytes", &pem.len())
                .finish(),
        }
    }
}

/// The TLS setting a front end collects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TlsChoice {
    #[default]
    Off,
    SystemRoots,
    /// The system's roots plus the CA certificate in this PEM file.
    CaFile(PathBuf),
}

impl TlsChoice {
    /// The label of the [`TlsMode`] this choice resolves to: "off", "system roots", or
    /// "custom CA".
    pub fn label(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::SystemRoots => "system roots",
            Self::CaFile(_) => "custom CA",
        }
    }
}

/// A user name with an optional password. `Debug` shows that a user name is set and whether a
/// password is, never either value: a user name can be a token.
#[derive(Clone)]
pub struct Credentials {
    username: String,
    password: Option<SecretString>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &"<set>")
            .field("password", &set_or_none(self.password.is_some()))
            .finish()
    }
}

/// The client id of one target, the same for each of its connections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientId(String);

impl ClientId {
    /// `mqtt` plus 16 lowercase hex characters: 20 bytes of `0-9a-z`, inside the 1 to 23 bytes
    /// every server must accept.
    fn generate() -> Self {
        let hex: String = new_guid()
            .chars()
            .filter(|character| *character != '-')
            .take(16)
            .collect();
        Self(format!("mqtt{hex}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Everything needed to connect, each value checked.
#[derive(Clone)]
pub struct BrokerTarget {
    host: String,
    port: u16,
    tls: TlsMode,
    credentials: Option<Credentials>,
    client_id: ClientId,
    client_id_typed: bool,
}

impl fmt::Debug for BrokerTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrokerTarget")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("auth", &self.auth_label())
            .field("client_id", &self.client_id_source())
            .finish()
    }
}

/// What a front end collects before resolving; every field optional where a default exists.
#[derive(Clone, Default)]
pub struct TargetInput {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub tls: TlsChoice,
    pub username: Option<String>,
    pub password: Option<SecretString>,
    /// For this run only; never saved. `None` gives a fresh generated id.
    pub client_id: Option<String>,
}

impl fmt::Debug for TargetInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TargetInput")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("username", &set_or_none(self.username.is_some()))
            .field("password", &set_or_none(self.password.is_some()))
            .field("client_id", &set_or_none(self.client_id.is_some()))
            .finish()
    }
}

fn set_or_none(set: bool) -> &'static str {
    if set { "<set>" } else { "<none>" }
}

impl BrokerTarget {
    /// Applies the defaults, checks every value, and reads the CA file on a blocking thread.
    ///
    /// # Errors
    /// Fails on the first value that breaks its rule. The text names the field and never quotes
    /// a password or a user name.
    pub async fn resolve(input: TargetInput) -> anyhow::Result<Self> {
        let host = match input.host {
            Some(host) => host.trim().to_owned(),
            None => DEFAULT_HOST.to_owned(),
        };
        check_host(&host).map_err(|issue| anyhow!(issue))?;

        let tls_on = input.tls != TlsChoice::Off;
        let default_port = if tls_on {
            DEFAULT_TLS_PORT
        } else {
            DEFAULT_PORT
        };
        let port = input.port.unwrap_or(default_port);
        check_port(port).map_err(|issue| anyhow!(issue))?;

        if let Some(username) = &input.username {
            check_username(username).map_err(|issue| anyhow!(issue))?;
        }
        let password = input
            .password
            .filter(|password| !password.expose().is_empty());
        check_password_pairing(input.username.as_deref(), password.is_some())
            .map_err(|issue| anyhow!(issue))?;
        let credentials = input
            .username
            .map(|username| Credentials { username, password });

        let (client_id, client_id_typed) = match input.client_id {
            Some(typed) => {
                check_client_id(&typed).map_err(|issue| anyhow!(issue))?;
                (ClientId(typed), true)
            }
            None => (ClientId::generate(), false),
        };

        let tls = match input.tls {
            TlsChoice::Off => TlsMode::Off,
            TlsChoice::SystemRoots => TlsMode::SystemRoots,
            TlsChoice::CaFile(path) => {
                let pem = read_ca_file(&path).await?;
                TlsMode::CustomCa { path, pem }
            }
        };

        Ok(Self {
            host,
            port,
            tls,
            credentials,
            client_id,
            client_id_typed,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn tls(&self) -> &TlsMode {
        &self.tls
    }

    pub fn username(&self) -> Option<&str> {
        self.credentials
            .as_ref()
            .map(|credentials| credentials.username.as_str())
    }

    pub fn has_password(&self) -> bool {
        self.credentials
            .as_ref()
            .is_some_and(|credentials| credentials.password.is_some())
    }

    pub fn client_id(&self) -> &str {
        self.client_id.as_str()
    }

    /// "generated" or "typed", for log fields.
    pub fn client_id_source(&self) -> &'static str {
        if self.client_id_typed {
            "typed"
        } else {
            "generated"
        }
    }

    /// "anonymous", "user name", or "user name and password", for log fields and headers.
    pub fn auth_label(&self) -> &'static str {
        auth_label(self.credentials.is_some(), self.has_password())
    }

    /// "host:port", for notices and headers. The text is not escaped.
    pub fn address(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }

    /// [`plain_password_notice`] for this target's values.
    pub fn plain_password_notice(&self) -> Option<String> {
        plain_password_notice(&self.host, self.tls.is_on(), self.has_password())
    }

    /// rumqttc options for this target; the only place `MqttOptions` is built. The result holds
    /// the credentials, and rumqttc's `Debug` prints them, so it is never formatted.
    pub(crate) fn to_options(&self) -> MqttOptions {
        let mut options = MqttOptions::new(self.client_id.as_str(), self.host.as_str(), self.port);
        options.set_keep_alive(KEEP_ALIVE);
        options.set_clean_session(true);
        if let Some(credentials) = &self.credentials {
            let password = credentials
                .password
                .as_ref()
                .map_or("", SecretString::expose);
            options.set_credentials(credentials.username.as_str(), password);
        }
        options.set_max_packet_size(MAX_INCOMING_PACKET_BYTES, MAX_OUTGOING_PACKET_BYTES);
        options.set_transport(match &self.tls {
            TlsMode::Off => Transport::tcp(),
            TlsMode::SystemRoots => Transport::tls_with_config(TlsConfiguration::Native),
            TlsMode::CustomCa { pem, .. } => {
                Transport::tls_with_config(TlsConfiguration::SimpleNative {
                    ca: pem.clone(),
                    client_auth: None,
                })
            }
        });
        options
    }
}

/// "anonymous", "user name", or "user name and password": how a connection signs in, for log
/// fields and headers.
pub(crate) fn auth_label(has_username: bool, has_password: bool) -> &'static str {
    match (has_username, has_password) {
        (false, _) => "anonymous",
        (true, true) => "user name and password",
        (true, false) => "user name",
    }
}

/// The host rule: not empty once trimmed, no whitespace inside, and no URL scheme.
///
/// # Errors
/// The issue as a sentence for the user.
pub fn check_host(text: &str) -> Result<(), String> {
    let host = text.trim();
    if host.is_empty() {
        return Err("The host is empty".to_owned());
    }
    if host.contains("://") {
        return Err(
            "The host must be a bare host name; drop the scheme (for example mqtt://)".to_owned(),
        );
    }
    if host.chars().any(char::is_whitespace) {
        return Err("The host must not contain spaces".to_owned());
    }
    Ok(())
}

/// The port rule: 1 to 65,535.
///
/// # Errors
/// The issue as a sentence for the user.
pub fn check_port(port: u16) -> Result<(), String> {
    if port == 0 {
        return Err("The port must be between 1 and 65535".to_owned());
    }
    Ok(())
}

/// The user name rule: not empty, at most 65,535 bytes, no NUL character.
///
/// # Errors
/// The issue as a sentence for the user; it never quotes the user name.
pub fn check_username(text: &str) -> Result<(), String> {
    check_mqtt_string("user name", text)
}

/// A non-empty password needs a user name.
///
/// # Errors
/// "A password needs a user name" when `has_password` comes without a user name.
pub fn check_password_pairing(username: Option<&str>, has_password: bool) -> Result<(), String> {
    if has_password && username.is_none() {
        return Err("A password needs a user name".to_owned());
    }
    Ok(())
}

/// `Some(text)` when a password would cross the network in the clear: TLS off, a password set,
/// and a host that is not loopback. `has_password` is true for a typed password and for a stored
/// one alike. The text is not escaped.
pub fn plain_password_notice(host: &str, tls_on: bool, has_password: bool) -> Option<String> {
    if tls_on || !has_password || is_loopback(host) {
        return None;
    }
    Some(format!(
        "The password is sent without TLS to {host}; anyone on the network path can read it."
    ))
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// The client id rule: not empty, at most 65,535 bytes, no NUL character.
pub(crate) fn check_client_id(text: &str) -> Result<(), String> {
    check_mqtt_string("client id", text)
}

fn check_mqtt_string(name: &str, text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err(format!("The {name} is empty"));
    }
    if text.len() > MAX_MQTT_STRING_BYTES {
        return Err(format!(
            "The {name} is longer than {MAX_MQTT_STRING_BYTES} bytes"
        ));
    }
    if text.contains('\0') {
        return Err(format!("The {name} must not contain a NUL character"));
    }
    Ok(())
}

/// Reads one PEM certificate, at most [`MAX_CA_FILE_BYTES`] long.
async fn read_ca_file(path: &Path) -> anyhow::Result<Vec<u8>> {
    let shown = path.display();
    let file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("Cannot open the CA file {shown}"))?;
    let limit = usize::try_from(MAX_CA_FILE_BYTES).unwrap_or(usize::MAX);
    let mut pem = Vec::new();
    file.take(MAX_CA_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut pem)
        .await
        .with_context(|| format!("Cannot read the CA file {shown}"))?;
    if pem.len() > limit {
        bail!("The CA file {shown} is larger than {MAX_CA_FILE_BYTES} bytes");
    }
    let text = String::from_utf8_lossy(&pem);
    if !text.trim_start().starts_with(PEM_CERTIFICATE_HEADER) {
        bail!(
            "The CA file {shown} is not a PEM certificate: it must start with \
             {PEM_CERTIFICATE_HEADER}"
        );
    }
    Ok(pem)
}

/// A topic name, for publishing. `Debug` shows its length, never its text.
#[derive(Clone, PartialEq, Eq)]
pub struct Topic(String);

impl Topic {
    /// # Errors
    /// Fails for an empty topic, one over [`MAX_TOPIC_BYTES`], one with a NUL character, and
    /// one with a wildcard.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        check_topic_text("topic", text)?;
        if !valid_topic(text) {
            bail!("The topic must not contain the wildcards + or #");
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Topic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Topic({} bytes)", self.0.len())
    }
}

/// A topic filter, for subscribing and for searching an archive. `Debug` shows its length, never
/// its text.
#[derive(Clone, PartialEq, Eq)]
pub struct TopicFilter(String);

impl TopicFilter {
    /// # Errors
    /// Fails for an empty filter, one over [`MAX_TOPIC_BYTES`], one with a NUL character, and
    /// one with a misplaced wildcard.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        check_topic_text("topic filter", text)?;
        if !valid_filter(text) {
            bail!(
                "The topic filter has a misplaced wildcard: + must fill a whole level and # must \
                 be the last level"
            );
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TopicFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TopicFilter({} bytes)", self.0.len())
    }
}

/// The rules a topic and a topic filter share. rumqttc's own checks cover wildcards only.
fn check_topic_text(name: &str, text: &str) -> anyhow::Result<()> {
    if text.is_empty() {
        bail!("The {name} is empty");
    }
    if text.len() > MAX_TOPIC_BYTES {
        bail!("The {name} is longer than {MAX_TOPIC_BYTES} bytes");
    }
    if text.contains('\0') {
        bail!("The {name} must not contain a NUL character");
    }
    Ok(())
}

/// The delivery guarantee of a subscription or a publication. Serialized as 0, 1, or 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "u8", try_from = "u8")]
pub enum Qos {
    AtMostOnce,
    AtLeastOnce,
    ExactlyOnce,
}

impl Qos {
    /// # Errors
    /// Fails for anything but 0, 1, or 2.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        match text.trim() {
            "0" => Ok(Self::AtMostOnce),
            "1" => Ok(Self::AtLeastOnce),
            "2" => Ok(Self::ExactlyOnce),
            _ => bail!("QoS must be 0, 1, or 2"),
        }
    }

    /// 0, 1, or 2.
    pub fn level(self) -> u8 {
        match self {
            Self::AtMostOnce => 0,
            Self::AtLeastOnce => 1,
            Self::ExactlyOnce => 2,
        }
    }
}

impl From<Qos> for u8 {
    fn from(qos: Qos) -> Self {
        qos.level()
    }
}

impl TryFrom<u8> for Qos {
    type Error = String;

    fn try_from(level: u8) -> Result<Self, Self::Error> {
        match level {
            0 => Ok(Self::AtMostOnce),
            1 => Ok(Self::AtLeastOnce),
            2 => Ok(Self::ExactlyOnce),
            other => Err(format!("QoS must be 0, 1, or 2, not {other}")),
        }
    }
}
