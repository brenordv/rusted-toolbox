use super::*;
use crate::test_server::{ed25519_key, known_line, new_key};
use crate::test_support::{Machine, ecdsa_key, error_text, rsa_key};
use common_cli::test_log::LogCapture;
use rstest::rstest;

const HOST: &str = "example.com";

/// `example.com` and `[example.com]:2222`, hashed the way `ssh` does it.
const HASHED: &str = "|1|ZGlmZmNwLXRlc3Qtc2FsdC0yMGI=|h49cZc+CY1tRMeN1TrTalZcUOu8=";
const HASHED_WITH_PORT: &str = "|1|ZGlmZmNwLXRlc3Qtc2FsdC0yMGI=|gsqeexz8SrQRra0CgMDcvzPXCKI=";

fn read(machine: &Machine, host: &str, port: u16) -> Result<KnownHosts> {
    KnownHosts::read(
        &machine.environment.ssh_folder.join("known_hosts"),
        host,
        port,
    )
}

/// Checks `key` as the key of `host`, with `text` as the content of `known_hosts`.
async fn check(
    machine: &Machine,
    text: &str,
    host: &str,
    port: u16,
    key: &PublicKey,
) -> Result<()> {
    machine.write_ssh_file("known_hosts", text);
    let prompt = &machine.environment.prompt;
    read(machine, host, port)?.check(key, prompt).await
}

/// The name of the host in the file, and the port that it stands for.
#[rstest]
#[case::plain(HOST, 22)]
#[case::hashed(HASHED, 22)]
#[case::with_port("[example.com]:2222", 2222)]
#[case::hashed_with_port(HASHED_WITH_PORT, 2222)]
#[case::one_of_several_names("10.0.0.7,example.com", 22)]
#[case::other_letter_case("Example.COM", 22)]
#[case::other_letter_case_with_port("[Example.COM]:2222", 2222)]
#[tokio::test]
async fn a_known_host_is_accepted_with_its_key_only(#[case] name: &str, #[case] port: u16) {
    let machine = Machine::with_terminal(&[]);
    let known = ed25519_key().public_key();
    let text = known_line(name, known);

    check(&machine, &text, HOST, port, known).await.unwrap();

    let same_type = new_key(Algorithm::Ed25519);
    for other in [same_type.public_key(), ecdsa_key().public_key()] {
        let error = error_text(check(&machine, &text, HOST, port, other).await);
        assert!(error.contains("is not the one in"), "{error}");
        assert!(error.contains("known_hosts"), "{error}");
        assert!(
            error.contains(&other.fingerprint(HashAlg::Sha256).to_string()),
            "{error}"
        );
    }
    assert!(machine.prompt.texts().is_empty(), "nothing was asked");
}

#[rstest]
#[case::other_port("[example.com]:2222", 22)]
#[case::other_port_hashed(HASHED_WITH_PORT, 22)]
#[case::default_port("example.com", 2222)]
#[case::other_host("example.org", 22)]
#[tokio::test]
async fn an_entry_for_another_server_makes_no_host_known(#[case] name: &str, #[case] port: u16) {
    let machine = Machine::without_terminal();
    let key = ed25519_key().public_key();

    let error = error_text(check(&machine, &known_line(name, key), HOST, port, key).await);

    assert!(error.contains("is not known"), "{error}");
}

#[rstest]
#[case::long_form("0:0:0:0:0:0:0:1", "::1")]
#[case::upper_case("FE80::A", "fe80::a")]
#[tokio::test]
async fn another_form_of_an_ip_address_is_the_same_host(#[case] in_file: &str, #[case] host: &str) {
    let machine = Machine::with_terminal(&[]);
    let known = ed25519_key().public_key();
    let text = known_line(in_file, known);

    check(&machine, &text, host, 22, known).await.unwrap();

    let error = error_text(check(&machine, &text, host, 22, ecdsa_key().public_key()).await);
    assert!(error.contains("is not the one in"), "{error}");
}

#[tokio::test]
async fn the_second_of_two_keys_of_one_type_is_accepted() {
    let machine = Machine::without_terminal();
    let other = new_key(Algorithm::Ed25519);
    let key = ed25519_key().public_key();
    let text = known_line(HOST, other.public_key()) + &known_line(HOST, key);

    check(&machine, &text, HOST, 22, key).await.unwrap();
}

