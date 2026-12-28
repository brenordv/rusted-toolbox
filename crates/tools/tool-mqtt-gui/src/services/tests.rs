use super::*;
use crate::form::{ConnectForm, relative_ca_file};
use crate::state::Effect;
use crate::tasks::new_slot;
use crate::test_harness::builders::{
    HOME_BROKER, HOME_USER, compose, containing, home_config, profile_name, publish, start_publish,
    state,
};
use common_capture_store::config_file::CONFIG_FILE_NAME;
use common_capture_store::export::{ExportFormat, ExportOptions};
use common_capture_store::search::SearchQuery;
use common_gui_capture::bridge::test_support::recorded_session;
use common_gui_capture::store_slot::ArchiveAccess;
use mqtt_core::config::{TlsConfig, password_secret_name};
use mqtt_core::models::ReceivedMessage;
use mqtt_core::session::{MessageSink, SessionCommand};
use mqtt_core::storage::archive::DEFAULT_DATA_FOLDER;
use rstest::rstest;
use rune::{App, AppSpec};
use std::path::Path;
use tempfile::TempDir;

const PASSWORD: &str = "marker-7";
/// How long a test waits for what a service does in the background.
const ANSWER_BOUND: Duration = Duration::from_secs(20);

fn secret(text: &str) -> SecretString {
    SecretString::from(text.to_owned())
}

fn typed() -> SensitiveValues {
    SensitiveValues {
        password: Some((secret(PASSWORD), PasswordSource::Typed)),
    }
}

fn connect_request(config: MqttConfig, given: SensitiveValues, root: &TempDir) -> ConnectRequest {
    ConnectRequest {
        config: Arc::new(config),
        given,
        paths: DataPaths::new(root.path().join("data")),
    }
}

/// Stores `password` for the broker and user name of `config` in the secrets file of `paths`.
fn store_password(paths: &DataPaths, config: &MqttConfig, password: &str) {
    let username = config.target.auth.username.clone().unwrap();
    open_secrets(paths, &MQTT_TOOL, |secrets| {
        secrets.put(
            &password_secret_name(&config.target, &username),
            &secret(password),
        )
    })
    .unwrap();
}

/// The password stored for the broker and user name of `config` in the secrets file of `paths`.
fn stored_password(paths: &DataPaths, config: &MqttConfig) -> Option<String> {
    let username = config.target.auth.username.clone().unwrap();
    open_secrets(paths, &MQTT_TOOL, |secrets| {
        secrets.get(&password_secret_name(&config.target, &username))
    })
    .unwrap()
    .map(|password| password.expose().to_owned())
}

/// [`home_config`] at an IPv6 address, and a secrets file in `paths` that holds `password` for it
/// under the name that writes the address as it is.
fn ipv6_with_an_unencoded_name(paths: &DataPaths, password: &str) -> MqttConfig {
    let mut config = home_config();
    config.target.host = "fe80::1".to_owned();
    let name = format!("password:fe80::1:1883:{HOME_USER}");
    open_secrets(paths, &MQTT_TOOL, |secrets| {
        secrets.put(&name, &secret(password))
    })
    .unwrap();
    config
}

// Preparing a session.

#[tokio::test]
async fn a_typed_password_connects_without_the_secrets_file() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), typed(), &root);

    let target = target_input(&request).await.unwrap();

    assert_eq!(
        target.password.as_ref().map(SecretString::expose),
        Some(PASSWORD)
    );
    assert!(!request.paths.secrets_db(&MQTT_TOOL).exists());
}

#[tokio::test]
async fn a_stored_password_is_read_for_its_broker_and_user_name() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), SensitiveValues::default(), &root);
    store_password(&request.paths, &request.config, "stored-7");

    let target = target_input(&request).await.unwrap();

    assert_eq!(
        target.password.as_ref().map(SecretString::expose),
        Some("stored-7")
    );
}

#[tokio::test]
async fn a_stored_password_with_no_secrets_file_asks_for_it_and_creates_no_file() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), SensitiveValues::default(), &root);

    let error = target_input(&request).await.unwrap_err();

    assert_eq!(format!("{error:#}"), NO_STORED_PASSWORD);
    assert!(!request.paths.secrets_db(&MQTT_TOOL).exists());
}

