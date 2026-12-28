//! The connection sheet's fields and their mapping to the CLI's config model.
//!
//! Every value goes through the engine's checks, so the window refuses what `mqtt` refuses, with
//! the same words. The form adds only what a command line cannot run into: an empty field it needs,
//! and a password it had and no longer has.

use common_capture_store::config_file::StoredSecret;
use common_capture_store::export::DiskWriteMode;
use common_capture_store::workspace::ConfigHome;
use common_utils::string_utils::{SecretString, display_line, non_blank};
use mqtt_core::config::{
    AuthConfig, MqttConfig, PasswordSource, SensitiveValues, TargetConfig, TlsConfig,
    password_secret_name,
};
use mqtt_core::connection::{
    Qos, TopicFilter, check_host, check_password_pairing, check_port, check_username,
    plain_password_notice,
};
use rune::TextEdit;
use std::path::Path;

/// The QoS levels, in the order a QoS switch shows them.
pub const QOS_CHOICES: [Qos; 3] = [Qos::AtMostOnce, Qos::AtLeastOnce, Qos::ExactlyOnce];
/// The segments of a QoS switch, one for each of [`QOS_CHOICES`].
pub const QOS_LABELS: [&str; 3] = ["0", "1", "2"];

/// What the password field says while the form no longer has the password it had.
const PASSWORD_GONE: &str = "Type the password again, or press No password";

/// Where the connection's password is.
enum Held {
    /// In the field as typed; an empty field is a connection with no password.
    Field,
    /// In the data folder's secrets file under this name, which changes with the broker and the
    /// user name. Its bytes never enter the form, so the field stays empty.
    Stored(String),
    /// Not in the form any more: a session or a new profile took the typed text, or the stored
    /// one belongs to another broker, user name, or data folder. Until the user types it again
    /// or says that there is none, an empty field does not mean that the connection has no
    /// password.
    Gone,
}

struct Password {
    edit: TextEdit,
    held: Held,
}

impl Password {
    fn held(held: Held) -> Self {
        Self {
            edit: TextEdit::new("").secure(),
            held,
        }
    }
}

/// What a running save writes: the settings the form described when it began, and a typed
/// password with the name it stores it under. `Debug` shows none of them.
#[derive(Clone)]
pub struct PendingSave {
    typed: Option<(String, SecretString)>,
    config: Box<MqttConfig>,
}

impl PendingSave {
    /// Whether the save stores another password than `password` for the broker and the user name
    /// of `target`.
    pub fn replaces(&self, target: &TargetConfig, password: &SecretString) -> bool {
        let (Some((name, typed)), Some(username)) = (&self.typed, &target.auth.username) else {
            return false;
        };
        *name == password_secret_name(target, username) && typed != password
    }
}

impl std::fmt::Debug for PendingSave {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingSave")
            .field("stores_a_typed_password", &self.typed.is_some())
            .finish_non_exhaustive()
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

