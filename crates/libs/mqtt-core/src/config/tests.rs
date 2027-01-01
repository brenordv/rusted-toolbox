use super::*;
use crate::connection::TlsMode;
use crate::storage::archive::MQTT_TOOL;
use common_capture::filters::TextFilter;
use common_capture_store::export::{DiskWriteMode, ExportFormat};
use common_capture_store::names::ToolNames;
use common_capture_store::test_support::{failing_secrets, secret_names};
use common_capture_store::workspace::{ConfigHome, ProfileName, Workspace};
use common_cli::test_log::LogCapture;
use rstest::rstest;
use std::sync::atomic::Ordering;

const PASSWORD: &str = "sentinel-password-7f3a";
const USERNAME: &str = "sensors";
const STORED_NAME: &str = "password:broker.example:8883:sensors";

const EXAMPLE: &str = r##"{
  "tool": "mqtt",
  "schema_version": 1,
  "target": {
    "host": "broker.example",
    "port": null,
    "tls": "system-roots",
    "auth": {
      "username": "sensors",
      "stored": "local-db"
    }
  },
  "read": {
    "topics": [
      "#"
    ],
    "qos": 0,
    "filters": {
      "time": null,
      "text": null
    }
  },
  "storage": {
    "base_data_folder": ".mqtt-data",
    "disk_write": {
      "mode": "off",
      "received_msg_path": "inbound",
      "content_only": false
    },
    "export": {
      "format": "txt",
      "include_metadata": true,
      "condense_output": false,
      "use_local_time": false,
      "export_folder": "exports",
      "skip_already_exported": true
    }
  }
}"##;

/// A second capture tool with the secrets file name eh uses.
const OTHER_TOOL: ToolNames = ToolNames {
    cli: "eh",
    gui: "eh-gui",
    archive_file: "archive.redb",
    secrets_file: "secrets.redb",
};

/// A profile in a workspace of its own, with the secrets file of its data folder.
struct Home {
    root: tempfile::TempDir,
    profile: Profile,
    paths: DataPaths,
    secrets: SecretsStore,
}

impl Home {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let profile = Workspace::at(root.path().to_path_buf())
            .new_profile(&ProfileName::parse("home-broker").unwrap())
            .await
            .unwrap();
        let paths = ConfigHome::Profile(profile.clone()).data_paths(DEFAULT_DATA_FOLDER);
        let secrets = SecretsStore::open(&paths, &MQTT_TOOL).unwrap();
        Self {
            root,
            profile,
            paths,
            secrets,
        }
    }

    fn config_file(&self) -> PathBuf {
        self.profile.dir().join(CONFIG_FILE_NAME)
    }

    fn write_config(&self, text: &str) {
        std::fs::write(self.config_file(), text).unwrap();
    }

    fn secret_names(&self) -> Vec<String> {
        secret_names(&self.secrets).unwrap()
    }

    async fn load_error(&self) -> String {
        format!("{:#}", load_config(&self.profile).await.unwrap_err())
    }
}

