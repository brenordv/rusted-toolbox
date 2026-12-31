use super::*;
use crate::test_server::{Fault, Operation, Request, Setup, TestServer};
use crate::test_support::{
    LogCapture, Machine, PASSWORD, ecdsa_key, ed25519_key, error_text, new_key, rsa_key,
};
use futures_util::{Stream, StreamExt, stream};
use rstest::rstest;
use russh::keys::agent::server::{Agent, MessageType, serve};
use russh::keys::ssh_key::{Cipher, Kdf, LineEnding};
use russh::keys::{Algorithm, encode_pkcs8_pem_encrypted};

const PASSPHRASE: &str = "open sesame";

/// `key` as a file with a passphrase, in the format of `ssh-keygen`. One round is enough for a test.
fn locked_key(key: &PrivateKey) -> String {
    let kdf = Kdf::Bcrypt {
        salt: vec![7; 16],
        rounds: 1,
    };
    key.encrypt_with(Cipher::Aes256Ctr, kdf, 1, PASSPHRASE)
        .unwrap()
        .to_openssh(LineEnding::LF)
        .unwrap()
        .to_string()
}

/// Like [`locked_key`], in the format of `openssl`.
fn locked_pkcs8_key(key: &PrivateKey) -> String {
    let mut text = Vec::new();
    encode_pkcs8_pem_encrypted(key, PASSPHRASE.as_bytes(), 1, &mut text).unwrap();
    String::from_utf8(text).unwrap()
}

/// How often the client asked to log in with a password.
fn passwords(server: &TestServer) -> usize {
    let requests = server.requests();
    requests
        .iter()
        .filter(|request| **request == Request::Password)
        .count()
}

async fn start(setup: Setup, machine: Machine) -> (TestServer, Machine) {
    let server = TestServer::start(setup).await;
    let machine = machine.trusting(&server, &[ed25519_key()]);
    (server, machine)
}

#[rstest]
#[case::ed25519("id_ed25519", ed25519_key())]
#[case::ecdsa("id_ecdsa", ecdsa_key())]
#[case::rsa("id_rsa", rsa_key())]
#[tokio::test]
async fn a_default_key_file_logs_in(#[case] name: &str, #[case] key: &PrivateKey) {
    let (server, machine) = start(Setup::with_user_key(key), Machine::without_terminal()).await;
    machine.write_key(name, key);

    machine.connect(&server).await.unwrap();

    assert_eq!(server.requests().len(), 1, "one key offered");
}

#[tokio::test]
async fn an_rsa_key_never_signs_with_the_old_hash() {
    let (server, machine) =
        start(Setup::with_user_key(rsa_key()), Machine::without_terminal()).await;
    let path = machine.write_key("work", rsa_key());

    machine.connect_with(&server, Some(&path)).await.unwrap();

    let sha512 = Algorithm::Rsa {
        hash: Some(HashAlg::Sha512),
    };
    assert_eq!(server.requests(), [Request::OfferKey(sha512)]);
}

#[tokio::test]
async fn a_refused_key_goes_on_to_the_password() {
    let (server, machine) = start(Setup::default(), Machine::with_terminal(&[PASSWORD])).await;
    machine.write_key("id_ed25519", ed25519_key());
    machine.write_key("id_rsa", rsa_key());

    machine.connect(&server).await.unwrap();

    assert_eq!(passwords(&server), 1);
    assert_eq!(server.requests().len(), 3, "both keys were tried first");
    assert_eq!(machine.prompt.texts(), ["Password for tester@127.0.0.1: "]);
}

#[tokio::test]
async fn an_identity_is_the_only_key_that_is_tried() {
    let named = new_key(Algorithm::Ed25519);
    let (server, mut machine) = start(
        Setup::with_user_key(ed25519_key()),
        Machine::without_terminal(),
    )
    .await;
    machine.write_key("id_ed25519", ed25519_key());
    start_agent(&mut machine, &[ed25519_key()], TestAgent { signs: true }).await;
    let path = machine.write_key("work", &named);

    let error = error_text(machine.connect_with(&server, Some(&path)).await);

    assert_eq!(server.requests().len(), 1, "one key offered");
    let fingerprint = named.public_key().fingerprint(HashAlg::Sha256);
    let tried = format!("work (ssh-ed25519 {fingerprint}): refused");
    assert!(error.contains(&tried), "{error}");
    assert!(!error.contains("id_ed25519"), "{error}");
}

