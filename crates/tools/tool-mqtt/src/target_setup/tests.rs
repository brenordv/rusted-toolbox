use super::*;
use crate::models::ReadJob;
use crate::test_fixtures::Fixture;
use common_capture_store::config_file::StoredSecret;
use common_capture_store::test_support::secret_names;
use mqtt_core::config::{AuthConfig, TargetConfig, TlsConfig};
use rstest::rstest;

const PASSWORD: &str = "password-sentinel";
const PLAINTEXT_NOTICE: &str = "The password is sent without TLS to";

/// Prepares the target of `job`; returns the result and what went to stderr.
async fn prepare(job: &ReadJob) -> (anyhow::Result<BrokerTarget>, String) {
    let mut renderer = Renderer::new(Vec::new(), Vec::new(), false, 120);
    let target = prepare_target(
        &TargetSetup {
            config: &job.config,
            given: &job.given,
            client_id: job.client_id.as_deref(),
            paths: &job.paths,
            save_config: job.save_config,
            home: &job.home,
        },
        &mut renderer,
    )
    .await;
    let (_, stderr) = renderer.into_parts();
    (target, String::from_utf8(stderr).unwrap())
}

fn stored_profile() -> MqttConfig {
    MqttConfig::new(TargetConfig {
        host: "127.0.0.1".to_owned(),
        port: None,
        tls: TlsConfig::Off,
        auth: AuthConfig {
            username: Some("ana".to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
    })
}

#[tokio::test]
async fn a_password_to_another_machine_without_tls_gets_the_notice() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&[
            "mqtt",
            "read",
            "-H",
            "broker.example",
            "-u",
            "ana",
            "--password",
            PASSWORD,
        ])
        .await;

    let (target, stderr) = prepare(&job).await;

    assert!(target.is_ok());
    assert!(
        stderr.contains(
            "The password is sent without TLS to broker.example; anyone on the network path \
             can read it. Add --tls if the broker offers it."
        ),
        "{stderr}"
    );
    assert_eq!(stderr.matches(PLAINTEXT_NOTICE).count(), 1, "{stderr}");
    assert!(!stderr.contains(PASSWORD), "{stderr}");
}

#[rstest]
#[case::localhost(&["-H", "localhost", "-u", "ana", "--password", PASSWORD])]
#[case::a_loopback_address(&["-H", "127.0.0.2", "-u", "ana", "--password", PASSWORD])]
#[case::the_ipv6_loopback(&["-H", "::1", "-u", "ana", "--password", PASSWORD])]
#[case::no_password(&["-H", "broker.example", "-u", "ana"])]
#[case::tls_on(&["-H", "broker.example", "--tls", "-u", "ana", "--password", PASSWORD])]
#[tokio::test]
async fn a_password_that_stays_protected_gets_no_notice(#[case] flags: &[&str]) {
    let fixture = Fixture::new();
    let mut argv = vec!["mqtt", "read"];
    argv.extend(flags);
    let job = fixture.read(&argv).await;

    let (target, stderr) = prepare(&job).await;

    assert!(target.is_ok());
    assert!(!stderr.contains(PLAINTEXT_NOTICE), "{stderr}");
}

#[tokio::test]
async fn the_plaintext_notice_escapes_the_host() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&[
            "mqtt",
            "read",
            "-H",
            "bro\u{1b}ker",
            "-u",
            "ana",
            "--password",
            PASSWORD,
        ])
        .await;

    let (_, stderr) = prepare(&job).await;

    assert!(stderr.contains("bro\\u{1b}ker"), "{stderr:?}");
}

#[tokio::test]
async fn a_run_that_saves_nothing_and_needs_no_stored_password_opens_no_secrets_file() {
    let fixture = Fixture::new();
    let data = fixture.folder.path().join("data");
    let argv = [
        "mqtt",
        "read",
        "-u",
        "ana",
        "--password",
        PASSWORD,
        "-b",
        data.to_str().unwrap(),
    ];
    let job = fixture.read(&argv).await;

    let (target, stderr) = prepare(&job).await;

    let target = target.unwrap();
    assert!(target.has_password());
    assert_eq!(job.paths.base(), data.as_path());
    assert!(!data.exists());
    assert!(!stderr.contains("Saved"), "{stderr}");
}

#[tokio::test]
async fn a_typed_client_id_reaches_the_target() {
    let fixture = Fixture::new();
    let typed = fixture.read(&["mqtt", "read", "--client-id", "x"]).await;
    let generated = fixture.read(&["mqtt", "read"]).await;

    let typed = prepare(&typed).await.0.unwrap();
    let generated = prepare(&generated).await.0.unwrap();

    assert_eq!(typed.client_id(), "x");
    assert_eq!(typed.client_id_source(), "typed");
    assert_eq!(generated.client_id_source(), "generated");
}