fn example() -> MqttConfig {
    MqttConfig::new(TargetConfig {
        host: "broker.example".to_owned(),
        port: None,
        tls: TlsConfig::SystemRoots,
        auth: AuthConfig {
            username: Some(USERNAME.to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
    })
}

fn given(password: &str, source: PasswordSource) -> SensitiveValues {
    SensitiveValues {
        password: Some((SecretString::from(password.to_owned()), source)),
    }
}

fn nothing_given() -> SensitiveValues {
    SensitiveValues::default()
}

fn exposed(input: &TargetInput) -> Option<&str> {
    input.password.as_ref().map(SecretString::expose)
}

#[test]
fn the_example_config_round_trips_through_its_json() {
    let config = example();

    let text = serde_json::to_string_pretty(&config).unwrap();
    let parsed: MqttConfig = serde_json::from_str(EXAMPLE).unwrap();

    assert_eq!(text, EXAMPLE);
    assert_eq!(parsed, config);
}

#[test]
fn a_config_that_holds_only_the_marker_and_the_target_gets_the_defaults() {
    let parsed: MqttConfig =
        serde_json::from_str(r#"{"tool": "mqtt", "schema_version": 1, "target": {}}"#).unwrap();

    assert_eq!(parsed, MqttConfig::defaults());
}

#[test]
fn the_defaults_read_every_topic_at_qos_0_into_the_mqtt_data_folder() {
    let config = MqttConfig::defaults();

    assert_eq!(config.tool, "mqtt");
    assert_eq!(config.schema_version, 1);
    assert_eq!(config.target.host, "localhost");
    assert_eq!(config.target.port, None);
    assert_eq!(config.target.tls, TlsConfig::Off);
    assert_eq!(config.target.auth, AuthConfig::default());
    assert_eq!(config.read.topics, ["#"]);
    assert_eq!(config.read.qos, 0);
    assert_eq!(config.read.filters, CaptureFilters::default());
    assert_eq!(config.storage, StorageConfig::default());
    assert_eq!(MqttConfig::new(TargetConfig::default()), config);
}

#[test]
fn the_default_storage_settings_are_mqtts_folder_and_the_shared_blocks() {
    let mut storage = StorageConfig::default();

    assert_eq!(storage.base_data_folder(), ".mqtt-data");
    assert_eq!(storage.disk_write().received_msg_path, "inbound");
    assert_eq!(storage.disk_write().mode, DiskWriteMode::Off);
    assert_eq!(storage.export().export_folder, "exports");
    assert_eq!(storage.export().format, ExportFormat::Txt);

    *storage.base_data_folder_mut() = "elsewhere".to_owned();
    storage.disk_write_mut().mode = DiskWriteMode::AtEnd;
    storage.export_mut().format = ExportFormat::Json;

    assert_eq!(storage.base_data_folder, "elsewhere");
    assert_eq!(storage.disk_write.mode, DiskWriteMode::AtEnd);
    assert_eq!(storage.export.format, ExportFormat::Json);
}

#[test]
fn the_ca_file_setting_is_an_object_with_the_path() {
    let tls: TlsConfig = serde_json::from_str(r#"{"ca-file": {"path": "ca.pem"}}"#).unwrap();

    assert_eq!(
        tls,
        TlsConfig::CaFile {
            path: "ca.pem".to_owned()
        }
    );
    assert_eq!(
        serde_json::to_string(&tls).unwrap(),
        r#"{"ca-file":{"path":"ca.pem"}}"#
    );
}

#[tokio::test]
async fn a_profile_without_a_config_loads_as_missing() {
    let home = Home::new().await;

    let loaded = load_config(&home.profile).await.unwrap();

    assert!(matches!(loaded, ConfigLoad::Missing));
}

#[rstest]
#[case::another_tools_marker(r#"{"tool": "eh", "schema_version": 1}"#)]
#[case::no_marker(r#"{"schema_version": 1, "target": {}}"#)]
#[tokio::test]
async fn a_config_without_the_mqtt_marker_loads_as_foreign(#[case] text: &str) {
    let home = Home::new().await;
    home.write_config(text);

    let loaded = load_config(&home.profile).await.unwrap();

    assert!(matches!(loaded, ConfigLoad::Foreign));
}

#[tokio::test]
async fn another_schema_version_fails_naming_both_versions() {
    let home = Home::new().await;
    home.write_config(r#"{"tool": "mqtt", "schema_version": 2, "target": {}}"#);

    let error = home.load_error().await;

    assert!(
        error.contains("has config schema version 2; this build reads version 1"),
        "{error}"
    );
}

#[rstest]
#[case::client_id(r#"{"host": "h", "client_id": "sentinel-value"}"#)]
#[case::keep_alive(r#"{"host": "h", "keep_alive_secs": 30}"#)]
#[case::misspelled_password(r#"{"host": "h", "passwrod": "sentinel-value"}"#)]
#[tokio::test]
async fn an_unknown_target_field_fails_with_its_name_redacted(#[case] target: &str) {
    let home = Home::new().await;
    home.write_config(&format!(
        r#"{{"tool": "mqtt", "schema_version": 1, "target": {target}}}"#
    ));

    let error = home.load_error().await;

    assert!(
        error.contains("is an mqtt config, but it is not valid: unknown field `<redacted>`"),
        "{error}"
    );
    for held in ["client_id", "keep_alive_secs", "passwrod", "sentinel-value"] {
        assert!(!error.contains(held), "{error}");
    }
}

#[tokio::test]
async fn a_value_at_the_stored_marker_fails_without_the_value() {
    let home = Home::new().await;
    home.write_config(
        r#"{"tool": "mqtt", "schema_version": 1,
            "target": {"auth": {"username": "sensors", "stored": "hunter2"}}}"#,
    );

    let error = home.load_error().await;

    assert!(
        error.contains("auth.stored must be `local-db`; config.json never holds the secret itself"),
        "{error}"
    );
    assert!(!error.contains("hunter2"), "{error}");
}

#[rstest]
#[case::misplaced_wildcard(
    r#"{"topics": ["a", "a/#/b"]}"#,
    "read.topics[1]: The topic filter has a misplaced wildcard"
)]
#[case::empty_filter(
    r#"{"topics": ["a", "b", ""]}"#,
    "read.topics[2]: The topic filter is empty"
)]
#[case::qos(r#"{"qos": 3}"#, "read.qos: QoS must be 0, 1, or 2, not 3")]
#[case::no_topics(
    r#"{"topics": []}"#,
    "read.topics: at least one topic filter is needed"
)]
#[tokio::test]
async fn a_read_setting_that_breaks_its_rule_fails_naming_the_field(
    #[case] read: &str,
    #[case] expected: &str,
) {
    let home = Home::new().await;
    home.write_config(&format!(
        r#"{{"tool": "mqtt", "schema_version": 1, "target": {{}}, "read": {read}}}"#
    ));

    let error = home.load_error().await;

    assert!(
        error.contains("is an mqtt config, but it is not valid"),
        "{error}"
    );
    assert!(error.contains(expected), "{error}");
}