#[tokio::test]
async fn three_wrong_passwords_end_the_login() {
    let (server, machine) = start(
        Setup::default(),
        Machine::with_terminal(&["one", "two", "", PASSWORD]),
    )
    .await;

    let error = error_text(machine.connect(&server).await);

    assert_eq!(passwords(&server), 3);
    assert_eq!(
        error,
        "cannot log in as tester@127.0.0.1. Tried no password: refused; keys: none found; password: \
         refused. The server accepts publickey, password"
    );
}

#[rstest]
#[case::openssh(locked_key(ed25519_key()))]
#[case::pkcs8(locked_pkcs8_key(ed25519_key()))]
#[tokio::test]
async fn a_key_with_a_passphrase_asks_for_it_until_it_is_right(#[case] file: String) {
    let (server, machine) = start(
        Setup::with_user_key(ed25519_key()),
        Machine::with_terminal(&["wrong", PASSPHRASE]),
    )
    .await;
    let path = machine.write_ssh_file("id_ed25519", &file);

    machine.connect(&server).await.unwrap();

    let question = format!("Passphrase for {}: ", shown_path(&path));
    assert_eq!(machine.prompt.texts(), [question.clone(), question]);
    assert!(
        machine.prompt.visible_questions().is_empty(),
        "a passphrase is never shown"
    );
}

#[tokio::test]
async fn an_empty_passphrase_goes_on_to_the_next_key() {
    let (server, machine) = start(
        Setup::with_user_key(ecdsa_key()),
        Machine::with_terminal(&[""]),
    )
    .await;
    machine.write_ssh_file("id_ed25519", &locked_key(ed25519_key()));
    machine.write_key("id_ecdsa", ecdsa_key());

    machine.connect(&server).await.unwrap();

    assert_eq!(server.requests().len(), 1, "the locked key was not offered");
}

#[tokio::test]
async fn three_wrong_passphrases_go_on_to_the_password() {
    let (server, machine) = start(
        Setup::with_user_key(ed25519_key()),
        Machine::with_terminal(&["one", "two", "three", PASSWORD]),
    )
    .await;
    machine.write_ssh_file("id_ed25519", &locked_key(ed25519_key()));

    machine.connect(&server).await.unwrap();

    assert_eq!(server.requests(), [Request::Password]);
}

#[tokio::test]
async fn questions_of_the_server_start_with_the_account_on_every_line() {
    let setup = Setup {
        methods: vec![MethodKind::KeyboardInteractive],
        questions: vec![
            ("Password:\nPassphrase for id_rsa: ", false),
            ("Code\u{1b}[2J: ", true),
        ],
        ..Setup::default()
    };
    let (server, machine) = start(setup, Machine::with_terminal(&[PASSWORD, PASSWORD])).await;

    machine.connect(&server).await.unwrap();

    let start = "(tester@127.0.0.1) ";
    assert_eq!(
        machine.prompt.texts(),
        [
            format!("{start}Login service"),
            format!("{start}Answer each question.\n{start}Passphrase for id_rsa:"),
            format!("{start}Password:\n{start}Passphrase for id_rsa: "),
            format!("{start}Code [2J: "),
        ]
    );
    assert_eq!(
        machine.prompt.visible_questions(),
        [format!("{start}Code [2J: ")]
    );
}

#[tokio::test]
async fn three_wrong_answers_end_the_login() {
    let setup = Setup {
        methods: vec![MethodKind::KeyboardInteractive],
        ..Setup::default()
    };
    let (server, machine) = start(
        setup,
        Machine::with_terminal(&["one", "two", "three", PASSWORD]),
    )
    .await;

    let error = error_text(machine.connect(&server).await);

    assert_eq!(server.requests().len(), 3);
    assert!(
        error.contains("questions of the server: refused"),
        "{error}"
    );
    assert!(
        error.contains("keys: skipped, because the server accepts none"),
        "{error}"
    );
}

