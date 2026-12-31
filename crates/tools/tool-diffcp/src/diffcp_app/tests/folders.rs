//! Folders, several sources, and the places where they go.

use super::*;
use common_file_utils::file_system::list_all_files_recursively;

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

/// Local: `a.txt` and the folder `docs` with `b.txt` and `deep/c.txt`. On the server: the empty folder
/// `srv`.
async fn start_with_docs() -> (TestServer, Machine) {
    let (server, machine) = start(Setup::default()).await;
    machine.answer_again(PASSWORD);
    machine.write_file("a.txt", "aaa");
    machine.write_file("docs/b.txt", "bb");
    machine.write_file("docs/deep/c.txt", "c");
    fs::create_dir(server.local_path("srv")).unwrap();
    (server, machine)
}

#[rstest]
#[case::folder(&["docs"], "srv", &["srv/docs/b.txt", "srv/docs/deep/c.txt"])]
#[case::folder_to_a_new_one(&["docs"], "new", &["new/docs/b.txt", "new/docs/deep/c.txt"])]
#[case::content(&["docs/"], "srv", &["srv/b.txt", "srv/deep/c.txt"])]
#[case::content_to_a_new_folder(&["docs/"], "new", &["new/b.txt", "new/deep/c.txt"])]
#[case::content_with_a_dot(&["docs/."], "srv", &["srv/b.txt", "srv/deep/c.txt"])]
#[case::content_with_dots(&["docs/deep/.."], "srv", &["srv/b.txt", "srv/deep/c.txt"])]
#[case::file_to_a_folder(&["a.txt"], "srv", &["srv/a.txt"])]
#[case::file_with_a_slash(&["a.txt"], "srv/", &["srv/a.txt"])]
#[case::file_to_a_new_folder(&["a.txt"], "new/", &["new/a.txt"])]
#[case::file_to_the_home_folder(&["a.txt"], "", &["a.txt"])]
#[case::file_with_a_new_name(&["a.txt"], "srv/new.txt", &["srv/new.txt"])]
#[case::two_files(&["a.txt", "docs/b.txt"], "srv", &["srv/a.txt", "srv/b.txt"])]
#[case::two_files_to_a_new_folder(&["a.txt", "docs/b.txt"], "new", &["new/a.txt", "new/b.txt"])]
#[case::file_and_content(&["a.txt", "docs/"], "srv", &["srv/a.txt", "srv/b.txt", "srv/deep/c.txt"])]
#[cfg_attr(windows, case::windows_folder(&[r"docs\deep"], "srv", &["srv/deep/c.txt"]))]
#[cfg_attr(windows, case::windows_content(&[r"docs\deep\"], "srv", &["srv/c.txt"]))]
#[tokio::test]
async fn every_run_puts_a_source_in_the_same_place(
    #[case] sources: &[&str],
    #[case] destination: &str,
    #[case] expected: &[&str],
) {
    let (server, machine) = start_with_docs().await;
    let config = config_for(&server, &machine, sources, destination);

    let first = run_and_watch(&config, &machine).await;
    assert!(first.all_ok, "{:?}", first.errors);
    assert_eq!(files_on(&server), expected);
    let second = run_and_watch(&config, &machine).await;

    assert!(second.all_ok, "{:?}", second.errors);
    assert_eq!(files_on(&server), expected);
    assert_eq!(first.summary(), second.summary());
    assert!(
        !second.stdout.contains("create folder"),
        "{}",
        second.stdout
    );
    assert!(!second.stdout.contains("(new)"), "{}", second.stdout);
}

#[tokio::test]
async fn each_action_has_a_line() {
    let (server, machine) = start_with_docs().await;

    let seen = copy_all(&server, &machine, &["docs/deep"], "new").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        format!(
            "create folder /home/tester/new\n\
             create folder /home/tester/new/deep\n\
             copy {} (new)\n\
             Copied 1 file (1 bytes), skipped 0, failed 0.\n",
            shown_path(&machine.path("docs/deep").join("c.txt"))
        )
    );
}

#[rstest]
#[case::folder(&["docs"])]
#[case::content(&["docs/"])]
#[case::two_files(&["a.txt", "docs/b.txt"])]
#[tokio::test]
async fn a_destination_that_cannot_be_a_folder_stops_the_run(
    #[case] sources: &[&str],
    #[values(("a-file", "is a file"), ("typo/deep", "there is no folder /home/tester/typo,"))]
    destination: (&str, &str),
) {
    let (path, expected) = destination;
    let (server, machine) = start_with_docs().await;
    fs::write(server.local_path("a-file"), "old").unwrap();

    let seen = copy_all(&server, &machine, sources, path).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(seen.errors[0].contains(expected), "{:?}", seen.errors);
    assert_eq!(files_on(&server), ["a-file"]);
    assert_eq!(fs::read(server.local_path("a-file")).unwrap(), b"old");
    assert!(!server.local_path("typo").exists());
}

#[tokio::test]
async fn two_folders_with_one_place_merge() {
    let (server, machine) = start(Setup::default()).await;
    machine.write_file("a/x.txt", "x");
    machine.write_file("b/a/y.txt", "y");

    let seen = copy_all(&server, &machine, &["a", "b/"], "new").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(files_on(&server), ["new/a/x.txt", "new/a/y.txt"]);
}

