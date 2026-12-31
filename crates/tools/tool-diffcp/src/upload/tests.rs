use super::*;
use crate::connection::Connection;
use crate::local_scan::read_source;
use crate::test_server::{Fault, Operation, Request, Setup, TestServer};
use crate::test_support::{Machine, PASSWORD, ed25519_key};
use common_cli::test_log::LogCapture;
use rstest::rstest;
use std::fs;
use std::path::PathBuf;

/// More than all the writes that wait for an answer at the same time.
const LARGE: usize = 3 * 1024 * 1024 + 17;

const REMOTE: &str = "/home/tester/a.txt";

/// A machine with an SFTP session.
struct Session {
    server: TestServer,
    machine: Machine,
    connection: Connection,
    sftp: SftpSession,
}

async fn start(setup: Setup) -> Session {
    let server = TestServer::start(setup).await;
    let machine = Machine::with_terminal(&[PASSWORD]).trusting(&server, &[ed25519_key()]);
    let mut connection = machine.connect(&server).await.unwrap();
    let sftp = connection.open_sftp().await.unwrap();
    Session {
        server,
        machine,
        connection,
        sftp,
    }
}

impl Session {
    /// Copies a local file with `content` to [`REMOTE`].
    async fn upload(&self, content: &[u8]) -> Result<u64, CopyFailure> {
        let local = read_source(&self.machine.write_file("a.txt", content)).unwrap();
        upload(&self.sftp, &local, REMOTE, None).await
    }

    fn remote_file(&self) -> PathBuf {
        self.server.local_path(REMOTE)
    }
}

/// `size` bytes without a short pattern, so that a lost or repeated piece shows.
fn bytes(size: usize) -> Vec<u8> {
    (0..size).map(|index| (index % 251) as u8).collect()
}

fn untouched(result: Result<u64, CopyFailure>) -> String {
    match result {
        Err(CopyFailure::Untouched(error)) => format!("{error:#}"),
        other => panic!("{other:?}"),
    }
}

fn incomplete(result: Result<u64, CopyFailure>) -> String {
    match result {
        Err(CopyFailure::Incomplete(error)) => format!("{error:#}"),
        other => panic!("{other:?}"),
    }
}

#[rstest]
#[case::empty(0)]
#[case::small(5)]
#[case::one_piece(PIECE_SIZE)]
#[case::large(LARGE)]
#[tokio::test]
async fn the_bytes_of_a_new_file_arrive(#[case] size: usize) {
    let session = start(Setup::default()).await;
    let content = bytes(size);

    let sent = session.upload(&content).await.unwrap();

    assert_eq!(sent, size as u64);
    assert!(fs::read(session.remote_file()).unwrap() == content);
    assert_eq!(session.server.requests().last(), Some(&Request::Close));
}

#[tokio::test]
async fn a_longer_file_on_the_server_is_cut() {
    let session = start(Setup::default()).await;
    fs::write(session.remote_file(), bytes(LARGE)).unwrap();

    session.upload(b"short").await.unwrap();

    assert_eq!(fs::read(session.remote_file()).unwrap(), b"short");
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_file_gets_the_mode_and_an_old_one_keeps_its_own() {
    use std::os::unix::fs::PermissionsExt;
    let session = start(Setup::default()).await;
    let path = session.machine.write_file("tool", "x");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4700)).unwrap();
    let local = read_source(&path).unwrap();
    let mode = || {
        fs::metadata(session.remote_file())
            .unwrap()
            .permissions()
            .mode()
            & 0o7777
    };

    upload(&session.sftp, &local, REMOTE, None).await.unwrap();
    assert_eq!(mode(), 0o700);

    fs::set_permissions(session.remote_file(), fs::Permissions::from_mode(0o640)).unwrap();
    upload(&session.sftp, &local, REMOTE, None).await.unwrap();
    assert_eq!(mode(), 0o640);
}

#[tokio::test]
async fn the_open_request_has_the_mode_of_the_local_file() {
    let session = start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "x");
    let local = LocalFile {
        mode: Some(0o640),
        ..read_source(&path).unwrap()
    };

    upload(&session.sftp, &local, REMOTE, None).await.unwrap();

    let opened = Request::Open {
        path: REMOTE.to_owned(),
        mode: Some(0o640),
    };
    assert!(
        session.server.requests().contains(&opened),
        "{:?}",
        session.server.requests()
    );
}

#[tokio::test]
async fn a_local_file_that_cannot_be_opened_leaves_the_server_alone() {
    let session = start(Setup::default()).await;
    fs::write(session.remote_file(), "old").unwrap();
    let path = session.machine.write_file("a.txt", "x");
    let local = read_source(&path).unwrap();
    fs::remove_file(&path).unwrap();

    let error = untouched(upload(&session.sftp, &local, REMOTE, None).await);

    assert!(error.contains("failed to open the local file"), "{error}");
    assert!(error.contains("a.txt"), "{error}");
    assert_eq!(fs::read(session.remote_file()).unwrap(), b"old");
}