#[tokio::test]
async fn a_key_can_need_the_password_too() {
    let setup = Setup {
        key_needs_password: true,
        ..Setup::with_user_key(ed25519_key())
    };
    let (server, machine) = start(setup, Machine::with_terminal(&[PASSWORD])).await;
    machine.write_key("id_ed25519", ed25519_key());

    machine.connect(&server).await.unwrap();

    assert_eq!(passwords(&server), 1);
}

#[tokio::test]
async fn nothing_is_asked_without_a_terminal() {
    let (server, machine) = start(Setup::default(), Machine::without_terminal()).await;
    machine.write_ssh_file("id_ed25519", &locked_key(ed25519_key()));

    let error = error_text(machine.connect(&server).await);

    assert!(server.requests().is_empty(), "nothing was sent");
    assert!(
        error.contains("id_ed25519: passphrase skipped, because there is no terminal"),
        "{error}"
    );
    assert!(
        error.contains("password: skipped, because there is no terminal"),
        "{error}"
    );
}

#[tokio::test]
async fn a_default_key_file_that_holds_no_key_is_listed_in_the_error() {
    let (server, machine) = start(Setup::default(), Machine::without_terminal()).await;
    machine.write_ssh_file("id_rsa", "not a key");

    let error = error_text(machine.connect(&server).await);

    assert!(error.contains("cannot read the private key"), "{error}");
    assert!(error.contains("id_rsa"), "{error}");
    assert!(
        !error.contains("id_ecdsa"),
        "a missing file is normal: {error}"
    );
}

#[rstest]
#[case::missing(None)]
#[case::no_key(Some("not a key"))]
fn an_identity_that_cannot_be_read_is_an_error(#[case] content: Option<&str>) {
    let machine = Machine::without_terminal();
    let path = match content {
        Some(content) => machine.write_ssh_file("work", content),
        None => machine.environment.ssh_folder.join("work"),
    };

    let error = error_text(KeyFile::read(&path));

    assert!(error.contains("cannot read the private key"), "{error}");
    assert!(error.contains("work"), "{error}");
}

#[tokio::test]
async fn a_hang_up_during_the_keys_suggests_the_identity_flag() {
    let (server, machine) = start(
        Setup::with_fault(Operation::OfferKey, Fault::HangUp("")),
        Machine::with_terminal(&[PASSWORD]),
    )
    .await;
    machine.write_key("id_ed25519", ed25519_key());

    let error = error_text(machine.connect(&server).await);

    assert!(error.contains("the server ended the login"), "{error}");
    assert!(error.contains("Use --identity"), "{error}");
    assert!(error.contains("id_ed25519"), "{error}");
    assert!(machine.prompt.texts().is_empty(), "nothing was asked");
}

#[tokio::test]
async fn a_hang_up_during_the_named_key_does_not_suggest_the_identity_flag() {
    let (server, machine) = start(
        Setup::with_fault(Operation::OfferKey, Fault::HangUp("")),
        Machine::without_terminal(),
    )
    .await;
    let path = machine.write_key("work", ed25519_key());

    let error = error_text(machine.connect_with(&server, Some(&path)).await);

    assert!(error.contains("the server ended the login"), "{error}");
    assert!(!error.contains("--identity"), "{error}");
}

