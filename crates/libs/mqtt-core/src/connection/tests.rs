use super::*;
use rstest::rstest;

const PASSWORD: &str = "hunter2-sentinel";
const USERNAME: &str = "alice-sentinel";
const PEM: &str = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";

fn secret(text: &str) -> SecretString {
    SecretString::from(text.to_owned())
}

fn with_credentials() -> TargetInput {
    TargetInput {
        username: Some(USERNAME.to_owned()),
        password: Some(secret(PASSWORD)),
        ..TargetInput::default()
    }
}

async fn resolve_error(input: TargetInput) -> String {
    BrokerTarget::resolve(input)
        .await
        .expect_err("the input must be refused")
        .to_string()
}

#[tokio::test]
async fn no_input_resolves_to_the_defaults_with_a_generated_client_id() {
    let target = BrokerTarget::resolve(TargetInput::default()).await.unwrap();

    assert_eq!(target.host(), "localhost");
    assert_eq!(target.port(), 1883);
    assert_eq!(target.address(), "localhost:1883");
    assert_eq!(target.tls(), &TlsMode::Off);
    assert_eq!(target.tls().label(), "off");
    assert_eq!(target.username(), None);
    assert!(!target.has_password());
    assert_eq!(target.auth_label(), "anonymous");
    assert_eq!(target.client_id_source(), "generated");
    let id = target.client_id();
    assert_eq!(id.len(), 20, "{id}");
    let hex = id.strip_prefix("mqtt").unwrap();
    assert!(
        hex.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "{id}"
    );
}

#[tokio::test]
async fn two_resolves_give_two_client_ids_and_a_typed_one_is_kept() {
    let first = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
    let second = BrokerTarget::resolve(TargetInput::default()).await.unwrap();
    let typed = BrokerTarget::resolve(TargetInput {
        client_id: Some("my-reader".to_owned()),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert_ne!(first.client_id(), second.client_id());
    assert_eq!(typed.client_id(), "my-reader");
    assert_eq!(typed.client_id_source(), "typed");
}

#[rstest]
#[case::tls_default(None, 8883)]
#[case::explicit_port_wins(Some(1884), 1884)]
#[tokio::test]
async fn tls_picks_port_8883_unless_a_port_is_given(#[case] port: Option<u16>, #[case] want: u16) {
    let target = BrokerTarget::resolve(TargetInput {
        port,
        tls: TlsChoice::SystemRoots,
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert_eq!(target.port(), want);
    assert_eq!(target.tls(), &TlsMode::SystemRoots);
    assert_eq!(target.tls().label(), "system roots");
}

#[tokio::test]
async fn a_host_is_trimmed() {
    let target = BrokerTarget::resolve(TargetInput {
        host: Some("  broker.example  ".to_owned()),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert_eq!(target.host(), "broker.example");
}

/// One value that breaks its field's rule.
enum Bad {
    Host(&'static str),
    Port(u16),
    Username(String),
    LonePassword,
    ClientId(String),
}

impl Bad {
    fn input(&self) -> TargetInput {
        let mut input = TargetInput::default();
        match self {
            Self::Host(host) => input.host = Some((*host).to_owned()),
            Self::Port(port) => input.port = Some(*port),
            Self::Username(username) => input.username = Some(username.clone()),
            Self::LonePassword => input.password = Some(secret(PASSWORD)),
            Self::ClientId(id) => input.client_id = Some(id.clone()),
        }
        input
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::Host(host) => check_host(host),
            Self::Port(port) => check_port(*port),
            Self::Username(username) => check_username(username),
            Self::LonePassword => check_password_pairing(None, true),
            Self::ClientId(id) => check_client_id(id),
        }
    }
}

#[rstest]
#[case::empty_host(Bad::Host(""), "The host is empty")]
#[case::blank_host(Bad::Host("   "), "The host is empty")]
#[case::host_with_a_space(Bad::Host("my broker"), "The host must not contain spaces")]
#[case::host_with_a_scheme(
    Bad::Host("mqtt://host"),
    "The host must be a bare host name; drop the scheme (for example mqtt://)"
)]
#[case::port_zero(Bad::Port(0), "The port must be between 1 and 65535")]
#[case::empty_username(Bad::Username(String::new()), "The user name is empty")]
#[case::long_username(
    Bad::Username("u".repeat(65_536)),
    "The user name is longer than 65535 bytes"
)]
#[case::nul_username(
    Bad::Username("a\0b".to_owned()),
    "The user name must not contain a NUL character"
)]
#[case::password_alone(Bad::LonePassword, "A password needs a user name")]
#[case::empty_client_id(Bad::ClientId(String::new()), "The client id is empty")]
#[case::nul_client_id(
    Bad::ClientId("a\0b".to_owned()),
    "The client id must not contain a NUL character"
)]
#[case::long_client_id(
    Bad::ClientId("c".repeat(65_536)),
    "The client id is longer than 65535 bytes"
)]
#[tokio::test]
async fn a_refused_value_fails_resolve_and_its_check_with_the_same_text(
    #[case] bad: Bad,
    #[case] text: &str,
) {
    assert_eq!(resolve_error(bad.input()).await, text);
    assert_eq!(bad.check(), Err(text.to_owned()));
}

