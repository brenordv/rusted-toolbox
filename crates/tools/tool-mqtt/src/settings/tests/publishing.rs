//! The publish, dry-run, and export runs a command line resolves to.

use super::*;
use crate::cli_utils::{Commands, try_parse_from};
use crate::test_fixtures::{dry_run, export_run};
use std::path::Path;

#[tokio::test]
async fn a_publish_without_flags_uses_the_defaults() {
    let fixture = Fixture::new();

    let job = fixture
        .publish(&["mqtt", "publish", "-t", "home/office/temp", "-m", "21.5"])
        .await;

    assert_eq!(job.config, MqttConfig::defaults());
    assert_eq!(job.topic.as_str(), "home/office/temp");
    assert_eq!(job.qos, Qos::AtLeastOnce);
    assert!(!job.retain);
    assert_eq!(job.count, 1);
    assert_eq!(job.pacing, Pacing::batched());
    assert_eq!(job.message_len, 4);
    assert_eq!(job.body_source, BodySource::Inline);
    assert_eq!(job.template_line, "no");
    assert!(job.template_notices.is_empty());
    assert_eq!(job.paths.base(), Path::new(".mqtt-data"));
}

#[tokio::test]
async fn a_publish_takes_its_count_pacing_qos_and_data_folder_from_the_flags() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "-m",
        "x",
        "-n",
        "7",
        "--interval-ms",
        "250",
        "-q",
        "2",
        "--retain",
        "-b",
        "elsewhere",
    ];

    let job = fixture.publish(&argv).await;

    assert_eq!(job.count, 7);
    assert_eq!(job.pacing.get(), Some(Duration::from_millis(250)));
    assert_eq!(job.qos, Qos::ExactlyOnce);
    assert!(job.retain);
    assert_eq!(job.config.storage.base_data_folder, "elsewhere");
    assert_eq!(job.paths.base(), Path::new("elsewhere"));
}

#[tokio::test]
async fn a_publish_of_a_profile_keeps_the_settings_a_publish_does_not_use() {
    let fixture = Fixture::new();
    let config = profile_config(Some("ana"), false);
    fixture.save_profile("home", &config, None).await;
    let argv = [
        "mqtt",
        "publish",
        "--profile",
        "home",
        "-p",
        "2883",
        "-q",
        "0",
        "-t",
        "a",
        "-m",
        "x",
    ];

    let job = fixture.publish(&argv).await;

    assert_eq!(job.config.target.port, Some(2883));
    assert_eq!(job.config.read, config.read);
    assert_eq!(job.config.storage, config.storage);
    assert_eq!(job.qos, Qos::AtMostOnce);
}

#[tokio::test]
async fn a_publish_to_another_host_has_no_stored_password() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &profile_config(Some("ana"), true), Some(PASSWORD))
        .await;
    let argv = [
        "mqtt",
        "publish",
        "--profile",
        "home",
        "-H",
        "other.example",
        "-t",
        "a",
        "-m",
        "x",
    ];

    let job = fixture.publish(&argv).await;

    assert_eq!(job.config.target.auth.stored, None);
}

#[rstest]
#[case::a_wildcard("a/+", "--topic: The topic must not contain the wildcards + or #")]
#[case::empty("", "--topic: The topic is empty")]
#[tokio::test]
async fn a_publish_topic_that_breaks_its_rule_is_refused(
    #[case] topic: &str,
    #[case] expected: &str,
) {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "publish", "-t", topic, "-m", "x"])
        .await;

    assert_eq!(error, expected);
}

#[tokio::test]
async fn an_empty_message_is_refused_without_retain() {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "publish", "-t", "a", "-m", ""])
        .await;

    assert_eq!(
        error,
        "An empty message only clears a retained message; add --retain"
    );
}

#[tokio::test]
async fn an_empty_message_is_accepted_with_retain() {
    let fixture = Fixture::new();

    let job = fixture
        .publish(&["mqtt", "publish", "-t", "a", "-m", "", "--retain"])
        .await;

    assert_eq!(job.message_len, 0);
    assert!(job.retain);
}

#[tokio::test]
async fn a_message_file_is_read_byte_for_byte() {
    let fixture = Fixture::new();
    let file = fixture.folder.path().join("reading.bin");
    std::fs::write(&file, [0xff, 0x00, b'a']).unwrap();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "--message-file",
        file.to_str().unwrap(),
    ];

    let job = fixture.publish(&argv).await;

    assert_eq!(job.message_len, 3);
    assert_eq!(job.body_source, BodySource::File(file.clone()));
}