    /// Whether the form names no broker: its host or its port has an issue.
    pub fn no_broker(&self) -> bool {
        self.host.is_some() || self.port.is_some()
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
    /// The level of one of [`QOS_CHOICES`], for every topic filter.
    pub qos: u8,
    /// Set only through the folder picker, which the state machine guards.
    pub data_folder: String,
    pub disk_write: DiskWriteMode,
    pub received_msg_path: TextEdit,
    /// Settings the sheet does not show (export settings), kept from a loaded config so saving
    /// does not drop them. The read rules the Read section holds replace its filters.
    base: MqttConfig,
    /// The settings the last save that landed wrote; `None` before one lands.
    saved: Option<Box<MqttConfig>>,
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
                Password::held(Held::Stored(password_secret_name(target, username)))
            }
            (Some(StoredSecret::LocalDb), None) | (None, _) => Password::held(Held::Field),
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
            saved: None,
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
        match self.password.held {
            Held::Stored(_) => true,
            Held::Field | Held::Gone => false,
        }
    }

    /// Whether the user name needs an answer about its password: the form had one, no longer
    /// does, and has no new one typed.
    pub fn password_is_missing(&self) -> bool {
        self.given_username().is_some() && self.password_is_gone()
    }

    /// The user's answer that the connection has a user name and no password.
    pub fn use_no_password(&mut self) {
        self.password = Password::held(Held::Field);
    }

    fn password_is_gone(&self) -> bool {
        match self.password.held {
            Held::Gone => self.password.edit.text.is_empty(),
            Held::Field | Held::Stored(_) => false,
        }
    }

    /// Whether the password field holds typed text no save has stored yet.
    pub fn password_is_typed(&self) -> bool {
        self.given_password().is_some()
    }

    /// The typed password field.
    pub fn password_edit(&self) -> &TextEdit {
        &self.password.edit
    }

    /// The typed password field to edit; a stored password gives way to it (the user replaces
    /// it, or removes it by typing nothing).
    pub fn password_edit_mut(&mut self) -> &mut TextEdit {
        match self.password.held {
            Held::Stored(_) => self.password.held = Held::Field,
            Held::Field | Held::Gone => {}
        }
        &mut self.password.edit
    }

    /// Hides the typed password (on sheet close and window close).
    pub fn hide_password(&mut self) {
        self.password.edit.set_revealed(false);
    }

    /// Wipes the typed password once it was used; a stored password stays marked stored.
    pub fn clear_password(&mut self) {
        if self.password_is_typed() {
            self.password.edit.clear();
            self.password.held = Held::Gone;
        }
    }

    /// Forgets the stored password: it belongs to a data folder's secrets file, and the data
    /// folder changed.
    pub fn forget_stored_password(&mut self) {
        if self.password_is_stored() {
            self.password.held = Held::Gone;
        }
    }

    /// Follows an edit of the host, the port, the TLS choice, or the user name: a password
    /// stored for another broker or user name is not this connection's.
    pub fn broker_edited(&mut self) {
        match &self.password.held {
            Held::Stored(name) if self.password_name().as_ref() != Some(name) => {
                self.password.held = Held::Gone;
            }
            Held::Field | Held::Stored(_) | Held::Gone => {}
        }
    }

    /// Turns TLS on or off; the CA file stays for the next time it is on.
    pub fn toggle_tls(&mut self) {
        self.tls_on = !self.tls_on;
        self.broker_edited();
    }

    /// What a save of the form as it is now writes.
    pub fn pending_save(&self) -> PendingSave {
        PendingSave {
            typed: self.password_name().zip(self.given_password()),
            config: Box::new(self.to_config().0),
        }
    }

    /// Whether the form still describes what the last save wrote: the same settings, and no
    /// password typed or missing.
    pub fn is_as_saved(&self) -> bool {
        !self.password_is_typed()
            && !self.password_is_missing()
            && self.saved.as_deref() == Some(&self.to_config().0)
    }

    /// Records what `saved` wrote once it landed, marks its password as stored, and wipes the
    /// password's text, also when a session took the text before the save answered. A password,
    /// broker, or user name edited since the save began leaves the field as it is.
    pub fn settle_after_save(&mut self, saved: &PendingSave) {
        self.saved = Some(saved.config.clone());
        let Some((name, password)) = &saved.typed else {
            return;
        };
        let same_password = self.password_is_gone() || self.password.edit.text == password.expose();
        let unchanged = !self.password_is_stored()
            && same_password
            && self.password_name().as_ref() == Some(name);
        if unchanged {
            self.password = Password::held(Held::Stored(name.clone()));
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
            password: self.password_issue(username.as_deref()),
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

    /// A password with no user name, or a user name whose password the form no longer has.
    fn password_issue(&self, username: Option<&str>) -> Option<String> {
        if self.password_is_missing() {
            return Some(PASSWORD_GONE.to_owned());
        }
        check_password_pairing(username, self.password_is_typed()).err()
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