#[tokio::test]
async fn two_files_with_one_place_stop_the_run_before_it_connects() {
    let (server, machine) = start(Setup::default()).await;
    machine.write_file("a/x", "");
    machine.write_file("b/a/x", "");

    let seen = copy_all(&server, &machine, &["a", "b/"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("same path in the destination"),
        "{:?}",
        seen.errors
    );
    assert!(server.requests().is_empty(), "{:?}", server.requests());
}

#[tokio::test]
async fn an_empty_folder_is_created() {
    let (server, machine) = start(Setup::default()).await;
    fs::create_dir_all(machine.path("docs/empty")).unwrap();

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(server.local_path("docs/empty").is_dir());
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 0."
    );
}

#[rstest]
#[case::one_file(&["a.txt"])]
#[case::two_files(&["a.txt", "docs/b.txt"])]
#[tokio::test]
async fn a_file_source_never_lists_the_folder_on_the_server(#[case] sources: &[&str]) {
    let (server, machine) = start_with_docs().await;
    for number in 0..200 {
        fs::write(server.local_path("srv").join(format!("{number}.txt")), "").unwrap();
    }
    fs::write(server.local_path("srv/a.txt"), "old").unwrap();

    let seen = copy_all(&server, &machine, sources, "srv").await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(
        seen.stdout.contains("a.txt (overwrites)"),
        "{}",
        seen.stdout
    );
    let requests = server.requests();
    let looks = |path: &str| {
        let look = Request::Stat(format!("{HOME}/{path}"));
        requests.iter().filter(|request| **request == look).count()
    };
    assert_eq!(looks("srv/a.txt"), 1);
    assert!(
        !requests
            .iter()
            .any(|request| matches!(request, Request::OpenFolder(_))),
        "{requests:?}"
    );
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[tokio::test]
    async fn links_are_followed_and_each_bad_entry_counts() {
        let (server, machine) = start(Setup::default()).await;
        machine.write_file("outside/c.txt", "cc");
        machine.write_file("docs/a.txt", "a");
        symlink(machine.path("outside"), machine.path("docs/folder")).unwrap();
        symlink(machine.path("outside/c.txt"), machine.path("docs/link.txt")).unwrap();
        symlink(machine.path("nothing"), machine.path("docs/broken")).unwrap();
        symlink(machine.path("docs"), machine.path("docs/loop")).unwrap();
        let _listener = UnixListener::bind(machine.path("docs/socket")).unwrap();

        let seen = copy_all(&server, &machine, &["docs"], "").await;

        assert_eq!(
            files_on(&server),
            ["docs/a.txt", "docs/folder/c.txt", "docs/link.txt"]
        );
        assert_eq!(fs::read(server.local_path("docs/link.txt")).unwrap(), b"cc");
        assert_eq!(
            seen.summary(),
            "Copied 3 files (5 bytes), skipped 1, failed 2."
        );
        assert!(!seen.all_ok);
        assert_eq!(seen.errors.len(), 2, "{:?}", seen.errors);
        assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    }

    #[rstest]
    #[case::normal(0o644, 0o644)]
    #[case::setuid(0o4755, 0o755)]
    #[tokio::test]
    async fn a_new_file_gets_the_nine_permission_bits_of_the_local_one(
        #[case] local: u32,
        #[case] expected: u32,
    ) {
        let (server, machine) = start(Setup::default()).await;
        let path = machine.write_file("docs/tool", "x");
        fs::set_permissions(&path, fs::Permissions::from_mode(local)).unwrap();
        // The server takes away what the user mask of this process says.
        let reference = machine.path("reference");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(expected);
        options.open(&reference).unwrap();

        let seen = copy_all(&server, &machine, &["docs"], "").await;

        assert!(seen.all_ok, "{:?}", seen.errors);
        assert_eq!(
            mode_of(&server.local_path("docs/tool")),
            mode_of(&reference)
        );
    }

    #[tokio::test]
    async fn a_read_only_file_fails_the_second_time_and_the_error_says_why() {
        let (server, machine) = start(Setup::default()).await;
        machine.answer_again(PASSWORD);
        let path = machine.write_file("docs/a.txt", "hello");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

        let first = copy_all(&server, &machine, &["docs"], "").await;
        let second = copy_all(&server, &machine, &["docs"], "").await;

        assert!(first.all_ok, "{:?}", first.errors);
        assert!(!second.all_ok);
        assert_eq!(
            second.summary(),
            "Copied 0 files (0 bytes), skipped 0, failed 1."
        );
        assert!(
            second.errors[0].contains("Permission denied. The file on the server is read-only"),
            "{:?}",
            second.errors
        );
        assert_eq!(fs::read(server.local_path("docs/a.txt")).unwrap(), b"hello");
    }

    #[tokio::test]
    async fn a_file_name_with_an_escape_character_is_shown_escaped() {
        let (server, machine) = start(Setup::default()).await;
        machine.write_file("docs/red\u{1b}[31m.txt", "x");
        fs::create_dir(machine.path("docs/new\u{1b}[31m")).unwrap();

        let seen = copy_all(&server, &machine, &["docs"], "").await;

        assert!(seen.all_ok, "{:?}", seen.errors);
        assert!(!seen.stdout.contains('\u{1b}'), "{}", seen.stdout);
        assert!(
            seen.stdout.contains(r"docs/red\u{1b}[31m.txt (new)"),
            "{}",
            seen.stdout
        );
        assert!(
            seen.stdout
                .contains(r"create folder /home/tester/docs/new\u{1b}[31m"),
            "{}",
            seen.stdout
        );
        assert!(server.local_path("docs/red\u{1b}[31m.txt").exists());
    }
}