#[tokio::test]
async fn a_password_stored_for_another_broker_is_not_used() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), SensitiveValues::default(), &root);
    let mut other = home_config();
    other.target.host = "other.example".to_owned();
    store_password(&request.paths, &other, "stored-7");

    let error = target_input(&request).await.unwrap_err();

    assert_eq!(format!("{error:#}"), NO_STORED_PASSWORD);
}

/// A session and a publish both read the password through `target_input`.
#[tokio::test]
async fn a_password_stored_under_the_unencoded_name_of_its_host_is_read() {
    let root = tempfile::tempdir().unwrap();
    let paths = DataPaths::new(root.path().join("data"));
    let config = ipv6_with_an_unencoded_name(&paths, "stored-7");
    let request = connect_request(config, SensitiveValues::default(), &root);

    let target = target_input(&request).await.unwrap();

    assert_eq!(
        target.password.as_ref().map(SecretString::expose),
        Some("stored-7")
    );
}

#[tokio::test]
async fn the_parts_of_a_session_carry_the_form() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), typed(), &root);
    let slot = new_slot(request.paths.clone());

    let (config, _sink) = session_parts(&request, &slot).await.unwrap();

    assert_eq!(config.subscriptions.len(), 2);
    assert_eq!(config.target.address(), "broker.example:1883");
    assert_eq!(config.target.auth_label(), "user name and password");
}

#[tokio::test]
async fn a_folder_that_is_not_a_data_folder_stops_the_connect() {
    let root = tempfile::tempdir().unwrap();
    let request = connect_request(home_config(), typed(), &root);
    std::fs::create_dir_all(request.paths.base()).unwrap();
    std::fs::write(request.paths.base().join("notes.txt"), "not mqtt's").unwrap();
    let slot = new_slot(request.paths.clone());

    let error = session_parts(&request, &slot).await.err().unwrap();

    assert!(
        format!("{error:#}").contains("is not an mqtt data folder"),
        "{error:#}"
    );
}

#[tokio::test]
async fn a_ca_file_that_is_gone_stops_the_connect() {
    let root = tempfile::tempdir().unwrap();
    let mut config = home_config();
    config.target.tls = TlsConfig::CaFile {
        path: root.path().join("ca.crt").display().to_string(),
    };
    let request = connect_request(config, typed(), &root);
    let slot = new_slot(request.paths.clone());

    let error = session_parts(&request, &slot).await.err().unwrap();

    assert!(format!("{error:#}").contains("ca.crt"), "{error:#}");
}

// A running session.

/// The services of an app that never runs, over an archive under `root`.
fn services(root: &TempDir) -> ProdServices {
    let spec = AppSpec::new("test", (10.0, 10.0), AppState::detached, crate::views::view);
    ProdServices {
        handle: App::new(spec).handle(),
        rt: Handle::current(),
        slot: Arc::new(new_slot(DataPaths::new(root.path().join("data")))),
    }
}

#[tokio::test]
async fn new_rules_reach_the_sink_and_the_engine_of_the_session() {
    let root = tempfile::tempdir().unwrap();
    let (session, mut commands, sink_got) = recorded_session(1, &Handle::current());

    services(&root).update_filters(&session, containing(&["kitchen"]));

    assert_eq!(*sink_got.lock().unwrap(), [containing(&["kitchen"])]);
    let command = commands.try_recv().unwrap();
    assert!(
        matches!(&command, SessionCommand::UpdateFilters(filters) if *filters == containing(&["kitchen"])),
        "{command:?}"
    );
}

#[tokio::test]
async fn a_stop_reaches_the_engine_of_the_session() {
    let root = tempfile::tempdir().unwrap();
    let (session, mut commands, _) = recorded_session(1, &Handle::current());

    services(&root).stop_session(&session);

    let command = commands.try_recv().unwrap();
    assert!(matches!(command, SessionCommand::Stop), "{command:?}");
}

