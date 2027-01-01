//! Files and folders that fail while the rest arrives.

use super::*;
use russh_sftp::protocol::{File as SftpFile, FileAttributes};

/// Copies [`three_files`]. Calls `change` with the path of `c.txt` when the tool knows its size and has
/// not opened it yet.
async fn copy_three(setup: Setup, change: impl FnOnce(&Path)) -> (TestServer, Seen) {
    let (server, machine) = start(setup).await;
    let config = three_files(&server, &machine);

    let seen = run_with(&config, &machine, || {
        change(&machine.path("c.txt"));
        Arc::default()
    })
    .await;
    (server, seen)
}

/// The other two files arrived, and the one error is about `c.txt`.
fn assert_only_c_failed(server: &TestServer, seen: &Seen, reason: &str, is_incomplete: bool) {
    assert_eq!(seen.outcome, RunOutcome::Completed);
    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (4 bytes), skipped 0, failed 1."
    );
    assert_eq!(fs::read(server.local_path("b.txt")).unwrap(), b"b");
    assert_eq!(fs::read(server.local_path("d.txt")).unwrap(), b"ddd");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let error = &seen.errors[0];
    assert!(error.contains(C), "{error}");
    assert!(error.contains(reason), "{error}");
    assert_eq!(
        error.contains("incomplete on the server"),
        is_incomplete,
        "{error}"
    );
}

#[tokio::test]
async fn a_local_file_that_cannot_be_opened_leaves_the_server_alone() {
    let (server, seen) = copy_three(Setup::default(), |path| fs::remove_file(path).unwrap()).await;

    assert_only_c_failed(&server, &seen, "failed to open the local file", false);
    assert!(!server.local_path("c.txt").exists());
}

#[tokio::test]
async fn a_local_file_that_gets_shorter_is_incomplete() {
    let (server, seen) = copy_three(Setup::default(), |path| fs::write(path, "c").unwrap()).await;

    assert_only_c_failed(&server, &seen, "from 2 to 1 bytes", true);
}

/// Unix opens a folder like a file and refuses to read it.
#[cfg(unix)]
#[tokio::test]
async fn a_local_read_that_fails_leaves_an_incomplete_file() {
    let (server, seen) = copy_three(Setup::default(), |path| {
        fs::remove_file(path).unwrap();
        fs::create_dir(path).unwrap();
    })
    .await;

    assert_only_c_failed(&server, &seen, "failed to read the local file", true);
}

#[rstest]
#[case::open(Operation::Open, "failed to open the file on the server", false)]
#[case::write(Operation::Write, "failed to", true)]
#[tokio::test]
async fn a_refusal_for_one_file_does_not_stop_the_others(
    #[case] operation: Operation,
    #[case] reason: &str,
    #[case] is_incomplete: bool,
) {
    let setup = Setup::default().and_fault_at(operation, C, Fault::Refuse("No space left"));

    let (server, seen) = copy_three(setup, |_| {}).await;

    assert_only_c_failed(&server, &seen, reason, is_incomplete);
    assert!(
        seen.errors[0].contains("No space left"),
        "{:?}",
        seen.errors
    );
}

/// Local: `a.txt`, and the folder `docs` with two files, one of them deep, and an empty folder.
async fn start_with_deep_docs(setup: Setup) -> (TestServer, Machine) {
    let (server, machine) = start(setup).await;
    machine.write_file("a.txt", "aaa");
    machine.write_file("docs/b.txt", "b");
    machine.write_file("docs/deep/deeper/c.txt", "c");
    fs::create_dir(machine.path("docs/empty")).unwrap();
    (server, machine)
}

/// `a.txt` arrived, and one error tells about everything in `docs`.
fn assert_only_docs_failed(server: &TestServer, machine: &Machine, seen: &Seen, reason: &str) {
    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (3 bytes), skipped 0, failed 2."
    );
    assert_eq!(fs::read(server.local_path("a.txt")).unwrap(), b"aaa");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let docs = shown_path(&machine.path("docs"));
    let start =
        format!("cannot copy {docs} (2 files) to /home/tester/docs on the server: {reason}");
    assert!(seen.errors[0].contains(&start), "{:?}", seen.errors);
}

#[tokio::test]
async fn a_folder_that_cannot_be_created_fails_with_everything_in_it() {
    let fault = Fault::Refuse("No\u{1b}c space left");
    let setup = Setup::default().and_fault_at(Operation::MakeFolder, "/home/tester/docs", fault);
    let (server, machine) = start_with_deep_docs(setup).await;

    let seen = copy_all(&server, &machine, &["docs", "a.txt"], "").await;

    let reason = r"cannot create the folder /home/tester/docs on the server: No\u{1b}c space left";
    assert_only_docs_failed(&server, &machine, &seen, reason);
    let folders = server
        .requests()
        .into_iter()
        .filter(|request| matches!(request, Request::MakeFolder(_)));
    assert_eq!(folders.count(), 1, "nothing is created in a missing folder");
}

#[tokio::test]
async fn a_folder_that_cannot_be_listed_fails_with_everything_in_it() {
    let fault = Fault::Refuse("Permission\u{1b}c denied");
    let setup = Setup::default().and_fault_at(Operation::OpenFolder, "/home/tester/docs", fault);
    let (server, machine) = start_with_deep_docs(setup).await;
    fs::create_dir_all(server.local_path("docs/deep")).unwrap();

    let seen = copy_all(&server, &machine, &["docs", "a.txt"], "").await;

    let reason =
        r"cannot list the folder /home/tester/docs on the server: Permission\u{1b}c denied";
    assert_only_docs_failed(&server, &machine, &seen, reason);
    assert!(!server.local_path("docs/deep/deeper").exists());
}

