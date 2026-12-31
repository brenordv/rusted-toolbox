use super::*;
use crate::models::{CopyReason, LocalFile, RemoteFile};
use crate::test_server::{Fault, Operation, Request, Setup};
use crate::test_support::{Screen, Session, read_source, step_error};
use common_cli::test_log::LogCapture;
use rstest::rstest;
use std::fs;
use std::path::PathBuf;

/// More than all the writes that wait for an answer at the same time.
const LARGE: usize = 3 * 1024 * 1024 + 17;

const REMOTE: &str = "/home/tester/a.txt";

/// The copy of `local` to [`REMOTE`].
fn to_remote(local: &LocalFile) -> FileCopy {
    FileCopy {
        local: local.clone(),
        remote: REMOTE.to_owned(),
        existing: None,
        reason: CopyReason::New,
        must_be_new: false,
    }
}

/// For a copy whose progress does not matter.
fn no_progress() -> FileProgress {
    Progress::hidden().file(0)
}

impl Session {
    /// Copies `local` to [`REMOTE`].
    async fn copy(&self, local: &LocalFile) -> Result<u64, Failure> {
        let copy = to_remote(local);
        upload(&self.sftp, &copy, None, &mut no_progress(), || {}).await
    }

    /// Copies a local file with `content` to [`REMOTE`].
    async fn upload(&self, content: &[u8]) -> Result<u64, Failure> {
        let local = read_source(&self.machine.write_file("a.txt", content)).unwrap();
        self.copy(&local).await
    }

    fn remote_file(&self) -> PathBuf {
        self.server.local_path(REMOTE)
    }
}

/// `size` bytes without a short pattern, so that a lost or repeated piece shows.
fn bytes(size: usize) -> Vec<u8> {
    (0..size).map(|index| (index % 251) as u8).collect()
}

/// The error of a copy that left the file on the server alone.
fn untouched(result: Result<u64, Failure>) -> String {
    let error = step_error(result);
    assert!(!error.contains("incomplete"), "{error}");
    error
}

/// The error of a copy that left a part of the file on the server.
fn incomplete(result: Result<u64, Failure>) -> String {
    let error = step_error(result);
    assert!(
        error.contains("The file is incomplete on the server"),
        "{error}"
    );
    error
}

#[rstest]
#[case::empty(0)]
#[case::small(5)]
#[case::one_piece(PIECE_SIZE)]
#[case::large(LARGE)]
#[tokio::test]
async fn the_bytes_of_a_new_file_arrive(#[case] size: usize) {
    let session = Session::start(Setup::default()).await;
    let content = bytes(size);

    let sent = session.upload(&content).await.unwrap();

    assert_eq!(sent, size as u64);
    assert!(fs::read(session.remote_file()).unwrap() == content);
    assert_eq!(session.server.requests().last(), Some(&Request::Close));
}

#[tokio::test]
async fn a_longer_file_on_the_server_is_cut() {
    let session = Session::start(Setup::default()).await;
    fs::write(session.remote_file(), bytes(LARGE)).unwrap();

    session.upload(b"short").await.unwrap();

    assert_eq!(fs::read(session.remote_file()).unwrap(), b"short");
}

#[cfg(unix)]
#[tokio::test]
async fn a_new_file_gets_the_mode_and_an_old_one_keeps_its_own() {
    use crate::test_support::mode_of;
    use std::os::unix::fs::PermissionsExt;
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("tool", "x");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4700)).unwrap();
    let local = read_source(&path).unwrap();

    session.copy(&local).await.unwrap();
    assert_eq!(mode_of(&session.remote_file()), 0o700);

    fs::set_permissions(session.remote_file(), fs::Permissions::from_mode(0o640)).unwrap();
    session.copy(&local).await.unwrap();
    assert_eq!(mode_of(&session.remote_file()), 0o640);
}

