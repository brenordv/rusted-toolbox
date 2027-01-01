use super::*;
use crate::models::{CompareMode, shown_path};
use crate::test_server::{Fault, HOME, Operation, PASSWORD, Request, Setup, TestServer};
use crate::test_support::{Machine, start};
use common_cli::stream_run::RunOutcome;
use common_cli::test_log::LogCapture;
use common_cli::test_writers::ClosedPipe;
use common_file_utils::file_system::list_all_files_recursively;
use rstest::rstest;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod checksum;
mod dry_run;
mod failures;
mod folders;
mod interruptions;
mod progress;
mod sync;
mod timestamps;
mod verify;
#[cfg(unix)]
mod windows_server;
mod workers;

/// What the user sees of a run.
struct Seen {
    all_ok: bool,
    outcome: RunOutcome,
    stdout: String,
    warnings: Vec<String>,
    /// The lines of the errors, oldest first.
    errors: Vec<String>,
}

impl Seen {
    /// The last line of the output.
    fn summary(&self) -> &str {
        self.stdout.lines().last().unwrap()
    }
}

fn config(server: &TestServer, source: &Path, destination: &str) -> CopyConfig {
    CopyConfig {
        sources: vec![source.to_owned()],
        destination: server.target(destination),
        port: server.port(),
        identity: None,
        recursive: false,
        compare: CompareMode::All,
        verify: false,
        preserve_timestamp: false,
        dry_run: false,
        workers: 1,
        progress: false,
        verbose: true,
    }
}

/// The settings of a run that copies the `sources` of `machine`, folders included.
fn config_for(
    server: &TestServer,
    machine: &Machine,
    sources: &[&str],
    destination: &str,
) -> CopyConfig {
    CopyConfig {
        sources: sources.iter().map(|source| machine.path(source)).collect(),
        recursive: true,
        ..config(server, Path::new(""), destination)
    }
}

async fn run_and_watch(config: &CopyConfig, machine: &Machine) -> Seen {
    run_with(config, machine, Arc::default).await
}

/// Runs and calls `after_login` between the login and the first request about a file. It returns the
/// flag that says that somebody pressed Ctrl+C.
async fn run_with(
    config: &CopyConfig,
    machine: &Machine,
    after_login: impl FnOnce() -> Arc<AtomicBool>,
) -> Seen {
    let log = LogCapture::start_with_log_records();
    let mut stdout = Vec::new();
    let result = run(config, &machine.environment, &mut stdout, after_login).await;
    Seen {
        all_ok: result.all_ok,
        outcome: result.outcome,
        stdout: String::from_utf8(stdout).unwrap(),
        warnings: log.at("WARN", ""),
        errors: log.at("ERROR", ""),
    }
}

/// Copies the `sources` of `machine`, folders included.
async fn copy_all(
    server: &TestServer,
    machine: &Machine,
    sources: &[&str],
    destination: &str,
) -> Seen {
    run_and_watch(&config_for(server, machine, sources, destination), machine).await
}

/// The paths on the server of the first and the second file of [`three_files`].
const B: &str = "/home/tester/b.txt";
const C: &str = "/home/tester/c.txt";

/// The settings of a run that copies `b.txt`, `c.txt`, and `d.txt` to the home folder, in this order.
/// They have one, two, and three bytes.
fn three_files(server: &TestServer, machine: &Machine) -> CopyConfig {
    for (name, content) in [("b.txt", "b"), ("c.txt", "cc"), ("d.txt", "ddd")] {
        machine.write_file(name, content);
    }
    config_for(server, machine, &["b.txt", "c.txt", "d.txt"], "")
}

/// The files in the home folder on the server, with `/` between the names, in the order of the
/// alphabet.
fn files_on(server: &TestServer) -> Vec<String> {
    let home = server.local_path(HOME);
    let mut files: Vec<String> = list_all_files_recursively(&home)
        .map(|path| {
            let names: Vec<_> = path.strip_prefix(&home).unwrap().iter().collect();
            names.join("/".as_ref()).into_string().unwrap()
        })
        .collect();
    files.sort_unstable();
    files
}

/// A time in the past, in seconds since 1970.
const A_TIME: u64 = 1_000_000_000;

/// Sets the modification time of the file `path`.
fn set_modified(path: &Path, time: SystemTime) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// Writes the file `path` with a modification time that is `seconds` after [`A_TIME`].
fn write_with_time(path: &Path, content: &str, seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    set_modified(path, UNIX_EPOCH + Duration::from_secs(A_TIME + seconds));
}

/// Copies a local file `a.txt` with the text `hello` to `destination`.
async fn copy_hello(server: &TestServer, machine: &Machine, destination: &str) -> Seen {
    let source = machine.write_file("a.txt", "hello");
    run_and_watch(&config(server, &source, destination), machine).await
}