/// The tool looks at `more` and `a.txt` by their names, so it knows what the server has there.
#[tokio::test]
async fn a_destination_that_cannot_be_listed_fails_every_source_once() {
    let fault = Fault::Refuse("Permission denied");
    let setup = Setup::default().and_fault_at(Operation::OpenFolder, HOME, fault);
    let (server, machine) = start_with_deep_docs(setup).await;
    machine.write_file("more/d.txt", "d");
    fs::create_dir(server.local_path("more")).unwrap();
    fs::create_dir(server.local_path("a.txt")).unwrap();

    let seen = copy_all(&server, &machine, &["docs/", "more", "a.txt"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 4."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let expected = "cannot copy 4 files to /home/tester on the server: cannot list the folder";
    assert!(seen.errors[0].contains(expected), "{:?}", seen.errors);
    assert!(!server.local_path("more/d.txt").exists());
}

#[tokio::test]
async fn a_file_where_a_folder_is_needed_stays_and_the_folder_fails() {
    let (server, machine) = start_with_deep_docs(Setup::default()).await;
    fs::write(server.local_path("docs"), "old").unwrap();

    let seen = copy_all(&server, &machine, &["docs", "a.txt"], "").await;

    let reason = "there is a file with that name";
    assert_only_docs_failed(&server, &machine, &seen, reason);
    assert_eq!(fs::read(server.local_path("docs")).unwrap(), b"old");
}

#[tokio::test]
async fn a_folder_where_a_file_is_needed_stays_and_the_file_fails() {
    let (server, machine) = start_with_deep_docs(Setup::default()).await;
    fs::create_dir_all(server.local_path("docs/b.txt/old")).unwrap();

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (1 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0]
            .contains("/home/tester/docs/b.txt on the server: there is a folder with that name"),
        "{:?}",
        seen.errors
    );
    assert!(server.local_path("docs/b.txt/old").is_dir());
}

/// With `x/y` in the listing of `docs`, the server has `docs/x/y` and has no `docs/x`.
#[tokio::test]
async fn a_name_with_a_slash_in_a_listing_does_not_count() {
    let fault = Fault::Refuse("Failure");
    let setup = Setup {
        change_listing: |names| {
            let folder = FileAttributes {
                permissions: Some(0o40_755),
                ..FileAttributes::empty()
            };
            names.push(SftpFile::new("x/y", folder));
        },
        ..Setup::default().and_fault_at(Operation::MakeFolder, "/home/tester/docs/x", fault)
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/x/y", "1");
    fs::create_dir(server.local_path("docs")).unwrap();

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let expected = "(1 file) to /home/tester/docs/x on the server: cannot create the folder";
    assert!(seen.errors[0].contains(expected), "{:?}", seen.errors);
}

#[tokio::test]
async fn an_empty_folder_that_cannot_be_created_counts_as_one() {
    let fault = Fault::Refuse("Failure");
    let path = "/home/tester/docs/empty";
    let setup = Setup::default().and_fault_at(Operation::MakeFolder, path, fault);
    let (server, machine) = start_with_deep_docs(setup).await;

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (2 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(seen.errors[0].contains("(0 files)"), "{:?}", seen.errors);
}

#[cfg(unix)]
#[tokio::test]
async fn a_local_folder_that_cannot_be_opened_counts_as_one() {
    use std::os::unix::fs::PermissionsExt;
    let (server, machine) = start_with_deep_docs(Setup::default()).await;
    let closed = machine.path("docs/deep");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (1 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("Permission denied"),
        "{:?}",
        seen.errors
    );
}

/// Nothing can go to a destination that the server does not tell about.
#[rstest]
#[case::look_at_the_destination(Operation::Stat, "/home/tester/new", "cannot look at")]
#[case::look_at_the_folder_above(Operation::Stat, "/home/tester", "cannot look at")]
#[case::create_the_destination(Operation::MakeFolder, "/home/tester/new", "cannot create")]
#[tokio::test]
async fn a_refusal_for_the_destination_is_one_error_with_the_number_of_files(
    #[case] operation: Operation,
    #[case] path: &'static str,
    #[case] expected: &str,
    #[values(true, false)] is_one_source: bool,
) {
    let setup = Setup::default().and_fault_at(operation, path, Fault::Refuse("Failure"));
    let (server, machine) = start_with_deep_docs(setup).await;
    let docs = shown_path(&machine.path("docs"));
    let (sources, start): (&[&str], _) = if is_one_source {
        (&["docs"], format!("cannot copy {docs} (2 files) to "))
    } else {
        (&["docs", "a.txt"], "cannot copy 3 files to ".to_owned())
    };

    let seen = copy_all(&server, &machine, sources, "new").await;

    assert!(!seen.all_ok);
    let failed = if is_one_source { 2 } else { 3 };
    assert_eq!(
        seen.summary(),
        format!("Copied 0 files (0 bytes), skipped 0, failed {failed}.")
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let start = format!("{start}/home/tester/new on the server: {expected} ");
    assert!(seen.errors[0].contains(&start), "{:?}", seen.errors);
    assert!(!server.local_path("new").exists());
}
