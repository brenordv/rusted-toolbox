//! Runs that leave some of the files on the server alone.

use super::*;
use crate::models::RemoteFile;
use crate::test_support::Session;
use russh_sftp::protocol::File as SftpFile;

/// The settings of a run that copies the folder `docs` to the home folder, by the rule `compare`.
pub(super) fn docs_config(
    server: &TestServer,
    machine: &Machine,
    compare: CompareMode,
) -> CopyConfig {
    CopyConfig {
        compare,
        ..config_for(server, machine, &["docs"], "")
    }
}

/// How many times a file was opened on the server.
pub(super) fn opened_files(server: &TestServer) -> usize {
    let requests = server.requests().into_iter();
    requests
        .filter(|request| matches!(request, Request::Open { .. }))
        .count()
}

/// Copies `docs` two times with `compare: Times`. The local files have a time with a part of a second.
async fn sync_twice(preserve_timestamp: bool) -> (TestServer, Seen) {
    let (server, machine) = start(Setup::default()).await;
    machine.answer_again(PASSWORD);
    let time = UNIX_EPOCH + Duration::from_secs(A_TIME) + Duration::from_millis(900);
    for file in ["docs/a.txt", "docs/deep/b.txt"] {
        set_modified(&machine.write_file(file, "hello"), time);
    }
    let config = CopyConfig {
        preserve_timestamp,
        ..docs_config(&server, &machine, CompareMode::Times)
    };

    let first = run_and_watch(&config, &machine).await;
    assert!(first.all_ok, "{:?}", first.errors);
    assert_eq!(opened_files(&server), 2);
    let second = run_and_watch(&config, &machine).await;
    assert!(second.all_ok, "{:?}", second.errors);
    (server, second)
}

#[tokio::test]
async fn a_second_sync_with_preserved_times_opens_no_file() {
    let (server, second) = sync_twice(true).await;

    assert_eq!(
        second.stdout,
        "Copied 0 files (0 bytes), skipped 2, failed 0.\n"
    );
    assert_eq!(opened_files(&server), 2);
}

#[tokio::test]
async fn a_second_sync_without_preserved_times_copies_everything_again() {
    let (server, second) = sync_twice(false).await;

    assert_eq!(
        second.summary(),
        "Copied 2 files (10 bytes), skipped 0, failed 0."
    );
    assert_eq!(second.stdout.matches("(time differs)").count(), 2);
    assert_eq!(opened_files(&server), 4);
}

/// Local: `docs` with four files of five bytes. The server has the first three of them, and one is the
/// same.
async fn start_with_differences() -> (TestServer, Machine) {
    let (server, machine) = start(Setup::default()).await;
    for name in ["same", "size", "time", "missing"] {
        write_with_time(&machine.path("docs").join(name), "local", 0);
    }
    for (name, content, seconds) in [
        ("same", "other", 0),
        ("size", "longer", 0),
        ("time", "other", 60),
    ] {
        write_with_time(&server.local_path("docs").join(name), content, seconds);
    }
    (server, machine)
}

/// Checks the names and the content of files in the folder `docs` on the server.
pub(super) fn assert_docs(server: &TestServer, expected: [(&str, &str); 4]) {
    for (name, content) in expected {
        let path = server.local_path("docs").join(name);
        assert_eq!(fs::read_to_string(path).unwrap(), content, "{name}");
    }
}

/// The local file is older than the one on the server, and the server gets it all the same.
#[tokio::test]
async fn a_sync_copies_what_differs_and_says_why() {
    let (server, machine) = start_with_differences().await;

    let config = docs_config(&server, &machine, CompareMode::Times);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 3 files (15 bytes), skipped 1, failed 0."
    );
    for line in [
        "size (size differs)",
        "time (time differs)",
        "missing (new)",
    ] {
        assert!(seen.stdout.contains(line), "{line} in {}", seen.stdout);
    }
    let expected = [
        ("same", "other"),
        ("size", "local"),
        ("time", "local"),
        ("missing", "local"),
    ];
    assert_docs(&server, expected);
}

#[tokio::test]
async fn ignore_existing_copies_only_what_is_missing() {
    let (server, machine) = start_with_differences().await;

    let config = docs_config(&server, &machine, CompareMode::Missing);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (5 bytes), skipped 3, failed 0."
    );
    assert_eq!(seen.stdout.lines().count(), 2, "{}", seen.stdout);
    let expected = [
        ("same", "other"),
        ("size", "longer"),
        ("time", "other"),
        ("missing", "local"),
    ];
    assert_docs(&server, expected);
}

#[rstest]
#[case::sync(CompareMode::Times)]
#[case::ignore_existing(CompareMode::Missing)]
#[tokio::test]
async fn one_file_with_a_new_name_is_skipped_too(#[case] compare: CompareMode) {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.path("a.txt");
    write_with_time(&source, "local", 0);
    write_with_time(&server.local_path("b.txt"), "other", 0);
    let config = CopyConfig {
        compare,
        ..config(&server, &source, "b.txt")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        "Copied 0 files (0 bytes), skipped 1, failed 0.\n"
    );
    assert_eq!(fs::read(server.local_path("b.txt")).unwrap(), b"other");
}