#[tokio::test]
async fn a_loaded_config_is_logged_by_its_path_only() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let logs = LogCapture::start();

    let loaded = load_config(&home.profile).await.unwrap();

    let ConfigLoad::Loaded(config) = loaded else {
        panic!("expected a loaded config");
    };
    assert_eq!(*config, example());
    let lines = logs.at("INFO", "Loaded config.json");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("config.json"), "{lines:?}");
    assert!(logs.with(USERNAME).is_empty());
    assert!(logs.with(PASSWORD).is_empty());
}

#[tokio::test]
async fn a_stored_marker_without_a_user_name_is_not_saved() {
    let home = Home::new().await;
    let mut config = example();
    config.target.auth.username = None;

    let error = save_config(
        &home.profile,
        &config,
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "A password needs a user name");
    assert!(!home.config_file().exists());
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_stored_marker_with_no_password_given_or_stored_is_not_saved() {
    let home = Home::new().await;

    let error =
        save_config(&home.profile, &example(), &home.secrets, &nothing_given()).unwrap_err();

    assert_eq!(
        error.to_string(),
        "There is no password to save: none was given and none is stored for this broker and \
         user name"
    );
    assert!(!home.config_file().exists());
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn an_empty_given_password_counts_as_none() {
    let home = Home::new().await;

    let error = save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given("", PasswordSource::Environment),
    )
    .unwrap_err();

    assert!(
        error.to_string().contains("There is no password to save"),
        "{error:#}"
    );
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_given_password_without_a_user_name_is_not_saved() {
    let home = Home::new().await;

    let error = save_config(
        &home.profile,
        &MqttConfig::defaults(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Environment),
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "A password needs a user name");
    assert!(!home.config_file().exists());
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn an_empty_ca_file_path_is_not_saved() {
    let home = Home::new().await;
    let mut config = example();
    config.target.tls = TlsConfig::CaFile {
        path: "  ".to_owned(),
    };

    let error = save_config(
        &home.profile,
        &config,
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap_err();

    assert_eq!(error.to_string(), "target.tls: the CA file path is empty");
    assert!(!home.config_file().exists());
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_config_without_the_mqtt_marker_is_not_saved() {
    let home = Home::new().await;
    let mut config = example();
    config.tool = "eh".to_owned();

    let error = save_config(
        &home.profile,
        &config,
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("Refusing to save a config without \"tool\": \"mqtt\""),
        "{error:#}"
    );
    assert!(!home.config_file().exists());
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_save_over_another_tools_config_is_refused_and_stores_no_password() {
    let home = Home::new().await;
    home.write_config(r#"{"tool": "eh", "schema_version": 1}"#);

    let error = save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap_err();

    assert!(
        error.to_string().contains("belongs to another tool"),
        "{error:#}"
    );
    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_saved_password_is_stored_under_the_broker_and_user_name_and_read_back() {
    let home = Home::new().await;

    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let ConfigLoad::Loaded(loaded) = load_config(&home.profile).await.unwrap() else {
        panic!("expected a loaded config");
    };
    let input = loaded
        .target_input(
            Some(&home.profile),
            &nothing_given(),
            Some(&home.secrets),
            None,
        )
        .unwrap();

    assert_eq!(home.secret_names(), [STORED_NAME]);
    assert_eq!(exposed(&input), Some(PASSWORD));
    assert_eq!(input.username.as_deref(), Some(USERNAME));
    let saved = std::fs::read_to_string(home.config_file()).unwrap();
    assert_eq!(saved, format!("{EXAMPLE}\n"));
    assert!(!saved.contains(PASSWORD));
}

#[tokio::test]
async fn a_config_with_an_edited_host_finds_no_stored_password() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let mut edited = example();
    edited.target.host = "other.example".to_owned();

    let error = edited
        .target_input(
            Some(&home.profile),
            &nothing_given(),
            Some(&home.secrets),
            None,
        )
        .err()
        .unwrap();

    assert_eq!(
        error.to_string(),
        "The profile says a password is stored for this broker and user name, but the secrets \
         file has none; give it with --password or MQTT_PASSWORD"
    );
}

#[tokio::test]
async fn a_save_for_an_edited_host_stores_the_new_password_and_removes_the_old_one() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let mut edited = example();
    edited.target.host = "other.example".to_owned();

    save_config(
        &home.profile,
        &edited,
        &home.secrets,
        &given("the-new-password", PasswordSource::Flag),
    )
    .unwrap();

    assert_eq!(home.secret_names(), ["password:other.example:8883:sensors"]);
    let stored = home
        .secrets
        .get("password:other.example:8883:sensors")
        .unwrap()
        .unwrap();
    assert_eq!(stored.expose(), "the-new-password");
}

#[tokio::test]
async fn a_save_without_a_given_password_keeps_the_stored_one() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let mut edited = example();
    edited.read.qos = 1;

    save_config(&home.profile, &edited, &home.secrets, &nothing_given()).unwrap();

    assert_eq!(home.secret_names(), [STORED_NAME]);
    assert_eq!(
        home.secrets.get(STORED_NAME).unwrap().unwrap().expose(),
        PASSWORD
    );
}

#[tokio::test]
async fn a_save_without_the_stored_marker_stores_no_given_password_and_removes_the_old_one() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let mut unmarked = example();
    unmarked.target.auth.stored = None;

    save_config(
        &home.profile,
        &unmarked,
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();

    assert!(home.secret_names().is_empty());
}

#[tokio::test]
async fn a_save_logs_the_path_and_the_sign_in_without_the_user_name() {
    let home = Home::new().await;
    let logs = LogCapture::start();

    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();

    let lines = logs.at("INFO", "Saved config.json");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("auth=\"user name and password\""),
        "{lines:?}"
    );
    assert!(logs.with(USERNAME).is_empty());
    assert!(logs.with(PASSWORD).is_empty());
}

#[tokio::test]
async fn an_mqtt_save_leaves_another_tools_secrets_file_as_it_was() {
    let home = Home::new().await;
    let other = SecretsStore::open(&home.paths, &OTHER_TOOL).unwrap();
    other
        .put("connection", &SecretString::from("theirs".to_owned()))
        .unwrap();

    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();

    assert_eq!(secret_names(&other).unwrap(), ["connection"]);
    assert_eq!(home.secret_names(), [STORED_NAME]);
    assert!(home.paths.secrets_db(&MQTT_TOOL).is_file());
    assert!(home.paths.secrets_db(&OTHER_TOOL).is_file());
    assert_ne!(
        home.paths.secrets_db(&MQTT_TOOL),
        home.paths.secrets_db(&OTHER_TOOL)
    );
}

#[rstest]
#[case::explicit_default_port(Some(1883), TlsConfig::Off, "password:broker.example:1883:u")]
#[case::absent_port_without_tls(None, TlsConfig::Off, "password:broker.example:1883:u")]
#[case::absent_port_with_tls(None, TlsConfig::SystemRoots, "password:broker.example:8883:u")]
#[case::absent_port_with_a_ca_file(
    None,
    TlsConfig::CaFile { path: "ca.pem".to_owned() },
    "password:broker.example:8883:u"
)]
#[case::explicit_port_with_tls(
    Some(8884),
    TlsConfig::SystemRoots,
    "password:broker.example:8884:u"
)]
fn the_secret_name_holds_the_port_a_connection_uses(
    #[case] port: Option<u16>,
    #[case] tls: TlsConfig,
    #[case] expected: &str,
) {
    let target = TargetConfig {
        host: "  Broker.EXAMPLE ".to_owned(),
        port,
        tls,
        auth: AuthConfig::default(),
    };

    assert_eq!(password_secret_name(&target, "u"), expected);
}

