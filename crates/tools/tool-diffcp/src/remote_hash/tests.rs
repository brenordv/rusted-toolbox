use super::*;
use crate::test_server::{Fault, HOME, Operation, Request, Setup, TestServer, WINDOWS_SOFTWARE};
use crate::test_support::{start, step_error};
use rstest::rstest;
use sha2::{Digest, Sha256};
use std::fs;
use std::time::Duration;
use tokio::time::timeout;

/// Far above the time that a hash command of a test needs.
const TOO_LONG: Duration = Duration::from_secs(60);

fn hash_of(content: &str) -> Option<Hash> {
    Some(Sha256::digest(content).into())
}

/// Logs in to a new server. The limit for one request is `seconds`.
async fn connect(setup: Setup, seconds: u64) -> (TestServer, Connection) {
    let (server, mut machine) = start(setup).await;
    machine.environment.limits.request_seconds = seconds;
    let connection = machine.connect(&server).await.unwrap();
    (server, connection)
}

/// Hashes `paths` with the first command, without a look whether it works.
async fn hash(connection: &Connection, paths: &[&str]) -> Result<Answers, Failure> {
    let hasher = RemoteHasher {
        connection,
        command: COMMANDS[0],
    };
    let channel = hasher.open_channel().await?;
    hasher.hash(channel, paths).await
}

/// Hashes `paths` like [`hash`]. A command that takes [`TOO_LONG`] is a panic that says how far the
/// server got.
async fn hash_with_an_end(
    server: &TestServer,
    connection: &Connection,
    paths: &[&str],
) -> Result<Answers, Failure> {
    let list = list_of(paths.iter().copied()).len();
    let hashing = timeout(TOO_LONG, hash(connection, paths)).await;
    hashing.unwrap_or_else(|_| {
        panic!(
            "the command hangs: the server read {} of the {list} bytes of the list, hashed {} files, \
             and wrote the lines of {} paths",
            server.command_input_bytes(),
            server.hashed_files().len(),
            server.answered_paths()
        )
    })
}

#[rstest]
#[case::sha256sum(0)]
#[case::shasum(1)]
#[case::sha256(2)]
#[tokio::test]
async fn the_first_command_that_works_is_taken(#[case] index: usize) {
    let setup = Setup {
        hash_command: Some(COMMANDS[index]),
        shell_text: "Welcome\n",
        ..Setup::default()
    };
    let (server, connection) = connect(setup, 30).await;

    let hasher = RemoteHasher::find(&connection).await.unwrap();

    assert_eq!(hasher.command, COMMANDS[index]);
    assert_eq!(server.commands(), COMMANDS[..=index]);
}

#[rstest]
#[case::no_program(None, "", "xargs: this program: No such file or directory")]
#[case::no_program_and_other_text(
    None,
    "Welcome\n",
    "xargs: this program: No such file or directory"
)]
#[case::text_without_a_line_break(
    Some(COMMANDS[0]),
    "\u{1b}[31mWelcome ",
    r"\u{1b}[31mWelcome e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  /dev/null"
)]
#[tokio::test]
async fn a_server_that_cannot_hash_is_an_error_with_its_first_line(
    #[case] hash_command: Option<&'static str>,
    #[case] shell_text: &'static str,
    #[case] printed: &str,
) {
    let setup = Setup {
        hash_command,
        shell_text,
        ..Setup::default()
    };
    let (server, connection) = connect(setup, 30).await;

    let error = step_error(RemoteHasher::find(&connection).await.map(drop));

    assert_eq!(
        error,
        format!(
            "the server cannot hash files: it needs xargs with sha256sum, shasum, or sha256. The \
             account must be allowed to run commands, and the start files of its shell must print \
             nothing. The server printed: {printed}"
        )
    );
    assert_eq!(server.commands(), COMMANDS);
}

#[tokio::test]
async fn a_command_that_prints_nothing_does_not_work() {
    let setup = Setup {
        change_hash_line: |_| None,
        hash_command: Some(COMMANDS[2]),
        ..Setup::default()
    };
    let (_server, connection) = connect(setup, 30).await;
    let hasher = RemoteHasher {
        connection: &connection,
        command: COMMANDS[2],
    };

    let output = hasher.try_command().await.unwrap();

    assert!(!output.hashes.has_marker());
    let error = no_command_works(output.first_line()).to_string();
    assert!(error.ends_with("The server printed: nothing"), "{error}");
}