/// The listing tells the size and the time of the link itself.
#[cfg(unix)]
#[tokio::test]
async fn a_link_on_the_server_is_compared_by_what_it_points_to() {
    use std::os::unix::fs::symlink;
    let (server, machine) = start(Setup::default()).await;
    write_with_time(&machine.path("docs/a.txt"), "local", 0);
    write_with_time(&server.local_path("target"), "other", 0);
    fs::create_dir(server.local_path("docs")).unwrap();
    symlink(server.local_path("target"), server.local_path("docs/a.txt")).unwrap();

    let config = docs_config(&server, &machine, CompareMode::Times);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 1, failed 0."
    );
}

/// The server ignores letter case, and lists the file with the letters that it got first.
#[tokio::test]
async fn ignore_existing_skips_a_file_that_the_server_has_in_other_letters() {
    let setup = Setup {
        change_listing: |names| {
            for name in names {
                name.filename = name.filename.to_uppercase();
            }
        },
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "local");
    write_with_time(&server.local_path("docs/a.txt"), "other", 0);

    let config = docs_config(&server, &machine, CompareMode::Missing);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        "Copied 0 files (0 bytes), skipped 1, failed 0.\n"
    );
    assert_eq!(opened_files(&server), 0);
}

/// A server whose listings do not have `a.txt`, like one that gets the file after the listing.
fn without_a_in_the_listing() -> Setup {
    Setup {
        change_listing: |names: &mut Vec<SftpFile>| names.retain(|name| name.filename != *"a.txt"),
        ..Setup::default()
    }
}

#[tokio::test]
async fn ignore_existing_never_overwrites_a_file_that_appears_after_the_listing() {
    let (server, machine) = start(without_a_in_the_listing()).await;
    machine.write_file("docs/a.txt", "local");
    write_with_time(&server.local_path("docs/a.txt"), "other", 0);

    let config = docs_config(&server, &machine, CompareMode::Missing);
    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let error = &seen.errors[0];
    assert!(
        error.contains("Failure. The server may have a file with that name already"),
        "{error}"
    );
    assert!(!error.contains("incomplete"), "{error}");
    let content = fs::read(server.local_path("docs/a.txt")).unwrap();
    assert_eq!(content, b"other");
}

/// The server gives the reason, and it is not a file with that name.
#[tokio::test]
async fn ignore_existing_does_not_blame_another_file_for_a_missing_folder() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.write_file("a.txt", "local");
    let config = CopyConfig {
        compare: CompareMode::Missing,
        ..config(&server, &source, "typo/b.txt")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let error = &seen.errors[0];
    assert!(error.contains("No such file"), "{error}");
    assert!(!error.contains("already"), "{error}");
}

#[rstest]
#[case::all(CompareMode::All)]
#[case::sync(CompareMode::Times)]
#[tokio::test]
async fn the_other_runs_overwrite_a_file_that_appears_after_the_listing(
    #[case] compare: CompareMode,
) {
    let (server, machine) = start(without_a_in_the_listing()).await;
    machine.write_file("docs/a.txt", "local");
    write_with_time(&server.local_path("docs/a.txt"), "other", 0);

    let config = docs_config(&server, &machine, compare);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    let content = fs::read(server.local_path("docs/a.txt")).unwrap();
    assert_eq!(content, b"local");
}

#[tokio::test]
async fn a_skipped_file_next_to_a_folder_that_fails_counts_once() {
    let fault = Fault::Refuse("Failure");
    let (server, machine) = start(Setup::with_fault(Operation::MakeFolder, fault)).await;
    machine.write_file("docs/a.txt", "a");
    machine.write_file("docs/new/b.txt", "b");
    machine.write_file("docs/new/c.txt", "c");
    write_with_time(&server.local_path("docs/a.txt"), "old", 0);

    let config = docs_config(&server, &machine, CompareMode::Missing);
    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 1, failed 2."
    );
}

/// Another program can create `docs` and `a.txt` in the time between two looks of the tool.
#[tokio::test]
async fn a_skipped_file_in_a_folder_that_fails_counts_once() {
    let fault = Fault::Refuse("Failure");
    let session = Session::start(Setup::with_fault(Operation::MakeFolder, fault)).await;
    session.machine.write_file("docs/a.txt", "a");
    session.machine.write_file("docs/b.txt", "b");
    let config = docs_config(&session.server, &session.machine, CompareMode::Missing);
    let tree = scan(&config.sources, config.recursive).unwrap();
    let found = RemoteFile {
        size: Some(1),
        modified: None,
        mode: None,
    };
    let existing = Existing::from([("docs/a.txt".to_owned(), Ok(RemoteEntry::File(found)))]);
    let mut stdout = Vec::new();
    let mut report = Report::new(&mut stdout, false, false);

    session
        .tree_copy(&config, &mut report, &mut Workers::default())
        .run(tree, existing)
        .await
        .unwrap();
    report.finish();

    assert_eq!(
        String::from_utf8(stdout).unwrap(),
        "Copied 0 files (0 bytes), skipped 1, failed 1.\n"
    );
}

#[tokio::test]
async fn the_log_tells_about_a_skipped_file() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.write_file("a.txt", "hello");
    fs::write(server.local_path("a.txt"), "old").unwrap();
    let config = CopyConfig {
        compare: CompareMode::Missing,
        ..config(&server, &source, "")
    };
    let log = LogCapture::start_with_log_records();

    let result = run(&config, &machine.environment, std::io::sink(), Arc::default).await;

    assert!(result.all_ok);
    let decisions = log.at("DEBUG", "file decided");
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    for part in ["decision=\"skip\"", "local_size=5", "server_size=3"] {
        assert!(decisions[0].contains(part), "{part} in {decisions:?}");
    }
    assert!(!decisions[0].contains("reason="), "{decisions:?}");
}