#[tokio::test]
async fn the_secret_name_uses_the_host_and_port_the_target_resolves_to() {
    let mut config = example();
    config.target.host = "  Broker.EXAMPLE ".to_owned();
    let input = config
        .target_input(None, &given(PASSWORD, PasswordSource::Flag), None, None)
        .unwrap();

    let target = BrokerTarget::resolve(input).await.unwrap();

    assert_eq!(
        password_secret_name(&config.target, USERNAME),
        format!(
            "password:{}:{}:{USERNAME}",
            target.host().to_ascii_lowercase(),
            target.port()
        )
    );
}

#[tokio::test]
async fn a_given_password_wins_over_the_stored_one() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();

    let input = example()
        .target_input(
            Some(&home.profile),
            &given("given-this-run", PasswordSource::Environment),
            Some(&home.secrets),
            None,
        )
        .unwrap();

    assert_eq!(exposed(&input), Some("given-this-run"));
}

#[test]
fn the_client_id_of_the_input_is_the_callers() {
    let config = MqttConfig::defaults();

    let with = config
        .target_input(None, &nothing_given(), None, Some("my-client".to_owned()))
        .unwrap();
    let without = config
        .target_input(None, &nothing_given(), None, None)
        .unwrap();

    assert_eq!(with.client_id.as_deref(), Some("my-client"));
    assert_eq!(without.client_id, None);
    assert_eq!(with.host.as_deref(), Some("localhost"));
    assert_eq!(with.port, None);
    assert_eq!(with.username, None);
    assert_eq!(exposed(&with), None);
}

#[test]
fn a_stored_marker_without_a_secrets_file_fails_asking_for_the_password() {
    let error = example()
        .target_input(None, &nothing_given(), None, None)
        .err()
        .unwrap();

    assert!(
        error.to_string().contains("but the secrets file has none"),
        "{error:#}"
    );
    assert!(!error.to_string().contains(USERNAME), "{error:#}");
}

#[test]
fn a_stored_marker_without_a_user_name_fails_to_resolve() {
    let mut config = example();
    config.target.auth.username = None;

    let error = config
        .target_input(None, &nothing_given(), None, None)
        .err()
        .unwrap();

    assert_eq!(error.to_string(), "A password needs a user name");
}

#[rstest]
#[case::stored_and_none_given(true, None, true)]
#[case::stored_and_an_empty_one_given(true, Some(""), true)]
#[case::stored_and_one_given(true, Some("p"), false)]
#[case::not_stored_and_none_given(false, None, false)]
#[case::not_stored_and_one_given(false, Some("p"), false)]
fn the_secrets_file_is_needed_only_for_a_stored_password_that_was_not_given(
    #[case] stored: bool,
    #[case] password: Option<&str>,
    #[case] expected: bool,
) {
    let mut config = example();
    config.target.auth.stored = stored.then_some(StoredSecret::LocalDb);
    let values = match password {
        Some(password) => given(password, PasswordSource::Flag),
        None => nothing_given(),
    };

    assert_eq!(config.needs_stored_secret(&values), expected);
}

