//! Resolving a command line into a run, and the headers of the runs.

use super::*;
use crate::test_fixtures::{Fixture, dry_run, environment_with, export_run, read_job};
use common_capture_store::config_file::StoredSecret;
use mqtt_core::config::{AuthConfig, TargetConfig};

fn stored_profile() -> MqttConfig {
    MqttConfig::new(TargetConfig {
        host: "broker.example".to_owned(),
        port: None,
        tls: TlsConfig::SystemRoots,
        auth: AuthConfig {
            username: Some("ana".to_owned()),
            stored: Some(StoredSecret::LocalDb),
        },
    })
}

#[tokio::test]
async fn debug_of_the_jobs_holds_neither_the_password_nor_the_message() {
    let fixture = Fixture::new();
    let read = fixture
        .read(&["mqtt", "read", "-u", "ana", "--password", PASSWORD])
        .await;
    let publish = fixture
        .publish(&[
            "mqtt",
            "publish",
            "-t",
            "a",
            "-u",
            "ana",
            "--password",
            PASSWORD,
            "-m",
            MESSAGE,
        ])
        .await;

    for shown in [format!("{read:?}"), format!("{publish:?}")] {
        assert!(!shown.contains(PASSWORD), "{shown}");
        assert!(!shown.contains(MESSAGE), "{shown}");
    }
    assert!(format!("{publish:?}").contains("message_len: 16"));
}

