use super::*;
use crate::test_fixtures::{Fixture, environment_with, read_job};
use common_capture::filters::{TextFilter, TimeFilter};
use common_capture_store::export::DiskWriteMode;
use mqtt_core::connection::BrokerTarget;
use rstest::rstest;

mod publishing;

const PASSWORD: &str = "password-sentinel";

fn profile_config(username: Option<&str>, stored: bool) -> MqttConfig {
    let mut config = MqttConfig::new(TargetConfig {
        host: "broker.example".to_owned(),
        port: Some(1884),
        tls: TlsConfig::Off,
        auth: AuthConfig {
            username: username.map(str::to_owned),
            stored: stored.then_some(StoredSecret::LocalDb),
        },
    });
    config.read.topics = vec!["home/#".to_owned(), "garden/+".to_owned()];
    config.read.qos = 1;
    config.read.filters.text = TextFilter::keywords(["alarm"]);
    config.storage.disk_write.mode = DiskWriteMode::AtEnd;
    config
}

async fn resolved_target(config: &MqttConfig, given: &SensitiveValues) -> BrokerTarget {
    let input = config.target_input(None, given, None, None).unwrap();
    BrokerTarget::resolve(input).await.unwrap()
}

#[tokio::test]
async fn a_read_without_flags_uses_the_defaults() {
    let fixture = Fixture::new();

    let job = fixture.read(&["mqtt", "read"]).await;
    let target = resolved_target(&job.config, &job.given).await;

    assert_eq!(job.config.target, TargetConfig::default());
    assert_eq!(target.address(), "localhost:1883");
    assert_eq!(target.username(), None);
    assert!(!target.has_password());
    assert_eq!(target.client_id_source(), "generated");
    assert_eq!(job.config.read.topics, ["#"]);
    assert_eq!(job.config.read.qos, 0);
    assert_eq!(job.config.read.filters, CaptureFilters::default());
    assert_eq!(job.config.storage.base_data_folder, ".mqtt-data");
    assert_eq!(job.client_id, None);
    assert!(job.given.password.is_none());
    assert!(!job.payload_only);
    assert!(!job.save_config);
}

#[tokio::test]
async fn tls_moves_the_default_port_to_8883() {
    let fixture = Fixture::new();

    let job = fixture.read(&["mqtt", "read", "--tls"]).await;
    let target = resolved_target(&job.config, &job.given).await;

    assert_eq!(job.config.target.tls, TlsConfig::SystemRoots);
    assert_eq!(target.address(), "localhost:8883");
}

#[tokio::test]
async fn a_ca_file_alone_turns_tls_on() {
    let fixture = Fixture::new();

    let job = fixture
        .read(&["mqtt", "read", "--ca-file", "roots/ca.crt"])
        .await;

    assert_eq!(
        job.config.target.tls,
        TlsConfig::CaFile {
            path: "roots/ca.crt".to_owned()
        }
    );
}

#[tokio::test]
async fn a_relative_ca_file_of_a_profile_run_is_anchored_to_the_run_folder() {
    let fixture = Fixture::new();
    let argv = [
        "mqtt",
        "read",
        "--profile",
        "fresh",
        "--save-config",
        "--ca-file",
        "ca.crt",
    ];

    let job = fixture.read(&argv).await;

    let expected = fixture.folder.path().join("ca.crt");
    assert_eq!(
        job.config.target.tls,
        TlsConfig::CaFile {
            path: expected.to_string_lossy().into_owned()
        }
    );
}

#[tokio::test]
async fn an_absolute_ca_file_of_a_profile_run_stays_as_typed() {
    let fixture = Fixture::new();
    let typed = fixture.folder.path().join("elsewhere").join("ca.crt");
    let typed = typed.to_str().unwrap();
    let argv = [
        "mqtt",
        "read",
        "--profile",
        "fresh",
        "--save-config",
        "--ca-file",
        typed,
    ];

    let job = fixture.read(&argv).await;

    assert_eq!(
        job.config.target.tls,
        TlsConfig::CaFile {
            path: typed.to_owned()
        }
    );
}

#[tokio::test]
async fn the_tls_flag_keeps_the_ca_file_of_the_profile() {
    let fixture = Fixture::new();
    let mut config = profile_config(None, false);
    config.target.tls = TlsConfig::CaFile {
        path: "ca.crt".to_owned(),
    };
    fixture.save_profile("home", &config, None).await;

    let job = fixture
        .read(&["mqtt", "read", "--profile", "home", "--tls"])
        .await;

    assert_eq!(job.config.target.tls, config.target.tls);
}