#[test]
fn each_check_accepts_a_valid_value() {
    assert_eq!(check_host("broker.example"), Ok(()));
    assert_eq!(check_port(1), Ok(()));
    assert_eq!(check_port(65_535), Ok(()));
    assert_eq!(check_username(&"u".repeat(65_535)), Ok(()));
    assert_eq!(check_password_pairing(Some("user"), true), Ok(()));
    assert_eq!(check_password_pairing(None, false), Ok(()));
    assert_eq!(check_client_id(&"c".repeat(65_535)), Ok(()));
}

#[tokio::test]
async fn an_empty_password_with_a_user_name_counts_as_no_password() {
    let target = BrokerTarget::resolve(TargetInput {
        username: Some("user".to_owned()),
        password: Some(secret("")),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert!(!target.has_password());
    assert_eq!(target.username(), Some("user"));
    assert_eq!(target.auth_label(), "user name");
}

#[tokio::test]
async fn an_empty_password_without_a_user_name_is_anonymous() {
    let target = BrokerTarget::resolve(TargetInput {
        password: Some(secret("")),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert_eq!(target.auth_label(), "anonymous");
}

fn ca_input(path: &Path) -> TargetInput {
    TargetInput {
        tls: TlsChoice::CaFile(path.to_path_buf()),
        ..TargetInput::default()
    }
}

#[tokio::test]
async fn a_pem_ca_file_loads_and_keeps_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ca.crt");
    std::fs::write(&path, format!("\n  {PEM}")).unwrap();

    let target = BrokerTarget::resolve(ca_input(&path)).await.unwrap();

    match target.tls() {
        TlsMode::CustomCa { path: kept, pem } => {
            assert_eq!(kept, &path);
            assert_eq!(pem, format!("\n  {PEM}").as_bytes());
        }
        other => panic!("expected a custom CA, got {other:?}"),
    }
    assert_eq!(target.tls().label(), "custom CA");
    assert_eq!(target.port(), 8883);
    let shown = format!("{:?}", target.tls());
    assert!(shown.contains("pem_bytes"), "{shown}");
}

#[tokio::test]
async fn a_missing_ca_file_names_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("absent.crt");

    let error = resolve_error(ca_input(&path)).await;

    assert!(error.contains("Cannot open the CA file"), "{error}");
    assert!(error.contains("absent.crt"), "{error}");
}

#[tokio::test]
async fn a_folder_as_the_ca_file_names_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a-folder");
    std::fs::create_dir(&path).unwrap();

    let error = resolve_error(ca_input(&path)).await;

    assert!(error.contains("the CA file"), "{error}");
    assert!(error.contains("a-folder"), "{error}");
}

#[tokio::test]
async fn a_ca_file_over_the_limit_names_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("large.crt");
    let bytes = usize::try_from(MAX_CA_FILE_BYTES).unwrap() + 1;
    std::fs::write(&path, vec![b'-'; bytes]).unwrap();

    let error = resolve_error(ca_input(&path)).await;

    assert!(error.contains("is larger than 1048576 bytes"), "{error}");
    assert!(error.contains("large.crt"), "{error}");
}