#[tokio::test]
async fn a_publish_opens_a_connection_to_its_broker() {
    let root = tempfile::tempdir().unwrap();
    let broker = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    s.form.host.replace_text("127.0.0.1");
    let port = broker.local_addr().unwrap().port();
    s.form.port.replace_text(port.to_string());

    services(&root).publish(start_publish(&mut s));

    let connected = tokio::time::timeout(ANSWER_BOUND, broker.accept()).await;
    assert!(connected.is_ok_and(|accepted| accepted.is_ok()));
}

// Exporting one message.

/// Exports the message at `key` as json with metadata, from an archive under `root` whose one
/// message, the first of `home/door`, is six bytes that are not text.
async fn exported(root: &TempDir, key: (&str, i64), destination: &Path) -> anyhow::Result<()> {
    let request = connect_request(home_config(), typed(), root);
    let slot = new_slot(request.paths.clone());
    let (_, sink) = session_parts(&request, &slot).await.unwrap();
    let received = ReceivedMessage::from_publish(publish("home/door", b"\xff\xfeopen"), Utc::now());
    sink.store(received).await.unwrap();
    let archive = slot.acquire(&request.paths).await.unwrap();
    let options = json_into(root.path());
    archive.export_one(&(key.0.to_owned(), key.1), &options, destination)
}

/// Json with metadata, one file for each message, under `folder`.
fn json_into(folder: &Path) -> ExportOptions {
    ExportOptions {
        format: ExportFormat::Json,
        include_metadata: true,
        condense_output: false,
        use_local_time: false,
        export_folder: folder.to_owned(),
        skip_already_exported: false,
    }
}

#[tokio::test]
async fn a_bulk_export_writes_into_its_folder() {
    let root = tempfile::tempdir().unwrap();
    let services = services(&root);
    let connect = connect_request(home_config(), typed(), &root);
    let (_, sink) = session_parts(&connect, &services.slot).await.unwrap();
    let received = ReceivedMessage::from_publish(publish("home/door", b"open"), Utc::now());
    sink.store(received).await.unwrap();
    let folder = root.path().join("export");

    services.bulk_export(BulkRequest {
        export: 1,
        query: SearchQuery::default(),
        also: None,
        options: json_into(&folder),
        cancel: Arc::default(),
        paths: connect.paths,
    });

    let written = async {
        while !std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_some()) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(tokio::time::timeout(ANSWER_BOUND, written).await.is_ok());
}

#[tokio::test]
async fn an_exported_message_keeps_the_bytes_that_are_not_text() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("one.json");

    let result = exported(&root, ("home/door", 1), &file).await;

    let written = std::fs::read_to_string(&file).unwrap();
    assert!(result.is_ok(), "{result:?}");
    assert!(written.contains("//5vcGVu"), "{written}");
}

#[tokio::test]
async fn a_message_the_archive_does_not_hold_is_not_exported() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("one.json");

    let error = exported(&root, ("home/door", 2), &file).await.unwrap_err();

    assert!(
        format!("{error:#}").starts_with("No message is stored at"),
        "{error:#}"
    );
    assert!(!file.exists());
}

#[test]
fn debug_of_the_requests_shows_no_password() {
    let root = tempfile::tempdir().unwrap();
    let connect = connect_request(home_config(), typed(), &root);
    let create = create_request(&Workspace::at(root.path().to_owned()), typed(), None);

    let shown = format!("{connect:?} {create:?}");

    assert!(!shown.contains(PASSWORD), "{shown}");
}

/// What `answer` gives without its request.
fn loaded(answer: Input) -> Result<ConfigLoad<MqttConfig>, String> {
    match answer {
        Input::ProfileLoaded { request: 3, result } => result,
        other => panic!("expected the answer to load 3, got {other:?}"),
    }
}

/// Writes `text` as `config.json` in `dir`, creating `dir`.
fn write_config(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(CONFIG_FILE_NAME), text).unwrap();
}

const LAUNCH_CONFIG: &str =
    r#"{"tool":"mqtt","schema_version":1,"target":{"host":"launch.example"}}"#;

// Listing and opening profiles.