#[tokio::test]
async fn the_read_header_names_the_run_without_the_password() {
    let fixture = Fixture::new();
    let job = fixture
        .read(&[
            "mqtt",
            "read",
            "-H",
            "broker.example",
            "--tls",
            "-u",
            "ana",
            "--password",
            PASSWORD,
            "-t",
            "a/#",
            "-t",
            "b/+",
            "-q",
            "2",
            "--payload-only",
            "--dump-filter",
            "error",
        ])
        .await;

    let header = read_header(&job).join("\n");

    for line in [
        "Command: read",
        "Broker: broker.example:8883",
        "TLS: on (system roots)",
        "Auth: user ana, password from --password",
        "Client id: generated per connection",
        "Topics: a/#, b/+",
        "QoS: 2",
        "Text filter: contains any of error",
        "Output: payload only",
        "Disk mode: off",
        "Dump content only: false",
        "Save config: false",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
    assert!(!header.contains(PASSWORD), "{header}");
    assert!(!header.contains("config.json"), "{header}");
    assert!(!header.contains("Profile"), "{header}");
}

#[tokio::test]
async fn the_read_header_defaults_show_the_local_broker() {
    let fixture = Fixture::new();
    let job = fixture.read(&["mqtt", "read"]).await;

    let header = read_header(&job).join("\n");

    for line in [
        "Broker: localhost:1883",
        "TLS: off",
        "Auth: anonymous",
        "Topics: #",
        "QoS: 0",
        "Text filter: none",
        "Output: topic and payload",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
}

#[tokio::test]
async fn the_publish_header_names_the_run_without_the_password_or_the_message() {
    let fixture = Fixture::new();
    let job = fixture
        .publish(&[
            "mqtt",
            "publish",
            "--ca-file",
            "roots/ca.crt",
            "-u",
            "ana",
            "--password",
            PASSWORD,
            "--client-id",
            "bench-1",
            "-t",
            "home/office/temp",
            "-m",
            MESSAGE,
            "-n",
            "5",
            "--interval-ms",
            "250",
            "-q",
            "0",
            "--retain",
        ])
        .await;

    let header = publish_header(&job).join("\n");

    for line in [
        "Command: publish",
        "Broker: localhost:8883",
        "TLS: on (system roots and CA file roots/ca.crt)",
        "Auth: user ana, password from --password",
        "Client id: bench-1",
        "Topic: home/office/temp",
        "QoS: 0",
        "Retain: true",
        "Message: --message, 16 bytes",
        "Count: 5",
        "Interval: one message every 250 ms",
        "Template: no",
        "Save config: false",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
    assert!(!header.contains(PASSWORD), "{header}");
    assert!(!header.contains(MESSAGE), "{header}");
    assert!(!header.contains("config.json"), "{header}");
}

#[tokio::test]
async fn the_publish_header_defaults() {
    let fixture = Fixture::new();
    let job = fixture
        .publish(&["mqtt", "publish", "-t", "a", "-m", "x"])
        .await;

    let header = publish_header(&job).join("\n");

    for line in [
        "QoS: 1",
        "Retain: false",
        "Count: 1",
        "Interval: as fast as the broker confirms",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
}

#[tokio::test]
async fn the_auth_line_names_the_environment_as_the_password_source() {
    let fixture = Fixture::new();
    let (_, command) = fixture
        .resolve_with(&["mqtt", "read", "-u", "ana"], &environment_with(PASSWORD))
        .await;
    let job = read_job(command.unwrap());

    assert_eq!(
        auth_line(&job.config, &job.given),
        "user ana, password from MQTT_PASSWORD"
    );
}

#[tokio::test]
async fn the_flag_wins_over_the_environment_as_the_password_source() {
    let fixture = Fixture::new();
    let (_, command) = fixture
        .resolve_with(
            &["mqtt", "read", "-u", "ana", "--password", "typed"],
            &environment_with(PASSWORD),
        )
        .await;
    let job = read_job(command.unwrap());

    assert_eq!(
        auth_line(&job.config, &job.given),
        "user ana, password from --password"
    );
}

#[tokio::test]
async fn a_user_name_alone_has_no_password_source_in_the_header() {
    let fixture = Fixture::new();
    let job = fixture.read(&["mqtt", "read", "-u", "ana"]).await;

    assert_eq!(auth_line(&job.config, &job.given), "user ana");
}

#[tokio::test]
async fn a_profile_run_names_the_profile_and_the_secrets_file_in_its_header() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &stored_profile(), Some(PASSWORD))
        .await;

    let (notice, command) = fixture
        .resolve_with(
            &["mqtt", "read", "--profile", "home"],
            &Environment::default(),
        )
        .await;
    let job = read_job(command.unwrap());
    let header = read_header(&job).join("\n");

    for line in [
        "Profile: home",
        "Broker: broker.example:8883",
        "Auth: user ana, password from the secrets file",
        "config.json: used",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
    let notice = notice.unwrap();
    assert!(
        notice.starts_with(
            "Using profile home: broker.example:8883, TLS on, auth user ana (password stored)"
        ),
        "{notice}"
    );
    assert!(!notice.contains(PASSWORD), "{notice}");
}

#[tokio::test]
async fn the_dry_run_header_names_the_topic_and_the_template() {
    let fixture = Fixture::new();
    let run = dry_run(
        fixture
            .command(&[
                "mqtt",
                "publish",
                "-t",
                "demo/x",
                "--template",
                "--dry-run",
                "-n",
                "3",
                "-m",
                "{{sequence}} message-sentinel",
            ])
            .await,
    );

    let header = dry_run_header(&run).join("\n");

    for line in [
        "Command: publish --dry-run",
        "Topic: demo/x",
        "Message: --message, 29 bytes",
        "Count: 3",
        "Template: yes, 1 placeholder",
    ] {
        assert!(header.contains(line), "missing {line:?} in:\n{header}");
    }
    assert!(!header.contains(MESSAGE), "{header}");
}

#[tokio::test]
async fn the_export_header_names_the_topic_filter() {
    let fixture = Fixture::new();
    let every = export_run(fixture.command(&["mqtt", "export"]).await);
    let one = export_run(
        fixture
            .command(&["mqtt", "export", "-t", "home/+/temp"])
            .await,
    );

    let every = export_header(&every).join("\n");
    let one = export_header(&one).join("\n");

    assert!(every.contains("Command: export"), "{every}");
    assert!(every.contains("Topic filter: every topic"), "{every}");
    assert!(!every.contains("config.json"), "{every}");
    assert!(one.contains("Topic filter: home/+/temp"), "{one}");
}

#[tokio::test]
async fn the_export_header_of_a_profile_says_what_happened_to_its_config() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &stored_profile(), Some(PASSWORD))
        .await;

    let run = export_run(
        fixture
            .command(&["mqtt", "export", "--profile", "home"])
            .await,
    );
    let header = export_header(&run).join("\n");

    assert!(header.contains("Profile: home"), "{header}");
    assert!(header.contains("config.json: used"), "{header}");
}

#[tokio::test]
async fn a_header_escapes_what_the_command_line_holds() {
    let fixture = Fixture::new();
    let job = fixture
        .publish(&[
            "mqtt",
            "publish",
            "-u",
            "a\u{1b}na",
            "--client-id",
            "id\u{7}",
            "-t",
            "a/\u{1b}[31m",
            "-m",
            "x",
        ])
        .await;

    let header = publish_header(&job).join("\n");

    assert!(!header.contains('\u{1b}'), "{header:?}");
    assert!(!header.contains('\u{7}'), "{header:?}");
    assert!(header.contains("Auth: user a\\u{1b}na"), "{header}");
}

#[tokio::test]
async fn profile_list_resolves_to_the_workspace() {
    let fixture = Fixture::new();

    let command = fixture.command(&["mqtt", "profile", "list"]).await;

    match command {
        MqttCommand::ProfileList(workspace) => {
            assert_eq!(workspace.root(), fixture.workspace.path());
        }
        other => panic!("expected a profile list, got {other:?}"),
    }
}

#[tokio::test]
async fn a_profile_that_does_not_exist_says_how_to_save_it() {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "read", "--profile", "absent"])
        .await;

    assert!(error.contains("No profile named absent"), "{error}");
    assert!(error.contains("add --save-config"), "{error}");
}