#[tokio::test]
async fn the_open_request_has_the_mode_of_the_local_file() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "x");
    let local = LocalFile {
        mode: Some(0o640),
        ..read_source(&path).unwrap()
    };

    session.copy(&local).await.unwrap();

    let opened = Request::Open {
        path: REMOTE.to_owned(),
        flags: (OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE).bits(),
        mode: Some(0o640),
    };
    assert!(
        session.server.requests().contains(&opened),
        "{:?}",
        session.server.requests()
    );
}

#[tokio::test]
async fn a_file_that_must_be_new_arrives() {
    let session = Session::start(Setup::default()).await;
    let local = read_source(&session.machine.write_file("a.txt", "hello")).unwrap();
    let copy = FileCopy {
        must_be_new: true,
        ..to_remote(&local)
    };

    let sent = upload(&session.sftp, &copy, None, &mut no_progress(), || {})
        .await
        .unwrap();

    assert_eq!(sent, 5);
    assert_eq!(fs::read(session.remote_file()).unwrap(), b"hello");
}

#[tokio::test]
async fn a_file_that_must_be_new_never_replaces_another_one() {
    let session = Session::start(Setup::default()).await;
    fs::write(session.remote_file(), "old").unwrap();
    let local = read_source(&session.machine.write_file("a.txt", "hello")).unwrap();
    let copy = FileCopy {
        must_be_new: true,
        ..to_remote(&local)
    };

    let error = untouched(upload(&session.sftp, &copy, None, &mut no_progress(), || {}).await);

    let expected = "failed to open the file on the server: Failure. The server may have a file with that \
                    name already";
    assert!(error.contains(expected), "{error}");
    assert!(error.contains(REMOTE), "{error}");
    assert_eq!(fs::read(session.remote_file()).unwrap(), b"old");
}

#[tokio::test]
async fn a_local_file_that_cannot_be_opened_leaves_the_server_alone() {
    let session = Session::start(Setup::default()).await;
    fs::write(session.remote_file(), "old").unwrap();
    let path = session.machine.write_file("a.txt", "x");
    let local = read_source(&path).unwrap();
    fs::remove_file(&path).unwrap();

    let copy = to_remote(&local);
    let result = upload(&session.sftp, &copy, None, &mut no_progress(), || {
        panic!("it is open on the server")
    })
    .await;
    let error = untouched(result);

    assert!(error.contains("failed to open the local file"), "{error}");
    assert!(error.contains("a.txt"), "{error}");
    assert_eq!(fs::read(session.remote_file()).unwrap(), b"old");
}

/// Unix opens a folder like a file, and only the read fails.
#[cfg(unix)]
#[tokio::test]
async fn a_local_file_that_cannot_be_read_is_incomplete_on_the_server() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "x");
    let local = read_source(&path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();

    let error = incomplete(session.copy(&local).await);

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
    let session = Session::start(Setup::with_fault(Operation::Open, fault)).await;
    let local = read_source(&session.machine.write_file("a.txt", "x")).unwrap();
    let copy = FileCopy {
        existing: Some(RemoteFile {
            size: Some(1),
            modified: None,
            mode,
        }),
        ..to_remote(&local)
    };

    let error = untouched(upload(&session.sftp, &copy, None, &mut no_progress(), || {}).await);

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
    let session = Session::start(Setup::with_fault(Operation::Write, Fault::Refuse(text))).await;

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
    let session = Session::start(Setup::with_fault(Operation::Write, fault)).await;

    let error = incomplete(session.upload(&bytes(LARGE)).await);

    assert!(error.contains("failed to write: Failure"), "{error}");
}