#[tokio::test]
async fn listing_a_workspace_answers_its_profiles_for_the_request() {
    let root = tempfile::tempdir().unwrap();
    write_config(&root.path().join("home-lab"), LAUNCH_CONFIG);

    let answer = listed_profiles(4, Workspace::at(root.path().to_owned())).await;

    let Input::ProfilesListed {
        request: 4,
        result: Ok(entries),
    } = answer
    else {
        panic!("expected the listing for request 4, got {answer:?}");
    };
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].profile.name(), "home-lab");
}

#[tokio::test]
async fn a_workspace_that_cannot_be_listed_answers_why() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("not-a-folder");
    std::fs::write(&file, "x").unwrap();

    let answer = listed_profiles(2, Workspace::at(file)).await;

    let Input::ProfilesListed {
        request: 2,
        result: Err(text),
    } = answer
    else {
        panic!("expected a failed listing, got {answer:?}");
    };
    assert!(text.starts_with("Failed to list the workspace"), "{text}");
}

#[tokio::test]
async fn no_profile_gives_the_defaults_whatever_the_launch_folder_holds() {
    let root = tempfile::tempdir().unwrap();
    write_config(root.path(), LAUNCH_CONFIG);

    let result = loaded(loaded_profile(3, ConfigHome::CurrentFolder(root.path().to_owned())).await);

    let Ok(ConfigLoad::Loaded(config)) = result else {
        panic!("expected the defaults, got {result:?}");
    };
    assert_eq!(*config, MqttConfig::defaults());
}

/// The home of a profile `home-broker` in a workspace under `root`.
async fn home_in(root: &TempDir) -> ConfigHome {
    let workspace = Workspace::at(root.path().to_owned());
    ConfigHome::Profile(workspace.profile(&profile_name(HOME_BROKER)).await.unwrap())
}

#[tokio::test]
async fn opening_a_profile_answers_its_config() {
    let root = tempfile::tempdir().unwrap();
    write_config(&root.path().join(HOME_BROKER), LAUNCH_CONFIG);

    let result = loaded(loaded_profile(3, home_in(&root).await).await);

    let Ok(ConfigLoad::Loaded(config)) = result else {
        panic!("expected the profile's config, got {result:?}");
    };
    assert_eq!(config.target.host, "launch.example");
}

#[tokio::test]
async fn a_profile_with_no_config_or_another_tools_answers_so() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(HOME_BROKER)).unwrap();
    let missing = loaded(loaded_profile(3, home_in(&root).await).await);
    write_config(&root.path().join(HOME_BROKER), r#"{"tool":"eh"}"#);

    let foreign = loaded(loaded_profile(3, home_in(&root).await).await);

    assert!(matches!(missing, Ok(ConfigLoad::Missing)), "{missing:?}");
    assert!(matches!(foreign, Ok(ConfigLoad::Foreign)), "{foreign:?}");
}

#[tokio::test]
async fn a_broken_profile_answers_why_without_its_values() {
    let root = tempfile::tempdir().unwrap();
    write_config(
        &root.path().join(HOME_BROKER),
        r#"{"tool":"mqtt","schema_version":1,"target":{"host":"x","auth":{"stored":"marker-7"}}}"#,
    );

    let text = loaded(loaded_profile(3, home_in(&root).await).await).unwrap_err();

    assert!(
        text.contains("is an mqtt config, but it is not valid"),
        "{text}"
    );
    assert!(!text.contains(PASSWORD), "{text}");
}

// Saving the open profile.

/// The save of [`home_config`] with `given` into a profile folder under `root`.
async fn save_request(root: &TempDir, given: SensitiveValues) -> SaveRequest {
    std::fs::create_dir_all(root.path().join(HOME_BROKER)).unwrap();
    let home = home_in(root).await;
    let paths = home.data_paths(DEFAULT_DATA_FOLDER);
    let ConfigHome::Profile(profile) = home else {
        panic!("a profile home");
    };
    SaveRequest {
        config: home_config(),
        given,
        profile,
        paths,
    }
}

fn saved(answer: Input) -> Result<(), String> {
    match answer {
        Input::ConfigSaved(result) => result,
        other => panic!("expected the answer to a save, got {other:?}"),
    }
}

