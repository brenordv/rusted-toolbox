use super::*;
use crate::test_server::{
    Fault, Operation, PASSWORD, Request, Setup, TestServer, WINDOWS_SOFTWARE, ed25519_key,
};
use crate::test_support::{Machine, certificate, ecdsa_key, error_text, rsa_key, start};
use common_cli::test_log::LogCapture;
use rstest::rstest;
use russh::client::Handler;
use russh::keys::ssh_key::certificate::CertType;
use tokio::net::{TcpListener, TcpSocket};

/// Short for a test, and long enough for a login on a busy machine.
const SHORT: Duration = Duration::from_millis(300);

/// Far above every limit that a test sets.
const TOO_LONG: Duration = Duration::from_secs(20);

#[tokio::test]
async fn an_unknown_server_gets_no_login() {
    let server = TestServer::start(Setup::with_user_key(ed25519_key())).await;
    let machine = Machine::without_terminal();
    machine.write_key("id_ed25519", ed25519_key());

    let error = error_text(machine.connect(&server).await);

    assert!(error.contains("Connect once from a terminal"), "{error}");
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

#[tokio::test]
async fn a_server_with_another_key_gets_no_login_and_no_question() {
    let server = TestServer::start(Setup::with_user_key(ed25519_key())).await;
    let machine = Machine::with_terminal(&["yes", PASSWORD]).trusting(&server, &[ecdsa_key()]);
    machine.write_key("id_ed25519", ed25519_key());

    let error = error_text(machine.connect(&server).await);

    assert!(error.contains("no SSH connection to 127.0.0.1"), "{error}");
    assert!(error.contains("is not the one in"), "{error}");
    assert!(machine.prompt.texts().is_empty(), "nothing was asked");
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

#[tokio::test]
async fn a_server_that_is_not_accepted_gets_no_login() {
    let server = TestServer::start(Setup::default()).await;
    let machine = Machine::with_terminal(&["no", PASSWORD]);

    let error = error_text(machine.connect(&server).await);

    assert!(error.contains("was not accepted"), "{error}");
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

#[tokio::test]
async fn an_accepted_server_is_known_the_next_time() {
    let server = TestServer::start(Setup::default()).await;
    let machine = Machine::with_terminal(&["yes", PASSWORD, PASSWORD]);

    machine.connect(&server).await.unwrap();
    machine.connect(&server).await.unwrap();

    let texts = machine.prompt.texts();
    assert_eq!(texts.len(), 3, "one question about the key: {texts:?}");
    assert!(texts[0].contains("is not known"), "{texts:?}");
}

#[tokio::test]
async fn a_known_rsa_key_is_asked_for_when_the_server_has_a_better_one() {
    let setup = Setup {
        host_keys: vec![ed25519_key().clone(), rsa_key().clone()],
        ..Setup::default()
    };
    let server = TestServer::start(setup).await;
    let machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[rsa_key()]);

    machine.connect(&server).await.unwrap();
}

#[tokio::test]
async fn known_hosts_is_read_before_the_connection() {
    let machine = Machine::with_terminal(&[]);
    std::fs::create_dir_all(machine.environment.ssh_folder.join("known_hosts")).unwrap();
    let nobody_listens = RemoteTarget::parse("ana@127.0.0.1:", None).unwrap();

    let result = Connection::open(&nobody_listens, 1, None, &machine.environment).await;

    let error = error_text(result);
    assert!(error.contains("cannot read"), "{error}");
}

#[tokio::test]
async fn a_certificate_from_the_server_is_refused_even_with_its_known_key() {
    let server = TestServer::start(Setup::default()).await;
    let machine = Machine::with_terminal(&["yes"]).trusting(&server, &[ed25519_key()]);
    let path = machine.environment.ssh_folder.join("known_hosts");
    let mut watch = ServerWatch {
        known_hosts: KnownHosts::read(&path, "127.0.0.1", server.port()).unwrap(),
        prompt: Arc::clone(&machine.environment.prompt),
        facts: Arc::default(),
    };
    let known_key = PublicKeyOrCertificate::from(ed25519_key().public_key().clone());
    let certificate = PublicKeyOrCertificate::from(certificate(ed25519_key(), CertType::Host));

    assert!(watch.check_server_key(&known_key).await.unwrap());
    let error = error_text(watch.check_server_key(&certificate).await);

    assert!(error.contains("sent a certificate"), "{error}");
    assert!(machine.prompt.texts().is_empty(), "nothing was asked");
}

#[tokio::test]
async fn a_server_that_does_not_answer_in_time_is_an_error() {
    let limit = Duration::from_millis(10);

    let error = error_text(wait_for_tcp(std::future::pending(), limit, "host port 22").await);

    assert_eq!(error, "no answer from host port 22 in 10ms");
}

/// The system looks up a host name on a thread for blocking work. With the only such thread busy, the
/// TCP connection waits for sure.
#[test]
fn the_tcp_connection_has_a_limit_of_its_own() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let (release, busy) = std::sync::mpsc::channel::<()>();
    runtime.spawn_blocking(move || busy.recv());
    let mut machine = Machine::without_terminal();
    machine.environment.limits.tcp = Duration::from_millis(10);
    let target = RemoteTarget::parse("ana@localhost:", None).unwrap();

    let result = runtime.block_on(Connection::open(&target, 22, None, &machine.environment));

    drop(release);
    assert_eq!(
        error_text(result),
        "no answer from localhost port 22 in 10ms"
    );
}

#[tokio::test]
async fn a_port_that_nothing_listens_on_is_an_error() {
    // No other test can get the port while this socket has it.
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = socket.local_addr().unwrap().port();
    let machine = Machine::without_terminal();
    let target = RemoteTarget::parse("ana@127.0.0.1:", None).unwrap();

    let error = error_text(Connection::open(&target, port, None, &machine.environment).await);

    assert!(
        error.contains(&format!("cannot connect to 127.0.0.1 port {port}")),
        "{error}"
    );
}

#[tokio::test]
async fn a_silent_listener_ends_the_wait_without_a_terminal() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut machine = Machine::without_terminal();
    machine.environment.limits.without_terminal = SHORT;
    let target = RemoteTarget::parse("ana@127.0.0.1:", None).unwrap();
    let started = Instant::now();

    let error = error_text(Connection::open(&target, port, None, &machine.environment).await);

    assert_eq!(error, "no login to ana@127.0.0.1 in 300ms");
    assert!(started.elapsed() >= SHORT);
    assert!(started.elapsed() < TOO_LONG, "{:?}", started.elapsed());
}

