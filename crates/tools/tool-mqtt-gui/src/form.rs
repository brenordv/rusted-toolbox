//! The connection sheet's fields and their mapping to the CLI's config model.
//!
//! The form holds no validation rules of its own: every value goes through the engine's checks,
//! so the window refuses what `mqtt` refuses, with the same words.

use common_capture_store::config_file::StoredSecret;
use common_capture_store::export::DiskWriteMode;
use common_capture_store::workspace::ConfigHome;
use common_utils::string_utils::{SecretString, display_line, non_blank};
use mqtt_core::config::{
    AuthConfig, MqttConfig, PasswordSource, SensitiveValues, TargetConfig, TlsConfig,
    password_secret_name,
};
use mqtt_core::connection::{
    TopicFilter, check_host, check_password_pairing, check_port, check_username,
    plain_password_notice,
};
use rune::TextEdit;
use std::path::Path;

/// The QoS levels, in the order the sheet shows them.
pub const QOS_LEVELS: [u8; 3] = [0, 1, 2];
pub const QOS_LABELS: [&str; 3] = ["0", "1", "2"];

/// The password the form either takes as typed text or knows is in the data folder's secrets
/// file. A stored password's bytes never enter the form: while `stored_as` is set the edit stays
/// empty, and the first edit switches the field to typed.
struct Password {
    edit: TextEdit,
    /// The name the password is stored under, which changes with the broker and the user name.
    stored_as: Option<String>,
}

impl Password {
    fn typed() -> Self {
        Self {
            edit: TextEdit::new("").secure(),
            stored_as: None,
        }
    }

    fn stored(name: String) -> Self {
        Self {
            stored_as: Some(name),
            ..Self::typed()
        }
    }
}

/// A typed password a running save stores, and the name it stores it under. `Debug` shows
/// neither.
#[derive(Clone)]
pub struct PendingSave {
    typed: Option<(String, SecretString)>,
}

impl std::fmt::Debug for PendingSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingSave")
            .field("stores_a_typed_password", &self.typed.is_some())
            .finish()
    }
}

/// What is wrong with each field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldIssues {
    pub host: Option<String>,
    pub port: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub topics: Option<String>,
    pub data_folder: Option<String>,
    pub received_msg_path: Option<String>,
}

impl FieldIssues {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The connection sheet's state. `Debug` prints no field text.
pub struct ConnectForm {
    pub host: TextEdit,
    /// Blank for the default port of the TLS choice.
    pub port: TextEdit,
    pub tls_on: bool,
    /// The extra CA certificate file; only a connection with TLS reads it.
    pub ca_file: Option<String>,
    pub username: TextEdit,
    password: Password,
    /// One topic filter per line.
    pub topics: TextEdit,
    /// One of [`QOS_LEVELS`], for every topic filter.
    pub qos: u8,
    /// Set only through the folder picker, which the state machine guards.
    pub data_folder: String,
    pub disk_write: DiskWriteMode,
    pub received_msg_path: TextEdit,
    /// Settings the sheet does not show (filters, export settings), kept from a loaded config so
    /// saving does not drop them.
    base: MqttConfig,
}

impl std::fmt::Debug for ConnectForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectForm")
            .field("tls_on", &self.tls_on)
            .field("qos", &self.qos)
            .field("disk_write", &self.disk_write)
            .finish_non_exhaustive()
    }
}

impl Default for ConnectForm {
    fn default() -> Self {
        Self::fields(MqttConfig::defaults())
    }
}

impl ConnectForm {
    /// The form for `config`, read from `home`. A relative CA file is placed in the home's
    /// folder. A password the config marks as stored is marked stored here too; its bytes stay
    /// on disk.
    pub fn from_config(config: &MqttConfig, home: &ConfigHome) -> Self {
        let mut form = Self::fields(config.clone());
        form.ca_file = form
            .ca_file
            .map(|path| home.dir().join(path).display().to_string());
        form
    }