#[tokio::test]
async fn windows_line_breaks_change_nothing() {
    let machine = Machine::without_terminal();
    let key = ed25519_key().public_key();
    let text = format!("# comment\n\n{}", known_line(HOST, key)).replace('\n', "\r\n");

    check(&machine, &text, HOST, 22, key).await.unwrap();

    let error = error_text(check(&machine, &text, HOST, 22, ecdsa_key().public_key()).await);
    assert!(error.contains("is not the one in"), "{error}");
}

#[rstest]
#[case::plain("@revoked example.com ")]
#[case::hashed("@revoked |1|ZGlmZmNwLXRlc3Qtc2FsdC0yMGI=|h49cZc+CY1tRMeN1TrTalZcUOu8= ")]
#[case::with_port("@revoked [example.com]:2222 ")]
#[case::any_host("@revoked * ")]
#[case::other_host("@revoked example.org ")]
#[case::tabs("@revoked\texample.com\t")]
#[tokio::test]
async fn a_revoked_key_is_refused_for_every_host(#[case] start: &str) {
    let machine = Machine::with_terminal(&["yes"]);
    let key = ed25519_key().public_key();
    let line = key.to_openssh().unwrap();
    let revoked = if start.contains('\t') {
        format!("{start}{}\n", line.replace(' ', "\t"))
    } else {
        format!("{start}{line}\n")
    };
    let text = known_line(HOST, key) + &revoked;

    let error = error_text(check(&machine, &text, HOST, 22, key).await);

    assert!(error.contains("revoked"), "{error}");
    assert!(error.contains("known_hosts"), "{error}");
    assert!(machine.prompt.texts().is_empty(), "nothing was asked");
}

#[rstest]
#[case::default_port(22, "example.com")]
#[case::other_port(2222, "[example.com]:2222")]
#[tokio::test]
async fn a_yes_adds_one_line_and_the_next_check_does_not_ask(
    #[case] port: u16,
    #[case] name: &str,
) {
    let machine = Machine::with_terminal(&["yes"]);
    let key = ed25519_key().public_key();
    let prompt = &machine.environment.prompt;

    let known = read(&machine, HOST, port).unwrap();
    known.check(key, prompt).await.unwrap();

    assert_eq!(machine.known_hosts(), known_line(name, key));
    let question = &machine.prompt.visible_questions()[0];
    for part in [
        name,
        "ssh-ed25519",
        &key.fingerprint(HashAlg::Sha256).to_string(),
    ] {
        assert!(question.contains(part), "{part} in {question}");
    }

    let known = read(&machine, HOST, port).unwrap();
    known.check(key, prompt).await.unwrap();
    assert_eq!(machine.prompt.texts().len(), 1, "asked once");
}

#[rstest]
#[case::empty("", "")]
#[case::with_a_line_break_at_the_end("# one\n", "# one\n")]
#[case::without_a_line_break_at_the_end("# one", "# one\n")]
#[tokio::test]
async fn a_yes_adds_a_line_after_the_last_line_of_the_file(
    #[case] before: &str,
    #[case] start: &str,
) {
    let machine = Machine::with_terminal(&["yes"]);
    let key = ed25519_key().public_key();

    check(&machine, before, HOST, 22, key).await.unwrap();

    assert_eq!(
        machine.known_hosts(),
        format!("{start}{}", known_line(HOST, key))
    );
}

/// The form of these lines does not matter, because they make no host known.
#[rstest]
#[case::comment("#\texample.com  ssh-ed25519")]
#[case::certificate_authority("@cert-authority\texample.com\tssh-ed25519")]
#[tokio::test]
async fn a_comment_and_a_certificate_authority_make_no_host_known(#[case] start: &str) {
    let machine = Machine::without_terminal();
    let key = ed25519_key().public_key();
    let line = key.to_openssh().unwrap();
    let text = format!("{start} {}\n", line.split(' ').nth(1).unwrap());

    let error = error_text(check(&machine, &text, HOST, 22, key).await);

    assert!(error.contains("is not known"), "{error}");
}

#[rstest]
#[case::no("no")]
#[case::short("y")]
#[case::upper_case("YES")]
#[case::empty("")]
#[tokio::test]
async fn only_the_word_yes_accepts_a_key(#[case] answer: &'static str) {
    let machine = Machine::with_terminal(&[answer]);

    let error = error_text(check(&machine, "", HOST, 22, ed25519_key().public_key()).await);

    assert!(error.contains("was not accepted"), "{error}");
    assert_eq!(machine.known_hosts(), "");
}