/// Logs in to a server with `fault`, asks for SFTP, and returns the error.
async fn sftp_error(
    operation: Operation,
    fault: Fault,
    limits: impl FnOnce(&mut Limits),
) -> String {
    let server = TestServer::start(Setup::with_fault(operation, fault)).await;
    let mut machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[ed25519_key()]);
    limits(&mut machine.environment.limits);
    let mut connection = machine.connect(&server).await.unwrap();
    let started = Instant::now();

    let error = error_text(connection.open_sftp().await);

    assert!(started.elapsed() < TOO_LONG, "{:?}", started.elapsed());
    error
}

#[rstest]
#[case::sftp(Operation::StartSftp, "the server does not offer SFTP")]
#[case::channel(
    Operation::OpenChannel,
    "the server did not open a channel for SFTP: AdministrativelyProhibited"
)]
#[tokio::test]
async fn a_server_that_refuses_sftp_is_an_error(
    #[case] operation: Operation,
    #[case] expected: &str,
) {
    let error = sftp_error(operation, Fault::Refuse(""), |_| {}).await;

    assert_eq!(error, expected);
}

#[tokio::test]
async fn a_server_that_closes_the_channel_does_not_offer_sftp() {
    let setup = Setup {
        closes_channel_at: Some(Operation::StartSftp),
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    let mut connection = machine.connect(&server).await.unwrap();

    let error = error_text(connection.open_sftp().await);

    assert_eq!(error, "the server does not offer SFTP");
}

#[tokio::test]
async fn a_request_after_the_end_of_the_connection_is_a_lost_connection() {
    let (server, machine) = start(Setup::default()).await;
    let mut connection = machine.connect(&server).await.unwrap();
    let mut channel = connection.open_channel("a test").await.unwrap();
    drop(server);
    connection.wait_for_end().await;

    let sent = channel.exec(true, "a command").await;
    let result = is_accepted(&mut channel, sent).await;

    let error = match result {
        Err(Failure::Connection(error)) => error.to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(error, russh::Error::SendError.to_string());
}

#[tokio::test]
async fn a_hang_up_without_a_text_is_an_error_with_its_reason() {
    let error = sftp_error(Operation::StartSftp, Fault::HangUp(""), |_| {}).await;

    assert_eq!(
        error,
        "the connection was lost: the server gave the reason ByApplication"
    );
}

#[tokio::test]
async fn a_lost_connection_gives_its_reason_every_time() {
    let fault = Fault::HangUp("no more");
    let server = TestServer::start(Setup::with_fault(Operation::StartSftp, fault)).await;
    let machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[ed25519_key()]);
    let mut connection = machine.connect(&server).await.unwrap();
    let first = error_text(connection.open_sftp().await);

    let second = connection.lost(anyhow!("another sign of the end")).await;

    assert_eq!(first, "the connection was lost: the server said: no more");
    assert_eq!(second.to_string(), first);
}

#[rstest]
#[case::sftp(Operation::StartSftp)]
#[case::channel(Operation::OpenChannel)]
#[case::version(Operation::AgreeOnVersion)]
#[tokio::test]
async fn a_server_that_hangs_up_before_sftp_starts_is_an_error_with_its_text(
    #[case] operation: Operation,
) {
    let error = sftp_error(operation, Fault::HangUp("no\u{1b}c more"), |_| {}).await;

    assert_eq!(
        error,
        r"the connection was lost: the server said: no\u{1b}c more"
    );
}

#[tokio::test]
async fn a_server_that_stops_answering_after_the_login_ends_the_connection() {
    let error = sftp_error(Operation::StartSftp, Fault::Silence, |limits| {
        limits.keepalive = Duration::from_millis(50);
    })
    .await;

    assert!(error.contains("the connection was lost"), "{error}");
    assert!(error.to_lowercase().contains("keepalive"), "{error}");
}

#[tokio::test]
async fn sftp_that_does_not_start_in_time_is_an_error() {
    let error = sftp_error(Operation::StartSftp, Fault::Silence, |limits| {
        limits.request_seconds = 1;
    })
    .await;

    assert_eq!(error, "the server did not start SFTP in 1s");
}

#[rstest]
#[case::windows(WINDOWS_SOFTWARE, true)]
#[case::linux(Setup::default().software, false)]
#[tokio::test]
async fn the_name_of_the_software_tells_a_windows_server(
    #[case] software: &'static str,
    #[case] expected: bool,
) {
    let setup = Setup {
        software,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;

    let connection = machine.connect(&server).await.unwrap();

    assert_eq!(connection.is_windows_server(), expected);
}

#[tokio::test]
async fn the_log_has_the_steps_and_the_software_of_the_server() {
    let server = TestServer::start(Setup::default()).await;
    let machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[ed25519_key()]);
    let log = LogCapture::start_with_log_records();

    let mut connection = machine.connect(&server).await.unwrap();
    connection.open_sftp().await.unwrap();

    for part in [
        "step started step=\"connect\"",
        "step ended step=\"connect\" server_software=\"SSH-2.0-",
        "step started step=\"login\"",
        "step ended step=\"login\"",
    ] {
        assert!(!log.at("DEBUG", part).is_empty(), "{part}");
    }
    assert_eq!(server.requests(), [Request::Password, Request::StartSftp]);
}