#[tokio::test]
async fn no_secret_is_in_the_log() {
    let (server, machine) = start(
        Setup::with_user_key(ecdsa_key()),
        Machine::with_terminal(&[
            "not the passphrase",
            PASSPHRASE,
            "not the password",
            PASSWORD,
        ]),
    )
    .await;
    machine.write_ssh_file("id_ed25519", &locked_key(ed25519_key()));
    let log = LogCapture::start();

    machine.connect(&server).await.unwrap();

    let text = log.text();
    for part in [
        "wrong passphrase",
        "file missing",
        "agent not set up",
        "accepted",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    let fingerprint = ed25519_key().fingerprint(HashAlg::Sha256).to_string();
    assert!(text.contains(&fingerprint), "{text}");
    for secret in [
        "not the passphrase",
        PASSPHRASE,
        "not the password",
        PASSWORD,
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

#[derive(Clone)]
struct TestAgent {
    signs: bool,
}

impl Agent for TestAgent {
    async fn confirm_request(&self, message: MessageType) -> bool {
        self.signs || !matches!(message, MessageType::Sign)
    }
}

/// Starts an SSH agent with `keys` and makes it the agent of `machine`.
async fn start_agent(machine: &mut Machine, keys: &[&PrivateKey], agent: TestAgent) {
    let address = agent_address(machine);
    let connections = Box::pin(agent_connections(&address));
    tokio::spawn(serve(connections, agent));
    let mut client = connect_agent(&address).await.unwrap();
    for key in keys {
        client.add_identity(key, &[]).await.unwrap();
    }
    machine.environment.agent = Some(address);
}

#[cfg(unix)]
fn agent_address(machine: &Machine) -> PathBuf {
    machine.environment.ssh_folder.join("agent")
}

#[cfg(unix)]
fn agent_connections(
    address: &Path,
) -> impl Stream<Item = std::io::Result<tokio::net::UnixStream>> + use<> {
    let listener = tokio::net::UnixListener::bind(address).unwrap();
    stream::unfold(listener, |listener| async move {
        let connection = listener.accept().await.map(|(connection, _)| connection);
        Some((connection, listener))
    })
}

#[cfg(windows)]
fn agent_address(machine: &Machine) -> PathBuf {
    // The name of the temporary folder makes the name of the pipe unique.
    let home = machine.environment.ssh_folder.parent().unwrap();
    let unique = home.file_name().unwrap().to_str().unwrap();
    PathBuf::from(format!(r"\\.\pipe\diffcp-test-{unique}"))
}

#[cfg(windows)]
fn agent_connections(
    address: &Path,
) -> impl Stream<Item = std::io::Result<tokio::net::windows::named_pipe::NamedPipeServer>> + use<> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let address = address.to_owned();
    let first = ServerOptions::new().create(&address).unwrap();
    stream::unfold(first, move |pipe| {
        let address = address.clone();
        async move {
            let connected = pipe.connect().await;
            let next = ServerOptions::new().create(&address).unwrap();
            Some((connected.map(|()| pipe), next))
        }
    })
}

#[rstest]
#[case::ed25519(ed25519_key())]
#[case::rsa(rsa_key())]
#[tokio::test]
async fn a_key_of_the_agent_logs_in(#[case] key: &PrivateKey) {
    let (server, mut machine) = start(Setup::with_user_key(key), Machine::without_terminal()).await;
    let other = new_key(Algorithm::Ed25519);
    start_agent(&mut machine, &[&other, key], TestAgent { signs: true }).await;

    machine.connect(&server).await.unwrap();
}

#[tokio::test]
async fn an_agent_that_refuses_to_sign_is_no_end_of_the_login() {
    let (server, mut machine) = start(
        Setup::with_user_key(ed25519_key()),
        Machine::with_terminal(&["wrong", "wrong", "wrong"]),
    )
    .await;
    start_agent(&mut machine, &[ed25519_key()], TestAgent { signs: false }).await;

    let error = error_text(machine.connect(&server).await);

    assert_eq!(passwords(&server), 3, "the password came next");
    assert!(error.contains("the agent did not sign"), "{error}");
}

#[tokio::test]
async fn an_agent_that_hangs_up_is_no_end_of_the_login() {
    let (server, mut machine) = start(Setup::default(), Machine::without_terminal()).await;
    let address = agent_address(&machine);
    tokio::spawn(agent_connections(&address).for_each(|connection| async { drop(connection) }));
    machine.environment.agent = Some(address);

    let error = error_text(machine.connect(&server).await);

    assert!(
        error.contains("SSH agent: does not list its keys"),
        "{error}"
    );
}

#[tokio::test]
async fn an_agent_that_does_not_run_is_only_logged() {
    let (server, mut machine) = start(
        Setup::with_user_key(ed25519_key()),
        Machine::without_terminal(),
    )
    .await;
    machine.write_key("id_ed25519", ed25519_key());
    machine.environment.agent = Some(agent_address(&machine));
    let log = LogCapture::start();

    machine.connect(&server).await.unwrap();

    assert!(log.text().contains("agent not reachable"), "{}", log.text());
}