/// Unix opens a folder like a file, and only the read fails.
#[cfg(unix)]
#[tokio::test]
async fn a_local_file_that_cannot_be_read_is_incomplete_on_the_server() {
    let session = start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "x");
    let local = read_source(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();

    let error = incomplete(upload(&session.sftp, &local, REMOTE, None).await);

    assert!(error.contains("failed to read the local file"), "{error}");
    assert!(error.contains("incomplete on the server"), "{error}");
}

#[rstest]
#[case::read_only(Some(0o100_444), true)]
#[case::writable(Some(0o100_644), false)]
#[case::mode_not_known(None, false)]
#[tokio::test]
async fn a_refused_open_speaks_of_a_read_only_file_only_when_the_mode_says_so(
    #[case] mode: Option<u32>,
    #[case] read_only: bool,
) {
    let fault = Fault::Refuse("Permission denied");
    let session = start(Setup::with_fault(Operation::Open, fault)).await;
    let local = read_source(&session.machine.write_file("a.txt", "x")).unwrap();
    let existing = RemoteFile {
        size: Some(1),
        modified: None,
        mode,
    };

    let error = untouched(upload(&session.sftp, &local, REMOTE, Some(&existing)).await);

    assert!(
        error.contains("failed to open the file on the server: Permission denied"),
        "{error}"
    );
    assert!(error.contains(REMOTE), "{error}");
    assert_eq!(error.contains("read-only"), read_only, "{error}");
    assert!(!session.remote_file().exists());
}

#[rstest]
#[case::with_a_text("Disk\u{1b}c full", r"Disk\u{1b}c full")]
#[case::without_a_text("", "the server gave no reason")]
#[tokio::test]
async fn a_write_that_is_refused_late_is_incomplete(
    #[case] text: &'static str,
    #[case] shown: &str,
) {
    let session = start(Setup::with_fault(Operation::Write, Fault::Refuse(text))).await;

    let error = incomplete(session.upload(b"hello").await);

    assert!(
        error.contains(&format!("failed to close: {shown}")),
        "{error}"
    );
    assert!(error.contains("a.txt"), "{error}");
    assert!(error.contains(REMOTE), "{error}");
    assert!(error.contains("incomplete on the server"), "{error}");
}

#[tokio::test]
async fn a_refused_write_of_a_large_file_is_incomplete() {
    let fault = Fault::Refuse("Failure");
    let session = start(Setup::with_fault(Operation::Write, fault)).await;

    let error = incomplete(session.upload(&bytes(LARGE)).await);

    assert!(error.contains("failed to write: Failure"), "{error}");
}

#[tokio::test]
async fn a_refused_close_is_incomplete() {
    let fault = Fault::Refuse("Disk quota exceeded");
    let session = start(Setup::with_fault(Operation::Close, fault)).await;

    let error = incomplete(session.upload(b"hello").await);

    assert!(
        error.contains("failed to close: Disk quota exceeded"),
        "{error}"
    );
}

#[rstest]
#[case::open(Operation::Open, 5)]
#[case::write(Operation::Write, 5)]
#[case::write_of_a_large_file(Operation::Write, LARGE)]
#[case::close(Operation::Close, 5)]
#[tokio::test]
async fn a_lost_connection_names_the_incomplete_file_and_the_reason(
    #[case] operation: Operation,
    #[case] size: usize,
) {
    let fault = Fault::HangUp("server is going down");
    let mut session = start(Setup::with_fault(operation, fault)).await;

    let (incomplete, lost) = match session.upload(&bytes(size)).await {
        Err(CopyFailure::CutOff { incomplete, lost }) => (incomplete.to_string(), lost),
        other => panic!("{other:?}"),
    };

    assert!(incomplete.contains(REMOTE), "{incomplete}");
    assert!(
        incomplete.contains("incomplete on the server"),
        "{incomplete}"
    );
    assert_eq!(
        session.connection.lost(lost).await.to_string(),
        "the connection was lost: the server said: server is going down"
    );
}

#[tokio::test]
async fn a_file_that_changed_its_size_gives_a_warning() {
    let session = start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "first");
    let local = read_source(&path).unwrap();
    session.machine.write_file("a.txt", "second text");
    let log = LogCapture::start_with_log_records();

    let sent = upload(&session.sftp, &local, REMOTE, None).await.unwrap();

    assert_eq!(sent, 11);
    let warnings = log.at("WARN", "");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("from 5 to 11 bytes"), "{warnings:?}");
}

#[tokio::test]
async fn a_file_that_got_shorter_is_incomplete() {
    let session = start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "a long text");
    let local = read_source(&path).unwrap();
    session.machine.write_file("a.txt", "short");

    let error = incomplete(upload(&session.sftp, &local, REMOTE, None).await);

    assert!(error.contains("from 11 to 5 bytes"), "{error}");
    assert!(error.contains(REMOTE), "{error}");
    assert!(error.contains("incomplete on the server"), "{error}");
}