#[tokio::test]
async fn a_profile_gives_every_setting_the_flags_leave_out() {
    let fixture = Fixture::new();
    let config = profile_config(Some("ana"), false);
    fixture.save_profile("home", &config, None).await;

    let job = fixture.read(&["mqtt", "read", "--profile", "home"]).await;

    assert_eq!(job.config, config);
    assert_eq!(job.home.profile_name(), Some("home"));
    assert_eq!(job.config_source, ConfigSource::Loaded);
}

#[tokio::test]
async fn a_flag_wins_over_the_profile() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &profile_config(Some("ana"), false), None)
        .await;
    let argv = [
        "mqtt",
        "read",
        "--profile",
        "home",
        "-H",
        "other.example",
        "-p",
        "2883",
        "-u",
        "bo",
        "-t",
        "x/y",
        "-q",
        "2",
        "--filter-regex",
        "^ok",
        "--disk-mode",
        "immediate",
    ];

    let job = fixture.read(&argv).await;

    assert_eq!(job.config.target.host, "other.example");
    assert_eq!(job.config.target.port, Some(2883));
    assert_eq!(job.config.target.auth.username.as_deref(), Some("bo"));
    assert_eq!(job.config.read.topics, ["x/y"]);
    assert_eq!(job.config.read.qos, 2);
    assert!(matches!(
        job.config.read.filters.text,
        Some(TextFilter::Regex(_))
    ));
    assert_eq!(job.config.storage.disk_write.mode, DiskWriteMode::Immediate);
}

#[tokio::test]
async fn a_read_never_takes_a_time_filter_from_the_profile() {
    let fixture = Fixture::new();
    let mut config = profile_config(None, false);
    config.read.filters.time = Some(TimeFilter::NewerThan(chrono::Utc::now()));
    fixture.save_profile("home", &config, None).await;

    let job = fixture.read(&["mqtt", "read", "--profile", "home"]).await;

    assert_eq!(job.config.read.filters.time, None);
    assert_eq!(job.config.read.filters.text, config.read.filters.text);
}

#[tokio::test]
async fn a_user_name_alone_signs_in_with_no_password() {
    let fixture = Fixture::new();

    let job = fixture.read(&["mqtt", "read", "-u", "ana"]).await;
    let target = resolved_target(&job.config, &job.given).await;

    assert_eq!(target.username(), Some("ana"));
    assert!(!target.has_password());
    assert_eq!(job.config.target.auth.stored, None);
}

#[tokio::test]
async fn a_password_given_on_the_run_is_marked_for_saving() {
    let fixture = Fixture::new();

    let job = fixture
        .read(&["mqtt", "read", "-u", "ana", "--password", PASSWORD])
        .await;
    let target = resolved_target(&job.config, &job.given).await;

    assert!(target.has_password());
    assert_eq!(job.config.target.auth.stored, Some(StoredSecret::LocalDb));
    assert!(matches!(
        job.given.password,
        Some((_, PasswordSource::Flag))
    ));
}

#[tokio::test]
async fn the_environment_gives_the_password_when_the_flag_does_not() {
    let fixture = Fixture::new();

    let (_, command) = fixture
        .resolve_with(&["mqtt", "read", "-u", "ana"], &environment_with(PASSWORD))
        .await;
    let job = read_job(command.unwrap());

    let (password, source) = job.given.password.unwrap();
    assert_eq!(password.expose(), PASSWORD);
    assert!(matches!(source, PasswordSource::Environment));
}

#[tokio::test]
async fn an_empty_password_flag_counts_as_none() {
    let fixture = Fixture::new();

    let job = fixture
        .read(&["mqtt", "read", "-u", "ana", "--password", ""])
        .await;

    assert!(job.given.password.is_none());
    assert_eq!(job.config.target.auth.stored, None);
}

#[tokio::test]
async fn a_password_flag_without_a_user_name_is_refused() {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "read", "--password", PASSWORD])
        .await;

    assert_eq!(
        error,
        "A password needs a user name: add --username NAME (the password comes from --password)"
    );
}