#[tokio::test]
async fn a_ca_file_that_is_not_pem_names_its_path() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("notes.crt");
    std::fs::write(&path, "just some text").unwrap();

    let error = resolve_error(ca_input(&path)).await;

    assert!(error.contains("is not a PEM certificate"), "{error}");
    assert!(error.contains("notes.crt"), "{error}");
}

#[rstest]
#[case::remote_host("broker.example", false, true, true)]
#[case::localhost("localhost", false, true, false)]
#[case::localhost_upper("LOCALHOST", false, true, false)]
#[case::loopback_v4("127.0.0.1", false, true, false)]
#[case::loopback_v6("::1", false, true, false)]
#[case::tls_on("broker.example", true, true, false)]
#[case::no_password("broker.example", false, false, false)]
#[tokio::test]
async fn the_plain_password_notice_shows_only_for_a_password_sent_in_the_clear(
    #[case] host: &str,
    #[case] tls_on: bool,
    #[case] has_password: bool,
    #[case] shown: bool,
) {
    let target = BrokerTarget::resolve(TargetInput {
        host: Some(host.to_owned()),
        tls: if tls_on {
            TlsChoice::SystemRoots
        } else {
            TlsChoice::Off
        },
        username: Some("user".to_owned()),
        password: has_password.then(|| secret(PASSWORD)),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    let free = plain_password_notice(host, tls_on, has_password);

    assert_eq!(free.is_some(), shown);
    assert_eq!(target.plain_password_notice(), free);
    if let Some(text) = free {
        assert_eq!(
            text,
            format!(
                "The password is sent without TLS to {host}; anyone on the network path can \
                 read it."
            )
        );
    }
}

#[tokio::test]
async fn debug_text_holds_neither_the_password_nor_the_user_name() {
    let input = with_credentials();
    let target = BrokerTarget::resolve(input.clone()).await.unwrap();
    let credentials = target.credentials.clone().unwrap();

    for shown in [
        format!("{input:?}"),
        format!("{target:?}"),
        format!("{credentials:?}"),
    ] {
        assert!(!shown.contains(PASSWORD), "{shown}");
        assert!(!shown.contains(USERNAME), "{shown}");
    }
    assert_eq!(target.auth_label(), "user name and password");
    assert_eq!(target.username(), Some(USERNAME));
    assert!(target.has_password());
}

#[rstest]
#[case::plain("a/b", true)]
#[case::multi_byte("温度/x", true)]
#[case::single_level_wildcard("a/+", false)]
#[case::multi_level_wildcard("a/#", false)]
#[case::empty("", false)]
#[case::nul("a\0b", false)]
fn a_topic_follows_the_publish_rules(#[case] text: &str, #[case] valid: bool) {
    assert_eq!(Topic::parse(text).is_ok(), valid);
}

#[rstest]
#[case::plain("a/b", true)]
#[case::multi_level_wildcard("a/#", true)]
#[case::single_level_wildcard("a/+/c", true)]
#[case::system_topics("$SYS/#", true)]
#[case::multi_byte("温度/+", true)]
#[case::wildcard_in_the_middle("a/#/b", false)]
#[case::wildcard_inside_a_level("a+", false)]
#[case::empty("", false)]
#[case::nul("a\0b", false)]
fn a_topic_filter_follows_the_subscribe_rules(#[case] text: &str, #[case] valid: bool) {
    assert_eq!(TopicFilter::parse(text).is_ok(), valid);
}

#[test]
fn a_topic_and_a_filter_stop_at_65535_bytes() {
    let longest = "t".repeat(MAX_TOPIC_BYTES);
    let too_long = "t".repeat(MAX_TOPIC_BYTES + 1);

    assert_eq!(Topic::parse(&longest).unwrap().as_str(), longest);
    assert_eq!(TopicFilter::parse(&longest).unwrap().as_str(), longest);
    assert_eq!(
        Topic::parse(&too_long).unwrap_err().to_string(),
        "The topic is longer than 65535 bytes"
    );
    assert_eq!(
        TopicFilter::parse(&too_long).unwrap_err().to_string(),
        "The topic filter is longer than 65535 bytes"
    );
}

#[test]
fn topic_errors_say_what_is_wrong() {
    let text = |result: anyhow::Result<Topic>| result.unwrap_err().to_string();
    let filter_text = |result: anyhow::Result<TopicFilter>| result.unwrap_err().to_string();

    assert_eq!(text(Topic::parse("")), "The topic is empty");
    assert_eq!(
        text(Topic::parse("a/+")),
        "The topic must not contain the wildcards + or #"
    );
    assert_eq!(
        text(Topic::parse("a\0")),
        "The topic must not contain a NUL character"
    );
    assert_eq!(
        filter_text(TopicFilter::parse("")),
        "The topic filter is empty"
    );
    assert!(filter_text(TopicFilter::parse("a/#/b")).contains("misplaced wildcard"));
}

#[test]
fn debug_of_a_topic_and_a_filter_shows_the_length_only() {
    let topic = Topic::parse("secret/topic").unwrap();
    let filter = TopicFilter::parse("secret/#").unwrap();

    assert_eq!(format!("{topic:?}"), "Topic(12 bytes)");
    assert_eq!(format!("{filter:?}"), "TopicFilter(8 bytes)");
}

#[rstest]
#[case("0", Qos::AtMostOnce, 0)]
#[case("1", Qos::AtLeastOnce, 1)]
#[case(" 2 ", Qos::ExactlyOnce, 2)]
fn qos_parses_its_three_levels(#[case] text: &str, #[case] qos: Qos, #[case] level: u8) {
    assert_eq!(Qos::parse(text).unwrap(), qos);
    assert_eq!(qos.level(), level);
    assert_eq!(Qos::try_from(level), Ok(qos));
}

#[rstest]
#[case("3")]
#[case("")]
#[case("one")]
fn qos_refuses_anything_else(#[case] text: &str) {
    assert_eq!(
        Qos::parse(text).unwrap_err().to_string(),
        "QoS must be 0, 1, or 2"
    );
}

#[test]
fn the_keep_alive_fits_rumqttc_and_the_connect_packet() {
    assert!(KEEP_ALIVE >= Duration::from_secs(1));
    assert!(KEEP_ALIVE <= Duration::from_secs(65_535));
}

#[tokio::test]
async fn options_carry_the_target_and_the_limits() {
    let target = BrokerTarget::resolve(TargetInput {
        host: Some("broker.example".to_owned()),
        ..with_credentials()
    })
    .await
    .unwrap();

    let options = target.to_options();

    assert_eq!(
        options.broker_address(),
        ("broker.example".to_owned(), 1883)
    );
    assert_eq!(options.keep_alive(), KEEP_ALIVE);
    assert!(options.clean_session());
    assert_eq!(options.client_id(), target.client_id());
    assert_eq!(options.max_packet_size(), MAX_INCOMING_PACKET_BYTES);
    let login = options.credentials().unwrap();
    assert_eq!(login.username, USERNAME);
    assert_eq!(login.password, PASSWORD);
    assert!(matches!(options.transport(), Transport::Tcp));
}

#[tokio::test]
async fn options_for_a_user_name_alone_carry_an_empty_password() {
    let target = BrokerTarget::resolve(TargetInput {
        username: Some("user".to_owned()),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    let login = target.to_options().credentials().unwrap();

    assert_eq!(login.username, "user");
    assert_eq!(login.password, "");
}

#[tokio::test]
async fn options_build_from_the_largest_values_without_a_panic() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("ca.crt");
    std::fs::write(&path, PEM).unwrap();
    let target = BrokerTarget::resolve(TargetInput {
        port: Some(65_535),
        tls: TlsChoice::CaFile(path),
        username: Some("u".repeat(65_535)),
        password: Some(secret(&"p".repeat(65_535))),
        client_id: Some("c".repeat(65_535)),
        ..TargetInput::default()
    })
    .await
    .unwrap();

    let options = target.to_options();

    assert_eq!(options.client_id().len(), 65_535);
    assert!(matches!(
        options.transport(),
        Transport::Tls(TlsConfiguration::SimpleNative {
            client_auth: None,
            ..
        })
    ));
}

#[tokio::test]
async fn options_for_system_roots_use_native_tls() {
    let target = BrokerTarget::resolve(TargetInput {
        tls: TlsChoice::SystemRoots,
        ..TargetInput::default()
    })
    .await
    .unwrap();

    assert!(matches!(
        target.to_options().transport(),
        Transport::Tls(TlsConfiguration::Native)
    ));
}
