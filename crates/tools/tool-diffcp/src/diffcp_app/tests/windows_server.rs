//! Names with a `\`, which separates folders on a Windows server. Only Unix has such local names.

use super::*;
use crate::test_server::WINDOWS_SOFTWARE;

/// Local: `ok.txt`, and the folder `docs` with four files. One of them has a `\` in its name, and two are
/// in a folder with such a name.
async fn start_with_backslashes(setup: Setup) -> (TestServer, Machine) {
    let (server, machine) = start(setup).await;
    machine.write_file("ok.txt", "ok");
    machine.write_file("docs/a.txt", "aaa");
    machine.write_file(r"docs/..\..\.ssh\authorized_keys", "key");
    machine.write_file(r"docs/one\two/b.txt", "b");
    machine.write_file(r"docs/one\two/deep\er/c.txt", "c");
    (server, machine)
}

fn windows() -> Setup {
    Setup {
        software: WINDOWS_SOFTWARE,
        ..Setup::default()
    }
}

/// One error is about the file, one is about the folder, and no request has a `\`.
fn assert_backslashes_failed(server: &TestServer, seen: &Seen, others: usize) {
    assert!(!seen.all_ok);
    assert_eq!(seen.errors.len(), 2 + others, "{:?}", seen.errors);
    for part in [
        r"\authorized_keys on the server: the name contains `\`",
        r"one\two on the server: the name contains `\`",
        r"one\two (2 files) to ",
    ] {
        let errors = seen.errors.iter().filter(|error| error.contains(part));
        assert_eq!(errors.count(), 1, "{part} in {:?}", seen.errors);
    }
    let requests = server.requests();
    assert!(!format!("{requests:?}").contains('\\'), "{requests:?}");
}

#[rstest]
#[case::new_folder(false)]
#[case::old_folder(true)]
#[tokio::test]
async fn a_windows_server_gets_no_name_with_a_backslash(#[case] is_old: bool) {
    let (server, machine) = start_with_backslashes(windows()).await;
    if is_old {
        fs::create_dir(server.local_path("docs")).unwrap();
    }

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert_backslashes_failed(&server, &seen, 0);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (3 bytes), skipped 0, failed 3."
    );
    assert_eq!(files_on(&server), ["docs/a.txt"]);
}

#[rstest]
#[case::old_destination("")]
#[case::new_destination("new")]
#[tokio::test]
async fn a_source_with_a_backslash_in_its_own_name_fails(#[case] destination: &str) {
    let (server, machine) = start_with_backslashes(windows()).await;
    let sources = [
        r"docs/..\..\.ssh\authorized_keys",
        r"docs/one\two",
        "ok.txt",
    ];

    let seen = copy_all(&server, &machine, &sources, destination).await;

    assert_backslashes_failed(&server, &seen, 0);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (2 bytes), skipped 0, failed 3."
    );
}

/// The files with a `\` failed before the tool finds out that nothing can arrive.
#[tokio::test]
async fn every_file_fails_once_when_the_destination_cannot_be_created() {
    let fault = Fault::Refuse("Failure");
    let setup = windows().and_fault_at(Operation::MakeFolder, "/home/tester/new", fault);
    let (server, machine) = start_with_backslashes(setup).await;

    let seen = copy_all(&server, &machine, &["docs", "ok.txt"], "new").await;

    assert_backslashes_failed(&server, &seen, 1);
    let last = "cannot copy 2 files to /home/tester/new on the server: cannot create the folder";
    assert!(seen.errors[2].contains(last), "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 5."
    );
}

#[tokio::test]
async fn one_file_with_a_backslash_cannot_keep_its_name() {
    let (server, machine) = start(windows()).await;
    machine.write_file(r"a\b.txt", "ab");

    let seen = copy_all(&server, &machine, &[r"a\b.txt"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(files_on(&server).is_empty());
}

/// The user knows what a `\` in the destination means on the server.
#[rstest]
#[case::new_name(r"a\b.txt", "new.txt")]
#[case::backslash_in_the_destination("ok.txt", r"folder\new.txt")]
#[tokio::test]
async fn the_name_in_the_destination_is_used_as_it_is(
    #[case] source: &str,
    #[case] destination: &str,
) {
    let (server, machine) = start(windows()).await;
    machine.write_file(source, "ab");

    let seen = copy_all(&server, &machine, &[source], destination).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(files_on(&server), [destination]);
}

#[tokio::test]
async fn other_servers_get_such_names_as_they_are() {
    let (server, machine) = start_with_backslashes(Setup::default()).await;

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        files_on(&server),
        [
            r"docs/..\..\.ssh\authorized_keys",
            "docs/a.txt",
            r"docs/one\two/b.txt",
            r"docs/one\two/deep\er/c.txt",
        ]
    );
}