#[tokio::test]
async fn a_message_file_over_the_largest_payload_is_refused_naming_the_limit() {
    let fixture = Fixture::new();
    let file = fixture.folder.path().join("large.bin");
    std::fs::File::create(&file)
        .unwrap()
        .set_len(MAX_PAYLOAD_BYTES as u64 + 1)
        .unwrap();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "--message-file",
        file.to_str().unwrap(),
    ];

    let error = fixture.error(&argv).await;

    assert!(
        error.ends_with("it is over the 16777216-byte limit"),
        "{error}"
    );
}

#[tokio::test]
async fn a_message_file_that_does_not_exist_is_refused() {
    let fixture = Fixture::new();
    let file = fixture.folder.path().join("absent.json");
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "--message-file",
        file.to_str().unwrap(),
    ];

    let error = fixture.error(&argv).await;

    assert!(error.starts_with("Failed to read the body file"), "{error}");
}

#[tokio::test]
async fn a_template_is_compiled_and_described() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "--template",
        "-m",
        "{{sequence}} of {{random.integer min=1 max=9}}",
    ];

    let job = fixture.publish(&argv).await;

    assert_eq!(job.template_line, "yes, 2 placeholders");
    assert!(job.template_notices.is_empty());
}

#[tokio::test]
async fn a_template_without_placeholders_gets_a_notice_that_says_message() {
    let fixture = Fixture::new();

    let job = fixture
        .publish(&["mqtt", "publish", "-t", "a", "--template", "-m", "plain"])
        .await;

    assert_eq!(
        job.template_notices,
        ["The template has no placeholders; every message is the same."]
    );
}

#[tokio::test]
async fn a_template_that_does_not_compile_is_refused() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a",
        "--template",
        "-m",
        "{{no.such.type}}",
    ];

    let error = fixture.error(&argv).await;

    assert!(
        error.starts_with("The --template body does not compile"),
        "{error}"
    );
}

#[tokio::test]
async fn a_dry_run_carries_the_template_the_count_and_the_topic() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "demo/x",
        "--template",
        "--dry-run",
        "-n",
        "3",
        "-m",
        "{{sequence}}",
    ];

    let run = dry_run(fixture.command(&argv).await);

    assert_eq!(run.topic.as_str(), "demo/x");
    assert_eq!(run.job.count, 3);
    assert_eq!(run.job.body_len, 12);
    assert_eq!(run.job.template.placeholder_count(), 1);
}

#[tokio::test]
async fn a_dry_run_still_checks_the_topic() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "publish",
        "-t",
        "a/#",
        "--template",
        "--dry-run",
        "-m",
        "{{sequence}}",
    ];

    let error = fixture.error(&argv).await;

    assert!(error.starts_with("--topic: "), "{error}");
}

#[test]
fn a_dry_run_without_a_template_is_refused() {
    let fixture = Fixture::new();
    let parsed = try_parse_from(["mqtt", "publish", "-t", "a", "-m", "x"]).unwrap();
    let Commands::Publish(mut args) = parsed.command else {
        panic!("expected publish arguments");
    };
    args.dry_run = true;
    let sources = Sources {
        recalled: None,
        environment: &Environment::default(),
        current_folder: fixture.folder.path(),
    };
    let home = ConfigHome::CurrentFolder(fixture.folder.path().to_path_buf());

    let error = publish_command(*args, sources, home, ConfigSource::Disabled).unwrap_err();

    assert_eq!(error.to_string(), "--dry-run needs --template");
}

#[tokio::test]
async fn an_export_takes_its_topic_filter_and_its_folders() {
    let fixture = Fixture::new();

    let run = export_run(
        fixture
            .command(&["mqtt", "export", "-t", "home/+/temp", "-b", "data"])
            .await,
    );

    assert_eq!(run.topic.unwrap().as_str(), "home/+/temp");
    assert_eq!(run.job.paths.base(), Path::new("data"));
    assert_eq!(run.job.config_source, ConfigSource::Disabled);
}

#[tokio::test]
async fn an_export_without_a_topic_filter_takes_every_topic() {
    let fixture = Fixture::new();

    let run = export_run(fixture.command(&["mqtt", "export"]).await);

    assert!(run.topic.is_none());
}

#[tokio::test]
async fn an_export_topic_filter_that_breaks_its_rule_is_refused() {
    let fixture = Fixture::new();

    let error = fixture.error(&["mqtt", "export", "-t", "a/#/c"]).await;

    assert!(
        error.starts_with("--topic: The topic filter has a misplaced wildcard"),
        "{error}"
    );
}

#[tokio::test]
async fn an_export_of_a_profile_uses_the_profiles_data_folder() {
    let fixture = Fixture::new();
    let profile = fixture
        .save_profile("home", &profile_config(None, false), None)
        .await;

    let run = export_run(
        fixture
            .command(&["mqtt", "export", "--profile", "home"])
            .await,
    );

    assert_eq!(
        run.job.paths.base(),
        profile.dir().join(".mqtt-data").as_path()
    );
}