#[tokio::test]
async fn a_refused_close_is_incomplete() {
    let fault = Fault::Refuse("Disk quota exceeded");
    let session = Session::start(Setup::with_fault(Operation::Close, fault)).await;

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
async fn a_lost_connection_is_no_failure_of_the_file_and_gives_the_reason(
    #[case] operation: Operation,
    #[case] size: usize,
) {
    let fault = Fault::HangUp("server is going down");
    let mut session = Session::start(Setup::with_fault(operation, fault)).await;
    let local = read_source(&session.machine.write_file("a.txt", bytes(size))).unwrap();
    let copy = to_remote(&local);
    let mut progress = no_progress();
    let mut is_open = false;

    let result = upload(&session.sftp, &copy, None, &mut progress, || is_open = true).await;
    let lost = match result {
        Err(Failure::Connection(lost)) => lost,
        other => panic!("{other:?}"),
    };

    assert!(is_open, "the file is incomplete on the server");
    assert_eq!(
        session.connection.lost(lost).await.to_string(),
        "the connection was lost: the server said: server is going down"
    );
}

#[tokio::test]
async fn a_file_that_changed_its_size_gives_a_warning() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "first");
    let local = read_source(&path).unwrap();
    session.machine.write_file("a.txt", "second text");
    let log = LogCapture::start_with_log_records();

    let sent = session.copy(&local).await.unwrap();

    assert_eq!(sent, 11);
    let warnings = log.at("WARN", "");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("from 5 to 11 bytes"), "{warnings:?}");
}

#[tokio::test]
async fn the_progress_bar_is_away_while_a_warning_is_printed() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "first");
    let copy = to_remote(&LocalFile {
        modified: Some(-1),
        ..read_source(&path).unwrap()
    });
    session.machine.write_file("a.txt", "second text");
    let screen = Screen::default();
    let progress = Progress::hidden();
    progress.draw_on(&screen);
    progress.upload(1, 5).unwrap();

    upload(&session.sftp, &copy, None, &mut progress.file(5), || {})
        .await
        .unwrap();
    assert_eq!(screen.times_cleared(), 1);

    set_time(&session.sftp, &copy, &progress).await.unwrap();
    assert_eq!(screen.times_cleared(), 2);
}

/// OpenSSH takes 2 MiB on one channel before the client must wait.
#[tokio::test]
async fn a_large_file_does_not_wait_for_the_first_answers() {
    let session = Session::start(Setup::with_fault(Operation::Write, Fault::Silence)).await;
    let local = read_source(&session.machine.write_file("a.txt", bytes(LARGE))).unwrap();
    let copy = to_remote(&local);
    let progress = Progress::hidden();
    let mut part = progress.file(local.size);
    let most_is_sent = async {
        while progress.bytes().0 < 1_500_000 {
            tokio::task::yield_now().await;
        }
    };

    tokio::select! {
        result = upload(&session.sftp, &copy, None, &mut part, || {}) => panic!("{result:?}"),
        () = most_is_sent => {}
    }
}

/// The local file changed after the scan, and the server has what was sent.
#[tokio::test]
async fn the_hash_is_the_one_of_the_bytes_that_were_sent() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "first");
    let local = read_source(&path).unwrap();
    let content = bytes(LARGE);
    session.machine.write_file("a.txt", &content);
    let copy = to_remote(&local);
    let mut progress = no_progress();
    let mut hasher = Sha256::new();

    upload(
        &session.sftp,
        &copy,
        Some(&mut hasher),
        &mut progress,
        || {},
    )
    .await
    .unwrap();

    assert_eq!(hasher.finalize(), Sha256::digest(&content));
    assert!(fs::read(session.remote_file()).unwrap() == content);
}

#[tokio::test]
async fn a_file_that_got_shorter_is_incomplete() {
    let session = Session::start(Setup::default()).await;
    let path = session.machine.write_file("a.txt", "a long text");
    let local = read_source(&path).unwrap();
    session.machine.write_file("a.txt", "short");

    let error = incomplete(session.copy(&local).await);

    assert!(error.contains("from 11 to 5 bytes"), "{error}");
    assert!(error.contains(REMOTE), "{error}");
    assert!(error.contains("incomplete on the server"), "{error}");
}