#[tokio::test]
async fn a_server_that_runs_windows_gets_no_command() {
    let setup = Setup {
        software: WINDOWS_SOFTWARE,
        ..Setup::default()
    };
    let (server, connection) = connect(setup, 30).await;

    let error = step_error(RemoteHasher::find(&connection).await.map(drop));

    assert_eq!(
        error,
        "--checksum and --test do not work with a server that runs Windows"
    );
    assert_eq!(server.requests(), [Request::Password]);
}

const REFUSED: &str = "the server refused to run the command `xargs -0 sha256sum`. With --checksum or \
                       --test, the account must be allowed to run commands";

#[rstest]
#[case::refused(Setup::with_fault(Operation::RunCommand, Fault::Refuse("")), REFUSED)]
#[case::closed_channel(
    Setup { closes_channel_at: Some(Operation::RunCommand), ..Setup::default() },
    REFUSED
)]
#[case::refused_channel(
    Setup { channels: 0, ..Setup::default() },
    "the server did not open a channel for the hash command: ConnectFailed"
)]
#[tokio::test]
async fn a_refusal_is_an_error_of_the_look_for_a_command_and_of_the_hashing(
    #[case] setup: Setup,
    #[case] expected: &str,
) {
    let (server, connection) = connect(setup, 30).await;

    let found = step_error(RemoteHasher::find(&connection).await.map(drop));
    let hashed = step_error(hash(&connection, &["/srv/a"]).await);

    assert_eq!(found, expected);
    assert_eq!(hashed, expected);
    assert_eq!(server.hashed_files(), [""; 0]);
}

#[rstest]
#[case::command(
    Operation::RunCommand,
    "the server did not start the command `xargs -0 sha256sum` in 1s"
)]
#[case::channel(
    Operation::OpenChannel,
    "the server did not open a channel for the hash command in 1s"
)]
#[tokio::test]
async fn a_server_that_does_not_answer_in_time_is_an_error(
    #[case] operation: Operation,
    #[case] expected: &str,
) {
    let setup = Setup::with_fault(operation, Fault::Silence);
    let (_server, connection) = connect(setup, 1).await;

    let error = step_error(hash(&connection, &["/srv/a"]).await);

    assert_eq!(error, expected);
}

#[tokio::test]
async fn a_look_for_a_command_that_takes_too_long_is_an_error() {
    let setup = Setup::with_fault(Operation::RunCommand, Fault::Silence);
    let (_server, connection) = connect(setup, 1).await;

    let error = step_error(RemoteHasher::find(&connection).await.map(drop));

    assert_eq!(
        error,
        "the server did not finish the command `xargs -0 sha256sum` in 1s"
    );
}

#[rstest]
#[case::start(Operation::RunCommand)]
#[case::channel(Operation::OpenChannel)]
#[case::output(Operation::HashFile)]
#[tokio::test]
async fn a_lost_connection_is_no_failure_of_the_command_and_gives_the_reason(
    #[case] operation: Operation,
) {
    let fault = Fault::HangUp("server is going down");
    let (_server, mut connection) = connect(Setup::with_fault(operation, fault), 30).await;

    let lost = match hash(&connection, &["/srv/a"]).await {
        Err(Failure::Connection(lost)) => lost,
        other => panic!("{other:?}"),
    };

    assert_eq!(
        connection.lost(lost).await.to_string(),
        "the connection was lost: the server said: server is going down"
    );
}