#[tokio::test]
async fn an_environment_password_without_a_user_name_is_refused() {
    let fixture = Fixture::new();

    let (_, command) = fixture
        .resolve_with(
            &["mqtt", "publish", "-t", "a", "-m", "x"],
            &environment_with(PASSWORD),
        )
        .await;
    let error = format!("{:#}", command.unwrap_err());

    assert_eq!(
        error,
        "A password needs a user name: add --username NAME (the password comes from \
         MQTT_PASSWORD)"
    );
}

#[tokio::test]
async fn a_password_for_a_profile_without_a_user_name_is_refused() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &profile_config(None, false), None)
        .await;

    let error = fixture
        .error(&["mqtt", "read", "--profile", "home", "--password", PASSWORD])
        .await;

    assert!(error.starts_with("A password needs a user name"), "{error}");
    assert!(!error.contains(PASSWORD), "{error}");
}

#[rstest]
#[case::a_scheme(&["-H", "mqtt://broker.example"], "The host must be a bare host name")]
#[case::a_space(&["-H", "broker example"], "The host must not contain spaces")]
#[case::an_empty_host(&["-H", " "], "The host is empty")]
#[case::an_empty_user_name(&["-u", ""], "The user name is empty")]
#[tokio::test]
async fn a_broker_value_that_breaks_its_rule_is_refused(
    #[case] flags: &[&str],
    #[case] expected: &str,
) {
    let fixture = Fixture::new();
    let mut argv = vec!["mqtt", "read"];
    argv.extend(flags);

    let error = fixture.error(&argv).await;

    assert!(error.contains(expected), "{error}");
}

#[tokio::test]
async fn the_stored_password_mark_stays_while_the_run_names_the_profiles_broker() {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &profile_config(Some("ana"), true), Some(PASSWORD))
        .await;

    let job = fixture
        .read(&["mqtt", "read", "--profile", "home", "-H", "BROKER.example"])
        .await;

    assert_eq!(job.config.target.auth.stored, Some(StoredSecret::LocalDb));
    assert!(job.config.needs_stored_secret(&job.given));
}

#[rstest]
#[case::another_host(&["-H", "other.example"])]
#[case::another_port(&["-p", "2883"])]
#[case::another_user(&["-u", "bo"])]
#[tokio::test]
async fn the_stored_password_belongs_to_the_profiles_broker_and_user(#[case] flags: &[&str]) {
    let fixture = Fixture::new();
    fixture
        .save_profile("home", &profile_config(Some("ana"), true), Some(PASSWORD))
        .await;
    let mut argv = vec!["mqtt", "read", "--profile", "home"];
    argv.extend(flags);

    let job = fixture.read(&argv).await;

    assert_eq!(job.config.target.auth.stored, None);
    assert!(!job.config.needs_stored_secret(&job.given));
}

#[tokio::test]
async fn several_topic_filters_are_kept_in_order() {
    let fixture = Fixture::new();

    let job = fixture
        .read(&["mqtt", "read", "-t", "a/+/c", "-t", "#"])
        .await;

    assert_eq!(job.config.read.topics, ["a/+/c", "#"]);
}

#[rstest]
#[case::a_misplaced_wildcard(
    &["-t", "ok/#", "-t", "a/#/c"],
    "--topic 2: The topic filter has a misplaced wildcard"
)]
#[case::an_empty_filter(&["-t", ""], "--topic 1: The topic filter is empty")]
#[tokio::test]
async fn a_topic_filter_that_breaks_its_rule_is_refused(
    #[case] flags: &[&str],
    #[case] expected: &str,
) {
    let fixture = Fixture::new();
    let mut argv = vec!["mqtt", "read"];
    argv.extend(flags);

    let error = fixture.error(&argv).await;

    assert!(error.starts_with(expected), "{error}");
}

#[tokio::test]
async fn a_dump_filter_without_a_keyword_is_refused() {
    let fixture = Fixture::new();

    let error = fixture
        .error(&["mqtt", "read", "--dump-filter", " , "])
        .await;

    assert!(
        error.contains("--dump-filter needs at least one keyword"),
        "{error}"
    );
}

#[tokio::test]
async fn a_typed_client_id_is_in_the_job() {
    let fixture = Fixture::new();

    let read = fixture.read(&["mqtt", "read", "--client-id", "x"]).await;
    let publish = fixture
        .publish(&["mqtt", "publish", "-t", "a", "-m", "b", "--client-id", "y"])
        .await;

    assert_eq!(read.client_id.as_deref(), Some("x"));
    assert_eq!(publish.client_id.as_deref(), Some("y"));
}