#[tokio::test]
async fn saving_a_profile_writes_its_config_and_the_typed_password() {
    let root = tempfile::tempdir().unwrap();
    let request = save_request(&root, typed()).await;
    let paths = request.paths.clone();

    let result = saved(saved_config(request).await);

    let config = std::fs::read_to_string(root.path().join(HOME_BROKER).join(CONFIG_FILE_NAME));
    let config = config.unwrap();
    assert_eq!(result, Ok(()));
    assert!(config.contains("broker.example"), "{config}");
    assert!(!config.contains(PASSWORD), "{config}");
    assert_eq!(
        stored_password(&paths, &home_config()).as_deref(),
        Some(PASSWORD)
    );
}

#[tokio::test]
async fn saving_over_another_tools_config_answers_why_and_keeps_it() {
    let root = tempfile::tempdir().unwrap();
    write_config(&root.path().join(HOME_BROKER), r#"{"tool":"eh"}"#);

    let result = saved(saved_config(save_request(&root, typed()).await).await);

    let kept = std::fs::read_to_string(root.path().join(HOME_BROKER).join(CONFIG_FILE_NAME));
    assert!(result.is_err());
    assert_eq!(kept.unwrap(), r#"{"tool":"eh"}"#);
}

// Save as profile.

fn create_request(
    workspace: &Workspace,
    given: SensitiveValues,
    stored_from: Option<DataPaths>,
) -> CreateRequest {
    CreateRequest {
        request: 6,
        workspace: workspace.clone(),
        name: profile_name("second"),
        config: home_config(),
        given,
        stored_from,
    }
}

fn created(answer: Input) -> Result<Profile, String> {
    match answer {
        Input::ProfileCreated { request: 6, result } => result,
        other => panic!("expected the answer to create 6, got {other:?}"),
    }
}

/// The data folder of the created profile.
fn new_paths(workspace: &Workspace) -> DataPaths {
    DataPaths::new(workspace.root().join("second").join(DEFAULT_DATA_FOLDER))
}

#[tokio::test]
async fn a_created_profile_holds_the_typed_values_and_lists_ready() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));

    let answer = created_profile(create_request(&workspace, typed(), None)).await;

    let profile = created(answer).unwrap();
    assert_eq!(profile.dir(), workspace.root().join("second"));
    assert_eq!(
        stored_password(&new_paths(&workspace), &home_config()).as_deref(),
        Some(PASSWORD)
    );
    let entries = workspace.list::<MqttConfig>().await.unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].state.is_ready());
}

#[tokio::test]
async fn a_second_create_of_the_name_fails_and_keeps_the_first() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    created(created_profile(create_request(&workspace, typed(), None)).await).unwrap();
    let config = workspace.root().join("second").join(CONFIG_FILE_NAME);
    let before = std::fs::read(&config).unwrap();

    let answer = created_profile(create_request(&workspace, typed(), None)).await;

    let text = created(answer).unwrap_err();
    assert!(
        text.starts_with("A profile named second already exists"),
        "{text}"
    );
    assert_eq!(std::fs::read(&config).unwrap(), before);
}

#[rstest]
#[case::parent("../elsewhere")]
#[case::absolute("/elsewhere")]
#[tokio::test]
async fn a_new_profile_keeps_its_data_folder_inside_its_folder(#[case] folder: &str) {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    let mut request = create_request(&workspace, typed(), None);
    request.config.storage.base_data_folder = folder.to_owned();

    let text = created(created_profile(request).await).unwrap_err();

    assert!(text.contains("is not a plain relative folder"), "{text}");
    assert!(!workspace.root().exists());
}

#[tokio::test]
async fn a_stored_password_is_copied_into_the_new_profile_and_stays_in_the_old_one() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    let source = DataPaths::new(root.path().join("source"));
    store_password(&source, &home_config(), "stored-7");

    let answer = created_profile(create_request(
        &workspace,
        SensitiveValues::default(),
        Some(source.clone()),
    ))
    .await;

    created(answer).unwrap();
    for paths in [new_paths(&workspace), source] {
        assert_eq!(
            stored_password(&paths, &home_config()).as_deref(),
            Some("stored-7")
        );
    }
}