#[tokio::test]
async fn an_export_of_a_profile_that_does_not_exist_offers_no_save() {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "export", "--profile", "absent"])
        .await;

    assert!(error.contains("No profile named absent"), "{error}");
    assert!(!error.contains("--save-config"), "{error}");
}

#[tokio::test]
async fn a_new_profile_resolves_when_the_run_saves_it() {
    let fixture = Fixture::new();

    let (notice, command) = fixture
        .resolve_with(
            &["mqtt", "read", "--profile", "fresh", "--save-config"],
            &Environment::default(),
        )
        .await;
    let job = read_job(command.unwrap());

    assert_eq!(notice, None);
    assert!(job.save_config);
    assert_eq!(job.home.profile_name(), Some("fresh"));
    assert_eq!(job.config_source, ConfigSource::Missing);
    assert!(read_header(&job).join("\n").contains("config.json: none"));
}

#[tokio::test]
async fn the_config_loader_refuses_a_home_that_is_not_a_profile() {
    let folder = tempfile::tempdir().unwrap();
    let home = ConfigHome::CurrentFolder(folder.path().to_path_buf());

    let error = load_profile_config(&home).await.unwrap_err();

    assert_eq!(
        error.to_string(),
        "mqtt reads a config.json only from a profile (--profile NAME)"
    );
}

#[rstest]
#[case::broken("{ this is not json")]
#[case::another_broker(
    r#"{"tool": "mqtt", "schema_version": 1, "target": {"host": "broker.example"}}"#
)]
#[tokio::test]
async fn a_config_json_in_the_run_folder_is_never_read(#[case] content: &str) {
    let fixture = Fixture::new();
    std::fs::write(fixture.folder.path().join("config.json"), content).unwrap();

    let (notice, command) = fixture
        .resolve_with(&["mqtt", "read"], &Environment::default())
        .await;
    let job = read_job(command.unwrap());

    assert_eq!(notice, None);
    assert_eq!(job.config.target.host, "localhost");
    assert_eq!(job.config_source, ConfigSource::Disabled);
    assert!(!read_header(&job).join("\n").contains("config.json"));
    assert_eq!(job.paths.base(), std::path::Path::new(".mqtt-data"));
}

#[tokio::test]
async fn a_dry_run_reads_no_config_json() {
    let fixture = Fixture::new();
    std::fs::write(
        fixture.folder.path().join("config.json"),
        "{ this is not json",
    )
    .unwrap();

    let (notice, command) = fixture
        .resolve_with(
            &[
                "mqtt",
                "publish",
                "-t",
                "a",
                "--template",
                "--dry-run",
                "-m",
                "{{sequence}}",
            ],
            &Environment::default(),
        )
        .await;

    assert_eq!(notice, None);
    assert_eq!(dry_run(command.unwrap()).job.count, 1);
}