#[rstest]
#[case::name_of_the_file("/home/tester/b.txt", "b.txt")]
#[case::name_in_home("b.txt", "b.txt")]
#[case::empty("", "a.txt")]
#[case::home("~", "a.txt")]
#[case::folder("/home/tester/docs", "docs/a.txt")]
#[case::folder_with_a_slash("/home/tester/docs/", "docs/a.txt")]
#[case::folder_in_home("docs", "docs/a.txt")]
#[case::folder_after_a_tilde("~/docs/", "docs/a.txt")]
#[tokio::test]
async fn a_new_file_lands_where_the_destination_says(
    #[case] destination: &str,
    #[case] expected: &str,
) {
    let (server, machine) = start(Setup::default()).await;
    fs::create_dir(server.local_path("docs")).unwrap();

    let seen = copy_hello(&server, &machine, destination).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(fs::read(server.local_path(expected)).unwrap(), b"hello");
    let source = machine.write_file("a.txt", "hello");
    assert_eq!(
        seen.stdout,
        format!(
            "copy {} (new)\nCopied 1 file (5 bytes), skipped 0, failed 0.\n",
            shown_path(&source)
        )
    );
}

#[rstest]
#[case::in_the_folder("")]
#[case::by_its_name("/home/tester/a.txt")]
#[tokio::test]
async fn an_old_file_is_overwritten_and_the_line_says_so(#[case] destination: &str) {
    let (server, machine) = start(Setup::default()).await;
    fs::write(server.local_path("a.txt"), "a longer old text").unwrap();

    let seen = copy_hello(&server, &machine, destination).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(fs::read(server.local_path("a.txt")).unwrap(), b"hello");
    assert!(seen.stdout.contains("(overwrites)"), "{}", seen.stdout);
}

#[tokio::test]
async fn a_closed_stdout_does_not_stop_the_copy() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.write_file("a.txt", "hello");

    let result = run(
        &config(&server, &source, ""),
        &machine.environment,
        ClosedPipe,
        Arc::default,
    )
    .await;

    assert!(result.all_ok);
    assert_eq!(fs::read(server.local_path("a.txt")).unwrap(), b"hello");
}

#[tokio::test]
async fn a_file_in_a_folder_that_does_not_exist_fails_with_the_text_of_the_server() {
    let (server, machine) = start(Setup::default()).await;

    let seen = copy_hello(&server, &machine, "typo/b.txt").await;

    assert!(!seen.all_ok);
    assert!(
        seen.stdout
            .ends_with("Copied 0 files (0 bytes), skipped 0, failed 1.\n"),
        "{}",
        seen.stdout
    );
    assert!(seen.errors[0].contains("No such file"), "{:?}", seen.errors);
}

#[tokio::test]
async fn a_folder_with_the_name_of_the_file_is_a_failure_of_the_file() {
    let (server, machine) = start(Setup::default()).await;
    fs::create_dir(server.local_path("a.txt")).unwrap();

    let seen = copy_hello(&server, &machine, "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.stdout,
        "Copied 0 files (0 bytes), skipped 0, failed 1.\n"
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("there is a folder with that name"),
        "{:?}",
        seen.errors
    );
}

#[tokio::test]
async fn a_refused_look_at_the_destination_is_a_failure_of_the_file() {
    let fault = Fault::Refuse("Permission\u{1b}c denied");
    let (server, machine) = start(Setup::with_fault(Operation::Stat, fault)).await;

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.stdout,
        "Copied 0 files (0 bytes), skipped 0, failed 1.\n"
    );
    let error = &seen.errors[0];
    assert!(
        error
            .contains(r"cannot look at /home/tester/b.txt on the server: Permission\u{1b}c denied"),
        "{error}"
    );
}

#[tokio::test]
async fn a_server_that_does_not_tell_the_home_folder_stops_the_run() {
    let fault = Fault::Refuse("Failure");
    let (server, machine) = start(Setup::with_fault(Operation::RealPath, fault)).await;

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert!(
        seen.errors[0].contains("cannot find the home folder on the server: Failure"),
        "{:?}",
        seen.errors
    );
}

#[rstest]
#[case::home(Operation::RealPath)]
#[case::destination(Operation::Stat)]
#[tokio::test]
async fn a_server_that_does_not_answer_a_request_stops_the_run(#[case] operation: Operation) {
    let (server, mut machine) = start(Setup::with_fault(operation, Fault::Silence)).await;
    machine.environment.limits.request_seconds = 1;
    let started = Instant::now();

    let seen = copy_hello(&server, &machine, "b.txt").await;

    // The SFTP client has a limit of its own, which is ten seconds.
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the connection was lost: Timeout"),
        "{:?}",
        seen.errors
    );
}

#[tokio::test]
async fn a_server_that_goes_silent_during_the_start_of_sftp_stops_the_run() {
    let fault = Fault::Silence;
    let (server, mut machine) = start(Setup::with_fault(Operation::StartSftp, fault)).await;
    machine.environment.limits.keepalive = Duration::from_millis(50);

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert!(
        seen.errors[0].contains("the connection was lost"),
        "{:?}",
        seen.errors
    );
}