    fn fields(base: MqttConfig) -> Self {
        let target = &base.target;
        let (tls_on, ca_file) = match &target.tls {
            TlsConfig::Off => (false, None),
            TlsConfig::SystemRoots => (true, None),
            TlsConfig::CaFile { path } => (true, Some(path.clone())),
        };
        let password = match (target.auth.stored, &target.auth.username) {
            (Some(StoredSecret::LocalDb), Some(username)) => {
                Password::stored(password_secret_name(target, username))
            }
            (Some(StoredSecret::LocalDb), None) | (None, _) => Password::typed(),
        };
        let port = target.port.map(|port| port.to_string());
        Self {
            host: TextEdit::new(target.host.as_str()),
            port: TextEdit::new(port.unwrap_or_default()),
            tls_on,
            ca_file,
            username: TextEdit::new(target.auth.username.as_deref().unwrap_or_default()),
            password,
            topics: TextEdit::new(base.read.topics.join("\n")),
            qos: base.read.qos,
            data_folder: base.storage.base_data_folder.clone(),
            disk_write: base.storage.disk_write.mode,
            received_msg_path: TextEdit::new(base.storage.disk_write.received_msg_path.as_str()),
            base,
        }
    }

    /// The port an empty port field stands for.
    pub fn default_port(&self) -> u16 {
        TargetConfig {
            port: None,
            ..self.target()
        }
        .effective_port()
    }

    /// Whether the password is the one in the secrets file.
    pub fn password_is_stored(&self) -> bool {
        self.password.stored_as.is_some()
    }

    /// Whether the password field holds typed text no save has stored yet.
    pub fn password_is_typed(&self) -> bool {
        self.given_password().is_some()
    }

    /// The typed password field.
    pub fn password_edit(&self) -> &TextEdit {
        &self.password.edit
    }

    /// The typed password field to edit; a stored password becomes typed (the user replaces it).
    pub fn password_edit_mut(&mut self) -> &mut TextEdit {
        self.password.stored_as = None;
        &mut self.password.edit
    }

    /// Hides the typed password (on sheet close and window close).
    pub fn hide_password(&mut self) {
        self.password.edit.set_revealed(false);
    }

    /// Wipes the typed password; a stored password stays marked stored.
    pub fn clear_password(&mut self) {
        self.password.edit.clear();
    }

    /// Forgets that the password is stored: it belongs to a data folder's secrets file, and the
    /// data folder changed.
    pub fn forget_stored_password(&mut self) {
        if self.password_is_stored() {
            self.password = Password::typed();
        }
    }

    /// Follows an edit of the host, the port, the TLS choice, or the user name: a password
    /// stored for another broker or user name is not this connection's.
    pub fn broker_edited(&mut self) {
        if self.password_is_stored() && self.password.stored_as != self.password_name() {
            self.password = Password::typed();
        }
    }

    /// Turns TLS on or off; the CA file stays for the next time it is on.
    pub fn toggle_tls(&mut self) {
        self.tls_on = !self.tls_on;
        self.broker_edited();
    }

    /// What a save of the form as it is now stores for the password.
    pub fn pending_save(&self) -> PendingSave {
        PendingSave {
            typed: self.password_name().zip(self.given_password()),
        }
    }

    /// Marks the typed password as stored once `saved` landed, and wipes its text. A password,
    /// broker, or user name edited since the save began leaves the field typed.
    pub fn settle_after_save(&mut self, saved: &PendingSave) {
        let Some((name, password)) = &saved.typed else {
            return;
        };
        let unchanged = !self.password_is_stored()
            && self.password.edit.text == password.expose()
            && self.password_name().as_ref() == Some(name);
        if unchanged {
            self.password = Password::stored(name.clone());
        }
    }

    /// The password as typed: spaces are part of it.
    fn given_password(&self) -> Option<SecretString> {
        let text = &self.password.edit.text;
        (!self.password_is_stored() && !text.is_empty()).then(|| SecretString::from(text.clone()))
    }

    /// The user name as typed; `None` for a blank field.
    fn given_username(&self) -> Option<String> {
        let text = &self.username.text;
        non_blank(text).map(|_| text.clone())
    }

    /// The port field's value: `None` while it is blank, 0 when it is not a port.
    fn given_port(&self) -> Option<u16> {
        non_blank(&self.port.text).map(|text| text.parse().unwrap_or(0))
    }