#[tokio::test]
async fn saving_writes_the_profile_and_stores_the_password_under_the_brokers_name() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&[
            "mqtt",
            "read",
            "--profile",
            "bench",
            "--save-config",
            "-H",
            "127.0.0.1",
            "-u",
            "ana",
            "--password",
            PASSWORD,
            "--client-id",
            "client-sentinel",
            "-t",
            "a/#",
        ])
        .await;

    let (target, stderr) = prepare(&job).await;

    assert!(target.unwrap().has_password());
    let saved = std::fs::read_to_string(job.home.dir().join("config.json")).unwrap();
    assert!(saved.contains("\"host\": \"127.0.0.1\""), "{saved}");
    assert!(saved.contains("\"a/#\""), "{saved}");
    assert!(saved.contains("local-db"), "{saved}");
    assert!(!saved.contains(PASSWORD), "{saved}");
    assert!(!saved.contains("client"), "{saved}");
    let secrets = SecretsStore::open(&job.paths, &MQTT_TOOL).unwrap();
    assert_eq!(
        secret_names(&secrets).unwrap(),
        ["password:127.0.0.1:1883:ana"]
    );
    let secrets_file = job.paths.secrets_db(&MQTT_TOOL).display().to_string();
    assert!(
        stderr.contains(&format!(
            "Saved profile bench; the password is stored in '{secrets_file}' (not encrypted)"
        )),
        "{stderr}"
    );
    assert!(!stderr.contains(PASSWORD), "{stderr}");
}

#[tokio::test]
async fn saving_without_a_password_names_no_secrets_file() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&["mqtt", "read", "--profile", "bench", "--save-config"])
        .await;

    let (target, stderr) = prepare(&job).await;

    assert!(target.is_ok());
    assert!(stderr.contains("Saved profile bench"), "{stderr}");
    assert!(!stderr.contains("stored in"), "{stderr}");
    assert!(job.home.dir().join("config.json").is_file());
}

#[tokio::test]
async fn a_later_run_of_the_profile_takes_the_stored_password() {
    let fixture = Fixture::new();
    fixture
        .save_profile("bench", &stored_profile(), Some(PASSWORD))
        .await;
    let job = fixture.read(&["mqtt", "read", "--profile", "bench"]).await;

    let (target, stderr) = prepare(&job).await;

    let target = target.unwrap();
    assert_eq!(target.username(), Some("ana"));
    assert!(target.has_password());
    assert!(!stderr.contains("Saved"), "{stderr}");
}

#[tokio::test]
async fn a_stored_mark_without_a_stored_password_fails_naming_how_to_give_one() {
    let fixture = Fixture::new();
    let profile = fixture
        .save_profile("bench", &stored_profile(), Some(PASSWORD))
        .await;
    let mut moved = stored_profile();
    moved.target.host = "127.0.0.2".to_owned();
    std::fs::write(
        profile.dir().join("config.json"),
        std::fs::read_to_string(profile.dir().join("config.json"))
            .unwrap()
            .replace("127.0.0.1", "127.0.0.2"),
    )
    .unwrap();
    let job = fixture.read(&["mqtt", "read", "--profile", "bench"]).await;
    assert_eq!(job.config.target, moved.target);

    let (target, _) = prepare(&job).await;

    let error = format!("{:#}", target.unwrap_err());
    assert!(
        error.starts_with("The profile says a password is stored for this broker and user name"),
        "{error}"
    );
}

#[tokio::test]
async fn saving_needs_a_profile_home() {
    let fixture = Fixture::new();
    let data = fixture.folder.path().join("data");
    let mut job = fixture
        .read(&["mqtt", "read", "-b", data.to_str().unwrap()])
        .await;
    job.save_config = true;

    let (target, _) = prepare(&job).await;

    assert_eq!(
        target.unwrap_err().to_string(),
        "--save-config needs --profile NAME"
    );
    assert!(!job.home.dir().join("config.json").exists());
    assert!(!data.exists());
}

#[tokio::test]
async fn a_value_the_broker_target_refuses_fails_the_run() {
    let fixture = Fixture::new();
    let job = fixture.read(&["mqtt", "read", "--client-id", ""]).await;

    let (target, _) = prepare(&job).await;

    assert_eq!(target.unwrap_err().to_string(), "The client id is empty");
}

#[tokio::test]
async fn a_ca_file_that_does_not_exist_fails_the_run() {
    let fixture = Fixture::new();
    let absent = fixture.folder.path().join("absent.crt");
    let job = fixture
        .read(&["mqtt", "read", "--ca-file", absent.to_str().unwrap()])
        .await;

    let (target, _) = prepare(&job).await;

    let error = format!("{:#}", target.unwrap_err());
    assert!(error.starts_with("Cannot open the CA file"), "{error}");
}

#[tokio::test]
async fn saving_with_a_ca_file_that_does_not_exist_fails_and_saves_nothing() {
    let fixture = Fixture::new();
    let absent = fixture.folder.path().join("absent.crt");
    let job = fixture
        .read(&[
            "mqtt",
            "read",
            "--profile",
            "bench",
            "--save-config",
            "-u",
            "ana",
            "--password",
            PASSWORD,
            "--ca-file",
            absent.to_str().unwrap(),
        ])
        .await;

    let (target, stderr) = prepare(&job).await;

    let error = format!("{:#}", target.unwrap_err());
    assert!(error.starts_with("Cannot open the CA file"), "{error}");
    assert!(!stderr.contains("Saved"), "{stderr}");
    assert!(!job.home.dir().join("config.json").exists());
    let secrets = SecretsStore::open(&job.paths, &MQTT_TOOL).unwrap();
    assert!(secret_names(&secrets).unwrap().is_empty());
}

#[tokio::test]
async fn the_saved_notice_escapes_the_profile_name() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&["mqtt", "read", "--profile", "bench", "--save-config"])
        .await;
    let ConfigHome::Profile(profile) = &job.home else {
        panic!("expected a profile home");
    };

    let notice = saved_notice(&job.config, &job.given, &job.paths, profile);

    assert_eq!(notice, "Saved profile bench");
}