#[tokio::test]
async fn a_late_refusal_counts_as_failed_and_names_the_incomplete_file() {
    let fault = Fault::Refuse("Failure");
    let (server, machine) = start(Setup::with_fault(Operation::Write, fault)).await;

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(!seen.all_ok);
    assert!(
        seen.stdout
            .ends_with("Copied 0 files (0 bytes), skipped 0, failed 1.\n"),
        "{}",
        seen.stdout
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("incomplete on the server"),
        "{:?}",
        seen.errors
    );
}

/// The request to open the file on the server empties it, and with it the source.
#[tokio::test]
async fn a_file_that_is_copied_onto_itself_counts_as_failed() {
    let (server, machine) = start(Setup::default()).await;
    let source = server.local_path("a.txt");
    fs::write(&source, "the only copy").unwrap();

    let seen = run_and_watch(&config(&server, &source, "a.txt"), &machine).await;

    assert!(!seen.all_ok);
    assert!(
        seen.stdout
            .ends_with("Copied 0 files (0 bytes), skipped 0, failed 1.\n"),
        "{}",
        seen.stdout
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("from 13 to 0 bytes"),
        "{:?}",
        seen.errors
    );
}

#[rstest]
#[case::open(Operation::Open)]
#[case::write(Operation::Write)]
#[case::close(Operation::Close)]
#[tokio::test]
async fn a_connection_that_drops_during_a_write_stops_the_run(#[case] operation: Operation) {
    let fault = Fault::HangUp("server is going down");
    let (server, machine) = start(Setup::with_fault(operation, fault)).await;

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(!seen.all_ok);
    assert!(
        seen.stdout.ends_with(
            "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 1, not reached 0.\n"
        ),
        "{}",
        seen.stdout
    );
    assert_eq!(seen.errors.len(), 2, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("incomplete on the server"),
        "{:?}",
        seen.errors
    );
    assert!(
        seen.errors[1].contains("the server said: server is going down"),
        "{:?}",
        seen.errors
    );
}

/// The source or the key file is wrong, so the server hears nothing.
#[rstest]
#[case::missing_source("missing.txt", None, "cannot read the source")]
#[case::folder(".ssh", None, "is a folder")]
#[case::missing_identity("a.txt", Some("no-key"), "cannot read the private key")]
#[tokio::test]
async fn a_wrong_local_path_stops_the_run_before_it_connects(
    #[case] source: &str,
    #[case] identity: Option<&str>,
    #[case] expected: &str,
) {
    let server = TestServer::start(Setup::default()).await;
    // The question about the unknown server would be the first sign of a connection.
    let machine = Machine::with_terminal(&["yes", PASSWORD]);
    machine.write_ssh_file("known_hosts", "");
    let home = machine.write_file("a.txt", "hello");
    let home = home.parent().unwrap();
    let config = CopyConfig {
        identity: identity.map(PathBuf::from),
        ..config(&server, &home.join(source), "")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(seen.errors[0].contains(expected), "{:?}", seen.errors);
    assert!(machine.prompt.texts().is_empty(), "the tool connected");
}

#[tokio::test]
async fn the_log_tells_the_decision_with_both_sides() {
    let (server, machine) = start(Setup::default()).await;
    fs::write(server.local_path("a.txt"), "old").unwrap();
    let source = machine.write_file("a.txt", "hello");
    let log = LogCapture::start_with_log_records();

    let result = run(
        &config(&server, &source, "~"),
        &machine.environment,
        std::io::sink(),
        Arc::default,
    )
    .await;

    assert!(result.all_ok);
    let lines = log.at("DEBUG", "");
    let find = |part: &str| {
        lines
            .iter()
            .find(|line| line.contains(part))
            .unwrap_or_else(|| panic!("{part} in {lines:?}"))
    };
    assert!(find("destination path=").contains(HOME));
    let decision = find("file decided");
    for part in [
        "decision=\"copy\"",
        "reason=overwrites",
        "local_size=5",
        "local_time=",
        "server_size=3",
        "server_time=",
    ] {
        assert!(decision.contains(part), "{part} in {decision}");
    }
    assert!(find("step started step=\"scan\"").contains("sources=1"));
    assert!(find("step ended step=\"scan\"").contains("files=1 bytes=5"));
    assert!(find("step started step=\"list\"").contains("files=1 bytes=5"));
    assert!(find("step started step=\"create folders\"").contains("folders=0"));
    assert!(find("step started step=\"upload\"").contains("files=1 bytes=5"));
    for step in ["scan", "list", "create folders", "upload"] {
        assert!(find(&format!("step ended step=\"{step}\"")).contains("elapsed_ms="));
    }
}

#[tokio::test]
async fn one_file_needs_few_requests() {
    let (server, machine) = start(Setup::default()).await;

    let seen = copy_hello(&server, &machine, "b.txt").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    let path = format!("{HOME}/b.txt");
    let requests = server.requests();
    assert_eq!(
        requests[..4],
        [
            Request::Password,
            Request::StartSftp,
            Request::RealPath(".".to_owned()),
            Request::Stat(path.clone()),
        ]
    );
    assert!(matches!(&requests[4], Request::Open { path: opened, .. } if *opened == path));
    assert_eq!(requests[5..], [Request::Write(5), Request::Close]);
}