#[tokio::test]
async fn a_password_under_the_unencoded_name_of_its_host_goes_into_the_new_profile() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    let source = DataPaths::new(root.path().join("source"));
    let config = ipv6_with_an_unencoded_name(&source, "stored-7");
    let request = CreateRequest {
        config: config.clone(),
        ..create_request(&workspace, SensitiveValues::default(), Some(source))
    };

    let answer = created_profile(request).await;

    created(answer).unwrap();
    assert_eq!(
        stored_password(&new_paths(&workspace), &config).as_deref(),
        Some("stored-7")
    );
}

#[tokio::test]
async fn a_source_without_the_password_makes_no_profile() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    let no_file = DataPaths::new(root.path().join("no-file"));
    let no_name = DataPaths::new(root.path().join("no-name"));
    open_secrets(&no_name, &MQTT_TOOL, |_| Ok(())).unwrap();

    for source in [no_file.clone(), no_name] {
        let request = create_request(&workspace, SensitiveValues::default(), Some(source));

        let text = created(created_profile(request).await).unwrap_err();

        assert_eq!(text, NO_STORED_PASSWORD);
    }
    assert!(!no_file.secrets_db(&MQTT_TOOL).exists());
    assert!(!workspace.root().join("second").exists());
}

/// The one effect of `effects` that `pick` takes.
fn only<T>(effects: Vec<Effect>, pick: impl FnMut(Effect) -> Option<T>) -> T {
    let found: Vec<T> = effects.into_iter().filter_map(pick).collect();
    let Ok([one]) = <[T; 1]>::try_from(found) else {
        panic!("expected exactly one such effect");
    };
    one
}

#[tokio::test]
async fn save_profile_leaves_a_stored_password_the_next_connect_finds() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Workspace::at(root.path().join("workspace"));
    created(created_profile(create_request(&workspace, typed(), None)).await).unwrap();
    let mut s = state();
    s.set_launch(root.path().to_owned(), Ok(workspace.clone()));
    let home = ConfigHome::Profile(workspace.profile(&profile_name("second")).await.unwrap());
    let (request, home) = only(
        s.apply(Input::ProfilePicked(home)).effects,
        |effect| match effect {
            Effect::LoadProfile { request, home } => Some((request, home)),
            _ => None,
        },
    );
    s.apply(loaded_profile(request, home).await);
    s.form.qos = 2;
    let save = only(s.apply(Input::SavePressed).effects, |effect| match effect {
        Effect::SaveConfig(save) => Some(save),
        _ => None,
    });
    s.apply(saved_config(save).await);
    let connect = only(
        s.apply(Input::ConnectPressed).effects,
        |effect| match effect {
            Effect::PrepareSession { request, .. } => Some(request),
            _ => None,
        },
    );

    let target = target_input(&connect).await.unwrap();

    assert!(s.form.password_is_stored());
    assert_eq!(connect.config.read.qos, 2);
    assert_eq!(
        target.password.as_ref().map(SecretString::expose),
        Some(PASSWORD)
    );
}

#[tokio::test]
async fn a_ca_file_saved_relative_to_its_profile_loads_from_there() {
    let root = tempfile::tempdir().unwrap();
    let mut request = save_request(&root, typed()).await;
    let ca = root.path().join(HOME_BROKER).join("ca.crt");
    request.config.target.tls = TlsConfig::CaFile {
        path: ca.display().to_string(),
    };
    relative_ca_file(&mut request.config, &root.path().join(HOME_BROKER));
    saved(saved_config(request).await).unwrap();

    let home = home_in(&root).await;
    let result = loaded(loaded_profile(3, home.clone()).await);

    let Ok(ConfigLoad::Loaded(config)) = result else {
        panic!("expected the profile's config, got {result:?}");
    };
    let expected = TlsConfig::CaFile {
        path: "ca.crt".to_owned(),
    };
    assert_eq!(config.target.tls, expected);
    assert_eq!(
        ConnectForm::from_config(&config, &home).ca_file,
        Some(ca.display().to_string())
    );
}