#[tokio::test]
async fn an_unknown_host_is_refused_without_a_terminal() {
    let machine = Machine::without_terminal();
    let known = read(&machine, HOST, 22).unwrap();
    let key = ed25519_key().public_key();

    let error = error_text(known.check(key, &machine.environment.prompt).await);

    assert!(error.contains("Connect once from a terminal"), "{error}");
    assert!(!machine.environment.ssh_folder.exists(), "nothing written");
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_folder_for_the_file_belongs_to_the_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let machine = Machine::with_terminal(&["yes"]);
    let known = read(&machine, HOST, 22).unwrap();
    let key = ed25519_key().public_key();

    known.check(key, &machine.environment.prompt).await.unwrap();

    let folder = std::fs::metadata(&machine.environment.ssh_folder).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
}

#[tokio::test]
async fn a_line_that_cannot_be_written_gives_a_warning() {
    let machine = Machine::with_terminal(&["yes"]);
    let known = read(&machine, HOST, 22).unwrap();
    std::fs::create_dir_all(&known.path).unwrap();
    let log = LogCapture::start_with_log_records();
    let key = ed25519_key().public_key();

    known.check(key, &machine.environment.prompt).await.unwrap();

    let warnings = log.at("WARN", "");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("the next connection asks again"),
        "{warnings:?}"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let machine = Machine::with_terminal(&[]);
    std::fs::create_dir_all(machine.environment.ssh_folder.join("known_hosts")).unwrap();

    let error = error_text(read(&machine, HOST, 22));

    assert!(error.contains("cannot read"), "{error}");
    assert!(error.contains("known_hosts"), "{error}");
}

#[rstest]
#[case::plain("example.com")]
#[case::hashed(HASHED)]
fn a_key_of_the_host_that_cannot_be_read_is_an_error(#[case] name: &str) {
    let machine = Machine::with_terminal(&[]);
    machine.write_ssh_file("known_hosts", &format!("{name} ssh-ed25519 AAAAbroken\n"));

    let error = error_text(read(&machine, HOST, 22));

    assert!(
        error.contains("a key of example.com in it cannot be read"),
        "{error}"
    );
    assert!(error.contains("known_hosts"), "{error}");
}

/// Such a host is not unknown: an unknown one leads to a question.
#[rstest]
#[case::default_port("example.com", 22)]
#[case::other_letter_case("Example.COM", 22)]
#[case::other_port("[example.com]:2222", 2222)]
fn a_host_that_the_file_names_without_a_key_is_an_error(#[case] name: &str, #[case] port: u16) {
    let machine = Machine::with_terminal(&["yes"]);
    machine.write_ssh_file("known_hosts", &format!("{name} ssh-ed25519\n"));

    let error = error_text(read(&machine, HOST, port));

    assert!(error.contains("no key of it can be read"), "{error}");
    assert!(error.contains("known_hosts"), "{error}");
}

#[rstest]
#[case::tab_after_the_host("example.com\tssh-ed25519 AAAA")]
#[case::tab_after_the_type("example.com ssh-ed25519\tAAAA")]
#[case::two_spaces("example.com  ssh-ed25519 AAAA")]
#[case::space_at_the_start(" example.com ssh-ed25519 AAAA")]
#[case::line_of_another_host("example.org\tssh-ed25519 AAAA")]
fn a_host_line_that_russh_reads_in_another_way_is_an_error(#[case] line: &str) {
    let machine = Machine::with_terminal(&[]);
    machine.write_ssh_file("known_hosts", &format!("# comment\n{line}\n"));

    let error = error_text(read(&machine, HOST, 22));

    assert!(error.contains("line 2"), "{error}");
    assert!(error.contains("Replace each tab with a space"), "{error}");
    assert!(error.contains("known_hosts"), "{error}");
}

#[rstest]
#[case::nothing_known(None, KEY_TYPES[0].clone())]
#[case::rsa(Some(rsa_key()), Algorithm::Rsa { hash: Some(HashAlg::Sha512) })]
#[case::ecdsa(Some(ecdsa_key()), Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 })]
fn the_types_of_the_known_keys_come_first(
    #[case] known_key: Option<&russh::keys::PrivateKey>,
    #[case] first: Algorithm,
) {
    let machine = Machine::without_terminal();
    if let Some(key) = known_key {
        machine.write_ssh_file("known_hosts", &known_line(HOST, key.public_key()));
    }

    let types = read(&machine, HOST, 22).unwrap().key_types();

    assert_eq!(types[0], first);
    assert_eq!(types.len(), KEY_TYPES.len());
    assert!(
        !types.contains(&Algorithm::Rsa { hash: None }),
        "ssh-rsa is never asked for"
    );
}