#[rstest]
#[case::flag(Some(PasswordSource::Flag), "flag", "user name and password")]
#[case::environment(
    Some(PasswordSource::Environment),
    "environment",
    "user name and password"
)]
#[case::typed(Some(PasswordSource::Typed), "typed", "user name and password")]
#[case::none(None, "none", "user name")]
fn resolving_logs_where_the_password_came_from_and_no_user_name(
    #[case] source: Option<PasswordSource>,
    #[case] password_from: &str,
    #[case] auth: &str,
) {
    let mut config = example();
    config.target.auth.stored = None;
    let values = match source {
        Some(source) => given(PASSWORD, source),
        None => nothing_given(),
    };
    let logs = LogCapture::start();

    config.target_input(None, &values, None, None).unwrap();

    let lines = logs.at("INFO", "Resolved the broker target");
    assert_eq!(lines.len(), 1, "{lines:?}");
    for field in [
        format!("auth=\"{auth}\""),
        format!("password_from=\"{password_from}\""),
        "tls=\"system roots\"".to_owned(),
    ] {
        assert!(lines[0].contains(&field), "{field} not in {lines:?}");
    }
    assert!(logs.with(USERNAME).is_empty());
    assert!(logs.with(PASSWORD).is_empty());
}

#[tokio::test]
async fn resolving_a_stored_password_logs_it_as_stored() {
    let home = Home::new().await;
    save_config(
        &home.profile,
        &example(),
        &home.secrets,
        &given(PASSWORD, PasswordSource::Flag),
    )
    .unwrap();
    let logs = LogCapture::start();

    example()
        .target_input(
            Some(&home.profile),
            &nothing_given(),
            Some(&home.secrets),
            None,
        )
        .unwrap();

    let lines = logs.at("INFO", "Resolved the broker target");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("password_from=\"stored\""), "{lines:?}");
    assert!(logs.with(PASSWORD).is_empty());
}

#[tokio::test]
async fn a_relative_ca_file_is_placed_in_the_profile_folder() {
    let home = Home::new().await;
    let mut config = MqttConfig::defaults();
    config.target.tls = TlsConfig::CaFile {
        path: "ca.pem".to_owned(),
    };

    let in_profile = config
        .target_input(Some(&home.profile), &nothing_given(), None, None)
        .unwrap();
    let without_profile = config
        .target_input(None, &nothing_given(), None, None)
        .unwrap();

    assert_eq!(
        in_profile.tls,
        TlsChoice::CaFile(home.profile.dir().join("ca.pem"))
    );
    assert_eq!(
        without_profile.tls,
        TlsChoice::CaFile(PathBuf::from("ca.pem"))
    );
}

#[tokio::test]
async fn an_absolute_ca_file_stays_where_it_is() {
    let home = Home::new().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let ca_file = elsewhere.path().join("ca.pem");
    let mut config = MqttConfig::defaults();
    config.target.tls = TlsConfig::CaFile {
        path: ca_file.to_string_lossy().into_owned(),
    };

    let input = config
        .target_input(Some(&home.profile), &nothing_given(), None, None)
        .unwrap();

    assert_eq!(input.tls, TlsChoice::CaFile(ca_file));
}

#[tokio::test]
async fn the_session_settings_pair_each_topic_filter_with_the_one_qos() {
    let mut config = MqttConfig::defaults();
    config.read.topics = vec!["sensors/#".to_owned(), "+/status".to_owned()];
    config.read.qos = 2;
    config.read.filters = CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec!["keep".to_owned()])),
    };
    let input = config
        .target_input(None, &nothing_given(), None, None)
        .unwrap();
    let target = BrokerTarget::resolve(input).await.unwrap();

    let lossless = config
        .session_config(target.clone(), ViewDelivery::Lossless)
        .unwrap();
    let lossy = config.session_config(target, ViewDelivery::Lossy).unwrap();

    let subscriptions: Vec<(&str, Qos)> = lossless
        .subscriptions
        .iter()
        .map(|(filter, qos)| (filter.as_str(), *qos))
        .collect();
    assert_eq!(
        subscriptions,
        [
            ("sensors/#", Qos::ExactlyOnce),
            ("+/status", Qos::ExactlyOnce)
        ]
    );
    assert_eq!(lossless.initial_filters, config.read.filters);
    assert_eq!(lossless.view, ViewDelivery::Lossless);
    assert_eq!(lossy.view, ViewDelivery::Lossy);
    assert_eq!(lossless.target.host(), "localhost");
    assert_eq!(*lossless.target.tls(), TlsMode::Off);
}