    /// The topic filters as typed; a blank line is none.
    fn given_topics(&self) -> impl Iterator<Item = (usize, &str)> {
        self.topics
            .text
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim().is_empty())
    }

    /// The name this broker's password is stored under; `None` without a user name.
    fn password_name(&self) -> Option<String> {
        let target = self.target();
        target
            .auth
            .username
            .as_deref()
            .map(|username| password_secret_name(&target, username))
    }

    /// The broker the fields describe; its port is 0 while the port field holds no port.
    pub fn target(&self) -> TargetConfig {
        let tls = match (self.tls_on, &self.ca_file) {
            (false, _) => TlsConfig::Off,
            (true, None) => TlsConfig::SystemRoots,
            (true, Some(path)) => TlsConfig::CaFile { path: path.clone() },
        };
        let has_password = self.password_is_stored() || self.password_is_typed();
        TargetConfig {
            host: self.host.text.trim().to_owned(),
            port: self.given_port(),
            tls,
            auth: AuthConfig {
                username: self.given_username(),
                stored: has_password.then_some(StoredSecret::LocalDb),
            },
        }
    }

    /// The warning that the password would cross the network in the clear, as one safe line.
    pub fn plain_password_notice(&self) -> Option<String> {
        let host = non_blank(&self.host.text)?;
        let has_password = self.password_is_stored() || self.password_is_typed();
        plain_password_notice(&host, self.tls_on, has_password)
            .map(|notice| display_line(notice.chars()))
    }

    /// What is wrong with the fields.
    pub fn issues(&self) -> FieldIssues {
        let username = self.given_username();
        FieldIssues {
            host: check_host(&self.host.text).err(),
            port: self.given_port().and_then(|port| check_port(port).err()),
            username: username
                .as_deref()
                .and_then(|username| check_username(username).err()),
            password: check_password_pairing(username.as_deref(), self.password_is_typed()).err(),
            topics: self.topics_issue(),
            data_folder: self
                .data_folder
                .trim()
                .is_empty()
                .then(|| "Choose a data folder".to_owned()),
            received_msg_path: match self.disk_write {
                DiskWriteMode::Off => None,
                DiskWriteMode::Immediate | DiskWriteMode::AtEnd => {
                    let blank = self.received_msg_path.text.trim().is_empty();
                    blank.then(|| "Enter a folder for message files".to_owned())
                }
            },
        }
    }

    /// The first line that is not a topic filter, by its number in the field.
    fn topics_issue(&self) -> Option<String> {
        if self.given_topics().next().is_none() {
            return Some("Add at least one topic filter".to_owned());
        }
        self.given_topics().find_map(|(index, line)| {
            TopicFilter::parse(line)
                .err()
                .map(|error| format!("Line {}: {error:#}", index + 1))
        })
    }

    /// The config and the typed password the form describes. Call only when
    /// [`issues`](Self::issues) is empty.
    pub fn to_config(&self) -> (MqttConfig, SensitiveValues) {
        let mut config = self.base.clone();
        config.target = self.target();
        config.read.topics = self
            .given_topics()
            .map(|(_, line)| line.to_owned())
            .collect();
        config.read.qos = self.qos;
        config.storage.base_data_folder = self.data_folder.trim().to_owned();
        config.storage.disk_write.mode = self.disk_write;
        config.storage.disk_write.received_msg_path = self.received_msg_path.text.trim().to_owned();
        let given = SensitiveValues {
            password: self
                .given_password()
                .map(|password| (password, PasswordSource::Typed)),
        };
        (config, given)
    }
}

/// Writes a CA file inside `folder`, the folder of the profile that `config` is saved to, as a
/// path relative to it, so the profile keeps working when its folder moves.
pub fn relative_ca_file(config: &mut MqttConfig, folder: &Path) {
    match &mut config.target.tls {
        TlsConfig::Off | TlsConfig::SystemRoots => {}
        TlsConfig::CaFile { path } => {
            if let Ok(inside) = Path::new(path.as_str()).strip_prefix(folder) {
                *path = inside.display().to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests;