#[tokio::test]
async fn each_path_gets_its_own_answer_and_the_ones_with_a_line_break_go_last() {
    let fault = Fault::Refuse("Permission\u{1b}c denied");
    let setup = Setup::default().and_fault_at(Operation::HashFile, "/srv/closed", fault);
    let (server, connection) = connect(setup, 30).await;
    fs::create_dir(server.local_path("/srv")).unwrap();
    for name in ["a", "b", "closed"] {
        fs::write(server.local_path("/srv").join(name), name).unwrap();
    }
    let paths = ["/srv/a", "/srv/line\nbreak", "/srv/closed", "/srv/b"];

    let answers = hash(&connection, &paths).await.unwrap();

    let expected = vec![hash_of("a"), None, None, hash_of("b")];
    assert_eq!(answers.hashes, Some(expected));
    assert_eq!(
        answers.end,
        r"(exit code 123): sha256sum: /srv/closed: Permission\u{1b}c denied"
    );
    assert_eq!(
        server.hashed_files(),
        ["/srv/a", "/srv/closed", "/srv/b", "/srv/line\nbreak"]
    );
}

/// The list and the answer are both larger than what the connection takes before the other side reads.
#[tokio::test]
async fn fifty_thousand_paths_in_one_command_have_an_end() {
    let (server, connection) = connect(Setup::default(), 30).await;
    let path = format!("{HOME}/{}", "long-name-".repeat(10));
    fs::write(server.local_path(&path), "hello").unwrap();
    let paths = vec![&*path; 50_000];

    let answers = hash_with_an_end(&server, &connection, &paths).await;

    let hashes = answers.unwrap().hashes.unwrap();
    assert_eq!(hashes.len(), 50_000);
    assert!(hashes.iter().all(|hash| *hash == hash_of("hello")));
    assert_eq!(server.commands().len(), 1);
}

/// The rest of the list waits for a reader, and nobody reads it any more.
#[tokio::test]
async fn a_command_that_ends_before_it_reads_its_list_has_an_end() {
    let setup = Setup {
        closes_channel_at: Some(Operation::HashFile),
        ..Setup::default()
    };
    let (server, connection) = connect(setup, 30).await;
    let path = format!("/srv/{}", "long-name-".repeat(10));

    let paths = vec![&*path; 50_000];
    let answers = hash_with_an_end(&server, &connection, &paths).await;

    let answers = answers.unwrap();
    assert_eq!(answers.hashes, None);
    assert_eq!(answers.end, "(exit code 0)");
}

#[test]
fn an_output_without_an_exit_code_says_so() {
    let mut output = Output::of(0);

    assert_eq!(output.end(), "(no exit code)");

    output.errors.read(b"killed", |_| {});
    assert_eq!(output.end(), "(no exit code): killed");
}

/// Runs each command that this system has on files with names that programs write in different ways.
#[cfg(unix)]
#[test]
fn the_real_programs_give_each_file_its_own_hash() {
    use common_cli::test_process::run_with_stdin;
    use std::process::Command;

    let run = |command: &str, list: &[u8], files: usize| {
        let mut shell = Command::new("sh");
        let result = run_with_stdin(shell.args(["-c", command]), list).unwrap();
        let mut output = Output::of(files);
        let hashes = &mut output.hashes;
        output.lines.read(&result.stdout, |line| hashes.read(line));
        output.hashes
    };
    let folder = tempfile::tempdir().unwrap();
    let digits = "1".repeat(64);
    let names = [
        "plain".to_owned(),
        "two words".to_owned(),
        "report (1).txt".to_owned(),
        "a&b".to_owned(),
        r"back\slash".to_owned(),
        "é".to_owned(),
        "*".to_owned(),
        "$(touch no)".to_owned(),
        "return\r".to_owned(),
        "line\nbreak".to_owned(),
        format!("line\n{digits}  break"),
    ];
    let mut paths = Vec::new();
    for name in &names {
        let path = folder.path().join(name);
        fs::write(&path, name).unwrap();
        paths.push(path.into_os_string().into_string().unwrap());
    }
    paths.insert(1, format!("{}/missing", folder.path().display()));
    let list = list_of(paths.iter().map(String::as_str));
    let mut expected: Vec<_> = names.iter().map(|name| hash_of(name)).collect();
    expected.insert(1, None);

    let mut tried = Vec::new();
    for command in COMMANDS {
        if run(command, b"/dev/null\0", 0).has_marker() {
            tried.push(command);
            let hashes = run(command, &list, paths.len()).finish();
            assert_eq!(hashes, Some(expected.clone()), "{command}");
        }
    }
    assert!(!tried.is_empty(), "this system has none of the programs");
}