#[tokio::test]
async fn the_session_settings_fail_for_a_read_setting_that_breaks_its_rule() {
    let mut config = MqttConfig::defaults();
    config.read.qos = 3;
    let input = config
        .target_input(None, &nothing_given(), None, None)
        .unwrap();
    let target = BrokerTarget::resolve(input).await.unwrap();

    let error = config
        .session_config(target, ViewDelivery::Lossless)
        .err()
        .unwrap();

    assert_eq!(error.to_string(), "read.qos: QoS must be 0, 1, or 2, not 3");
}

#[test]
fn the_disk_write_settings_place_the_inbound_folder_in_the_data_folder() {
    let mut config = MqttConfig::defaults();
    config.storage.disk_write.mode = DiskWriteMode::Immediate;
    config.storage.disk_write.content_only = true;
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));

    let disk = config.disk_write_config(&paths);

    assert_eq!(disk.mode, DiskWriteMode::Immediate);
    assert_eq!(disk.inbound_dir, root.path().join("data").join("inbound"));
    assert!(disk.content_only);
}

#[test]
fn no_debug_text_holds_the_password() {
    let config = example();
    let values = given(PASSWORD, PasswordSource::Flag);
    let input = config.target_input(None, &values, None, None).unwrap();

    let text = format!("{config:?} {values:?} {input:?}");

    assert!(!text.contains(PASSWORD), "{text}");
    assert_eq!(
        format!("{values:?}"),
        "SensitiveValues { password: Some(Flag) }"
    );
    assert_eq!(
        format!("{:?}", nothing_given()),
        "SensitiveValues { password: None }"
    );
}

const OTHER_PASSWORD: &str = "sentinel-password-9b1c";

impl Home {
    fn profile_name(name: &str) -> ProfileName {
        ProfileName::parse(name).unwrap()
    }

    fn workspace(&self) -> Workspace {
        Workspace::at(self.root.path().to_path_buf())
    }

    async fn second_profile(&self) -> Profile {
        self.workspace()
            .new_profile(&Self::profile_name("second-broker"))
            .await
            .unwrap()
    }

    /// A profile whose folder does not exist, so its `config.json` cannot be written.
    async fn unwritable_profile(&self) -> Profile {
        self.workspace()
            .profile(&Self::profile_name("no-folder"))
            .await
            .unwrap()
    }
}

fn broker(host: &str, port: u16, username: &str) -> MqttConfig {
    MqttConfig::new(TargetConfig {
        host: host.to_owned(),
        port: Some(port),
        tls: TlsConfig::Off,
        auth: AuthConfig {
            username: Some(username.to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
    })
}

fn without_password(mut config: MqttConfig) -> MqttConfig {
    config.target.auth.stored = None;
    config
}

fn save_with(
    profile: &Profile,
    config: &MqttConfig,
    secrets: &SecretsStore,
    password: &str,
) -> anyhow::Result<()> {
    save_config(
        profile,
        config,
        secrets,
        &given(password, PasswordSource::Flag),
    )
}

fn put(secrets: &SecretsStore, name: &str, password: &str) {
    secrets
        .put(name, &SecretString::from(password.to_owned()))
        .unwrap();
}

/// The stored password a connection of `config` uses.
fn loaded_password(config: &MqttConfig, secrets: &SecretsStore) -> Option<String> {
    let input = config
        .target_input(None, &nothing_given(), Some(secrets), None)
        .ok()?;
    exposed(&input).map(str::to_owned)
}

#[tokio::test]
async fn a_first_save_removes_no_password_of_the_data_folder() {
    let home = Home::new().await;
    put(
        &home.secrets,
        "password:other.example:1883:ana",
        OTHER_PASSWORD,
    );

    save_with(&home.profile, &example(), &home.secrets, PASSWORD).unwrap();

    assert_eq!(
        home.secret_names(),
        [STORED_NAME, "password:other.example:1883:ana"]
    );
}

#[tokio::test]
async fn two_profiles_in_one_data_folder_keep_their_passwords() {
    let home = Home::new().await;
    let second = home.second_profile().await;
    let other = broker("other.example", 1883, "ana");

    save_with(&home.profile, &example(), &home.secrets, PASSWORD).unwrap();
    save_with(&second, &other, &home.secrets, OTHER_PASSWORD).unwrap();

    assert_eq!(
        loaded_password(&example(), &home.secrets).as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(
        loaded_password(&other, &home.secrets).as_deref(),
        Some(OTHER_PASSWORD)
    );
}

#[tokio::test]
async fn a_new_broker_removes_only_the_old_password_of_its_own_profile() {
    let home = Home::new().await;
    let second = home.second_profile().await;
    let other = broker("other.example", 1883, "ana");
    save_with(&home.profile, &example(), &home.secrets, PASSWORD).unwrap();
    save_with(&second, &other, &home.secrets, OTHER_PASSWORD).unwrap();

    save_with(
        &home.profile,
        &broker("new.example", 1883, "ana"),
        &home.secrets,
        "the-new-password",
    )
    .unwrap();

    assert_eq!(
        home.secret_names(),
        [
            "password:new.example:1883:ana",
            "password:other.example:1883:ana"
        ]
    );
}

#[tokio::test]
async fn a_profile_that_moves_to_another_data_folder_removes_nothing_there() {
    let home = Home::new().await;
    save_with(&home.profile, &example(), &home.secrets, PASSWORD).unwrap();
    let shared =
        SecretsStore::open(&DataPaths::new(home.root.path().join("shared")), &MQTT_TOOL).unwrap();
    put(&shared, STORED_NAME, OTHER_PASSWORD);
    let mut moved = without_password(example());
    moved.storage.base_data_folder = "../shared".to_owned();

    save_config(&home.profile, &moved, &shared, &nothing_given()).unwrap();

    assert_eq!(
        loaded_password(&example(), &shared).as_deref(),
        Some(OTHER_PASSWORD)
    );
    assert_eq!(home.secret_names(), [STORED_NAME]);
}

#[tokio::test]
async fn a_config_that_cannot_be_written_puts_the_older_password_back() {
    let home = Home::new().await;
    let unwritable = home.unwritable_profile().await;
    put(&home.secrets, STORED_NAME, OTHER_PASSWORD);

    let error = save_with(&unwritable, &example(), &home.secrets, PASSWORD).unwrap_err();

    assert!(
        error.to_string().starts_with("Failed to save "),
        "{error:#}"
    );
    assert_eq!(
        loaded_password(&example(), &home.secrets).as_deref(),
        Some(OTHER_PASSWORD)
    );
}

#[tokio::test]
async fn a_config_that_cannot_be_written_leaves_no_new_password() {
    let home = Home::new().await;
    let unwritable = home.unwritable_profile().await;
    put(
        &home.secrets,
        "password:other.example:1883:ana",
        OTHER_PASSWORD,
    );

    save_with(&unwritable, &example(), &home.secrets, PASSWORD).unwrap_err();

    assert_eq!(home.secret_names(), ["password:other.example:1883:ana"]);
}

#[tokio::test]
async fn a_new_password_that_cannot_be_taken_back_is_reported_without_the_user_name() {
    let home = Home::new().await;
    let unwritable = home.unwritable_profile().await;
    let (secrets, failing) = failing_secrets(Some(PASSWORD)).unwrap();

    let error = save_with(&unwritable, &example(), &secrets, PASSWORD).unwrap_err();

    let text = format!("{error:#}");
    assert!(failing.load(Ordering::SeqCst));
    assert!(
        error
            .to_string()
            .contains("the new secret can still be in the secrets file"),
        "{text}"
    );
    assert!(error.to_string().contains(CONFIG_FILE_NAME), "{text}");
    assert!(text.contains("Failed to save "), "{text}");
    assert!(!text.contains(USERNAME), "{text}");
    assert!(!text.contains(PASSWORD), "{text}");
}

#[rstest]
#[case::it_does_not_parse(r#"{"tool": "mqtt", "schema_version": 1, "surprise": true}"#)]
#[case::it_has_another_version(r#"{"tool": "mqtt", "schema_version": 2, "target": {}}"#)]
#[tokio::test]
async fn a_save_over_a_config_that_cannot_be_read_removes_nothing_and_warns(
    #[case] existing: &str,
) {
    let home = Home::new().await;
    home.write_config(existing);
    put(
        &home.secrets,
        "password:other.example:1883:ana",
        OTHER_PASSWORD,
    );
    let logs = LogCapture::start();

    save_with(&home.profile, &example(), &home.secrets, PASSWORD).unwrap();

    assert_eq!(
        home.secret_names(),
        [STORED_NAME, "password:other.example:1883:ana"]
    );
    let saved = std::fs::read_to_string(home.config_file()).unwrap();
    assert_eq!(saved, format!("{EXAMPLE}\n"));
    let lines = logs.at("WARN", "no stored secret was removed");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(CONFIG_FILE_NAME), "{lines:?}");
    for held in [USERNAME, PASSWORD, "surprise"] {
        assert!(logs.with(held).is_empty(), "{held}");
    }
}

#[tokio::test]
async fn an_old_password_that_cannot_be_removed_leaves_the_save_done_and_warns() {
    let home = Home::new().await;
    let (secrets, failing) = failing_secrets(None).unwrap();
    save_with(&home.profile, &example(), &secrets, PASSWORD).unwrap();
    failing.store(true, Ordering::SeqCst);
    let logs = LogCapture::start();

    save_config(
        &home.profile,
        &without_password(example()),
        &secrets,
        &nothing_given(),
    )
    .unwrap();

    let ConfigLoad::Loaded(saved) = load_config(&home.profile).await.unwrap() else {
        panic!("expected a loaded config");
    };
    assert_eq!(*saved, without_password(example()));
    let lines = logs.at("WARN", "can remain in the secrets file");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(CONFIG_FILE_NAME), "{lines:?}");
    assert!(logs.with(USERNAME).is_empty());
    assert!(logs.with(PASSWORD).is_empty());
}

/// The two brokers whose names are one when the host is not encoded.
fn clashing_pair() -> [MqttConfig; 2] {
    [
        broker("fe80::1", 1883, "2:ana"),
        broker("fe80::1:1883", 2, "ana"),
    ]
}

/// The name both brokers of [`clashing_pair`] have when the host is not encoded.
const CLASHING_NAME: &str = "password:fe80::1:1883:2:ana";

#[rstest]
#[case::ipv6("FE80::1", "password:fe80%3A%3A1:1883:ana")]
#[case::ipv6_with_a_zone("fe80::1%eth0", "password:fe80%3A%3A1%25eth0:1883:ana")]
#[case::text_like_an_encoded_host("fe80%3A%3A1", "password:fe80%253a%253a1:1883:ana")]
#[case::ipv4("192.168.1.20", "password:192.168.1.20:1883:ana")]
#[case::name("broker.example", "password:broker.example:1883:ana")]
fn the_secret_name_encodes_only_a_colon_and_a_percent_sign_of_the_host(
    #[case] host: &str,
    #[case] expected: &str,
) {
    let config = broker(host, 1883, "ana");

    assert_eq!(password_secret_name(&config.target, "ana"), expected);
}

#[tokio::test]
async fn an_ipv6_host_and_a_colon_in_the_user_name_never_share_a_password() {
    let home = Home::new().await;
    let second = home.second_profile().await;
    let [first_broker, second_broker] = clashing_pair();

    save_with(&home.profile, &first_broker, &home.secrets, PASSWORD).unwrap();
    save_with(&second, &second_broker, &home.secrets, OTHER_PASSWORD).unwrap();

    assert_eq!(
        loaded_password(&first_broker, &home.secrets).as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(
        loaded_password(&second_broker, &home.secrets).as_deref(),
        Some(OTHER_PASSWORD)
    );
}

#[tokio::test]
async fn a_host_spelled_like_an_encoded_one_finds_no_password_of_the_other() {
    let home = Home::new().await;
    save_with(
        &home.profile,
        &broker("fe80::1", 1883, "ana"),
        &home.secrets,
        PASSWORD,
    )
    .unwrap();

    let found = loaded_password(&broker("fe80%3A%3A1", 1883, "ana"), &home.secrets);

    assert_eq!(found, None);
}

#[tokio::test]
async fn a_password_under_the_unencoded_name_loads_and_survives_a_save() {
    let home = Home::new().await;
    let config = broker("fe80::1", 1883, "ana");
    put(&home.secrets, "password:fe80::1:1883:ana", PASSWORD);

    let before = loaded_password(&config, &home.secrets);
    save_config(&home.profile, &config, &home.secrets, &nothing_given()).unwrap();
    save_config(&home.profile, &config, &home.secrets, &nothing_given()).unwrap();

    assert_eq!(before.as_deref(), Some(PASSWORD));
    assert_eq!(
        loaded_password(&config, &home.secrets).as_deref(),
        Some(PASSWORD)
    );
    assert_eq!(home.secret_names(), ["password:fe80::1:1883:ana"]);
}

#[tokio::test]
async fn a_new_password_wins_over_the_one_under_the_unencoded_name() {
    let home = Home::new().await;
    let config = broker("fe80::1", 1883, "ana");
    put(&home.secrets, "password:fe80::1:1883:ana", OTHER_PASSWORD);

    save_with(&home.profile, &config, &home.secrets, PASSWORD).unwrap();

    assert_eq!(
        loaded_password(&config, &home.secrets).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test]
async fn one_of_a_clashing_pair_leaves_the_password_the_other_still_reads() {
    let home = Home::new().await;
    let [first_broker, second_broker] = clashing_pair();
    put(&home.secrets, CLASHING_NAME, OTHER_PASSWORD);
    save_with(&home.profile, &first_broker, &home.secrets, PASSWORD).unwrap();

    save_with(
        &home.profile,
        &broker("new.example", 1883, "ana"),
        &home.secrets,
        "the-new-password",
    )
    .unwrap();

    assert_eq!(
        loaded_password(&second_broker, &home.secrets).as_deref(),
        Some(OTHER_PASSWORD)
    );
    assert_eq!(
        home.secret_names(),
        [
            "password:fe80::1:1883:2:ana",
            "password:new.example:1883:ana"
        ]
    );
}

#[tokio::test]
async fn a_name_that_can_be_the_unencoded_one_of_an_ipv6_host_is_not_removed() {
    let home = Home::new().await;
    let numeric_host = broker("2001", 1883, ":5:1884:ana");
    let ipv6_host = broker("2001:1883::5", 1884, "ana");
    put(&home.secrets, "password:2001:1883::5:1884:ana", PASSWORD);
    save_config(
        &home.profile,
        &numeric_host,
        &home.secrets,
        &nothing_given(),
    )
    .unwrap();

    save_config(
        &home.profile,
        &without_password(numeric_host),
        &home.secrets,
        &nothing_given(),
    )
    .unwrap();

    assert_eq!(
        loaded_password(&ipv6_host, &home.secrets).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test]
async fn the_old_password_of_a_user_name_with_a_colon_is_removed() {
    let home = Home::new().await;
    let config = broker("broker.example", 1883, "plant:ana");
    save_with(&home.profile, &config, &home.secrets, PASSWORD).unwrap();

    save_config(
        &home.profile,
        &without_password(config),
        &home.secrets,
        &nothing_given(),
    )
    .unwrap();

    assert!(home.secret_names().is_empty());
}
