use super::*;
use crate::test_support::{Machine, error_text, read_source};
use rstest::rstest;
use std::fs::{self, File};
use std::time::Duration;
use tempfile::tempdir;

#[test]
fn read_source_gives_the_name_and_the_size_of_a_file() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("a.txt");
    fs::write(&path, "hello").unwrap();

    let file = read_source(&path).unwrap();

    assert_eq!(file.place, "a.txt");
    assert_eq!(file.size, 5);
    assert_eq!(file.path, path);
}

#[test]
fn read_source_names_a_missing_file() {
    let folder = tempdir().unwrap();

    let error = read_source(&folder.path().join("missing.txt")).unwrap_err();

    assert!(error.to_string().contains("cannot read"), "{error}");
    assert!(error.to_string().contains("missing.txt"), "{error}");
}

#[test]
fn read_source_refuses_a_folder() {
    let folder = tempdir().unwrap();

    let error = read_source(folder.path()).unwrap_err();

    assert!(error.to_string().contains("is a folder"), "{error}");
    assert!(error.to_string().contains("--recursive"), "{error}");
}

#[rstest]
#[case::after_1970(UNIX_EPOCH + Duration::from_millis(5_900), 5)]
#[case::before_1970(UNIX_EPOCH - Duration::from_millis(5_900), -6)]
#[case::before_1970_on_the_second(UNIX_EPOCH - Duration::from_secs(5), -5)]
fn the_time_is_rounded_down_to_the_second(
    #[case] time: std::time::SystemTime,
    #[case] expected: i64,
) {
    let folder = tempdir().unwrap();
    let path = folder.path().join("a.txt");
    File::create(&path).unwrap().set_modified(time).unwrap();

    assert_eq!(read_source(&path).unwrap().modified, Some(expected));
}

#[cfg(unix)]
#[test]
fn read_source_never_opens_a_socket() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("socket");
    let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();

    let error = read_source(&path).unwrap_err();

    assert!(error.to_string().contains("not a regular file"), "{error}");
}

#[cfg(unix)]
#[test]
fn the_mode_has_the_nine_permission_bits_only() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempdir().unwrap();
    let path = folder.path().join("tool");
    fs::write(&path, "").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o4751)).unwrap();

    assert_eq!(read_source(&path).unwrap().mode, Some(0o751));
}

#[cfg(windows)]
#[test]
fn a_windows_file_has_no_mode() {
    let folder = tempdir().unwrap();
    let path = folder.path().join("a.txt");
    fs::write(&path, "").unwrap();

    assert_eq!(read_source(&path).unwrap().mode, None);
}

#[cfg(target_os = "linux")]
#[test]
fn read_source_refuses_a_name_that_is_not_utf8() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let folder = tempdir().unwrap();
    let path = folder.path().join(OsStr::from_bytes(b"caf\xe9.txt"));
    fs::write(&path, "").unwrap();

    let error = read_source(&path).unwrap_err();

    assert!(error.to_string().contains("not valid UTF-8"), "{error}");
}

/// The places of the files, or of the folders without the destination, in the order of the alphabet.
fn sorted<'a>(places: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    let mut places: Vec<&str> = places.map(String::as_str).collect();
    places.sort_unstable();
    places
}

fn file_places(tree: &LocalTree) -> Vec<&str> {
    sorted(tree.files.iter().map(|file| &file.place))
}

fn folder_places(tree: &LocalTree) -> Vec<&str> {
    sorted(tree.folders.iter().skip(1).map(|folder| &folder.place))
}

/// A machine with the folder `docs`: two files, one of them in the folder `deep`, and an empty folder.
fn with_docs() -> Machine {
    let machine = Machine::without_terminal();
    machine.write_file("docs/a.txt", "a");
    machine.write_file("docs/deep/b.txt", "bb");
    fs::create_dir(machine.path("docs/empty")).unwrap();
    machine
}

#[test]
fn a_folder_with_its_name_is_scanned_with_everything_in_it() {
    let machine = with_docs();

    let tree = scan(&[machine.path("docs")], true).unwrap();

    assert_eq!(file_places(&tree), ["docs/a.txt", "docs/deep/b.txt"]);
    assert_eq!(folder_places(&tree), ["docs", "docs/deep", "docs/empty"]);
    assert_eq!(sorted(tree.named_sources.iter()), ["docs"]);
    assert!(!tree.fills_destination);
    assert!(!tree.is_one_file);
    assert_eq!(tree.bytes(), 3);
    assert_eq!(tree.folders[0].place, "", "the destination comes first");
    let at = |place: &str| tree.folders.iter().position(|one| one.place == place);
    assert!(
        at("docs") < at("docs/deep"),
        "a folder comes before its content"
    );
}

#[test]
fn the_content_of_a_folder_has_no_place_of_its_own_in_the_destination() {
    let machine = with_docs();

    let tree = scan(&[machine.path("docs/")], true).unwrap();

    assert_eq!(file_places(&tree), ["a.txt", "deep/b.txt"]);
    assert_eq!(folder_places(&tree), ["deep", "empty"]);
    assert!(tree.named_sources.is_empty());
    assert!(tree.fills_destination);
    assert!(!tree.is_one_file);
}

#[test]
fn only_a_single_source_that_is_a_file_is_one_file() {
    let machine = with_docs();
    machine.write_file("one/only.txt", "");
    let file = machine.path("docs/a.txt");
    let is_one_file = |sources: &[PathBuf]| scan(sources, true).unwrap().is_one_file;

    assert!(is_one_file(std::slice::from_ref(&file)));
    assert!(!is_one_file(&[file, machine.path("docs/deep/b.txt")]));
    assert!(!is_one_file(&[machine.path("one")]));
    assert!(!is_one_file(&[machine.path("one/")]));
}

#[test]
fn two_folders_with_one_place_become_one() {
    let machine = Machine::without_terminal();
    machine.write_file("a/x.txt", "");
    machine.write_file("b/a/y.txt", "");

    let tree = scan(&[machine.path("a"), machine.path("b/")], true).unwrap();

    assert_eq!(file_places(&tree), ["a/x.txt", "a/y.txt"]);
    assert_eq!(folder_places(&tree), ["a"]);
    assert_eq!(tree.folders[0].path, None, "it has two sources");
}

#[rstest]
#[case::two_files(["a", "b/"], ["a/x", "b/a/x"])]
#[case::one_file_twice(["a/x", "a/x"], ["a/x", "a/x"])]
#[case::file_and_folder(["c/x", "c/deeper/"], ["c/x", "c/deeper/x"])]
#[case::folder_and_file(["c/deeper/", "c/x"], ["c/x", "c/deeper/x"])]
fn two_entries_with_one_place_are_an_error_that_names_both(
    #[case] sources: [&str; 2],
    #[case] named: [&str; 2],
) {
    let machine = Machine::without_terminal();
    machine.write_file("a/x", "");
    machine.write_file("b/a/x", "");
    machine.write_file("c/x", "");
    machine.write_file("c/deeper/x/y", "");
    let sources = sources.map(|source| machine.path(source));

    let error = error_text(scan(&sources, true)).replace('\\', "/");

    assert!(error.contains("same path in the destination"), "{error}");
    for name in named {
        let path = shown_path(&machine.path(name)).replace('\\', "/");
        assert!(error.contains(&path), "{path} in {error}");
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use common_cli::test_log::LogCapture;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;

    /// The texts of the entries that cannot be copied.
    fn failures(tree: &LocalTree) -> Vec<String> {
        let failures = tree.failures.iter();
        failures.map(|error| error.to_string()).collect()
    }

    #[test]
    fn links_count_as_what_they_point_to() {
        let machine = with_docs();
        machine.write_file("outside/c.txt", "cccc");
        symlink(machine.path("outside"), machine.path("docs/folder-link")).unwrap();
        symlink(machine.path("outside/c.txt"), machine.path("docs/link.txt")).unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        assert_eq!(
            file_places(&tree),
            ["a.txt", "deep/b.txt", "folder-link/c.txt", "link.txt"]
        );
        assert_eq!(folder_places(&tree), ["deep", "empty", "folder-link"]);
        let link = tree.files.iter().find(|file| file.place == "link.txt");
        assert_eq!(link.unwrap().size, 4, "the size of the target");
        assert!(tree.failures.is_empty(), "{:?}", tree.failures);
    }

    #[test]
    fn a_link_as_a_source_keeps_its_own_name() {
        let machine = with_docs();
        symlink(machine.path("docs"), machine.path("link")).unwrap();

        let tree = scan(&[machine.path("link")], true).unwrap();

        assert_eq!(file_places(&tree), ["link/a.txt", "link/deep/b.txt"]);
    }

    #[test]
    fn a_broken_link_is_a_failure_and_the_rest_is_found() {
        let machine = with_docs();
        symlink(machine.path("nothing"), machine.path("docs/broken\u{1b}c")).unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        assert_eq!(file_places(&tree), ["a.txt", "deep/b.txt"]);
        let failures = failures(&tree);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains(r"docs/broken\u{1b}c"), "{failures:?}");
        assert!(
            failures[0].contains("failed to read it: No such file"),
            "{failures:?}"
        );
    }

    #[test]
    fn a_loop_is_a_failure_and_the_rest_is_found() {
        let machine = with_docs();
        symlink(
            machine.path("docs"),
            machine.path("docs/deep/around\u{1b}c"),
        )
        .unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        assert_eq!(file_places(&tree), ["a.txt", "deep/b.txt"]);
        let failures = failures(&tree);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("loop"), "{failures:?}");
        assert!(!failures[0].contains('\u{1b}'), "{failures:?}");
    }

    #[test]
    fn a_folder_that_cannot_be_opened_is_one_failure_and_the_rest_is_found() {
        let machine = with_docs();
        let closed = machine.path("docs/deep");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(file_places(&tree), ["a.txt"]);
        assert_eq!(folder_places(&tree), ["deep", "empty"]);
        let failures = failures(&tree);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("docs/deep"), "{failures:?}");
        assert!(failures[0].contains("Permission denied"), "{failures:?}");
    }

    /// The system lists the names of such a folder, and refuses to look at the files.
    #[test]
    fn a_file_in_a_folder_that_cannot_be_entered_is_a_failure() {
        let machine = with_docs();
        let closed = machine.path("docs/deep");
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o600)).unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(file_places(&tree), ["a.txt"]);
        let failures = failures(&tree);
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(failures[0].contains("docs/deep/b.txt"), "{failures:?}");
        assert!(failures[0].contains("Permission denied"), "{failures:?}");
    }

    #[test]
    fn a_socket_in_a_folder_is_skipped_with_a_warning() {
        let machine = with_docs();
        let _listener = UnixListener::bind(machine.path("docs/socket\u{1b}c")).unwrap();
        let log = LogCapture::start_with_log_records();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        assert_eq!(file_places(&tree), ["a.txt", "deep/b.txt"]);
        assert_eq!(tree.skipped, 1);
        assert!(tree.failures.is_empty(), "{:?}", tree.failures);
        let warnings = log.at("WARN", "");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains(r"docs/socket\u{1b}c"), "{warnings:?}");
    }

    /// The file system of macOS refuses such names.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_utf8_is_one_failure_for_a_file_and_for_a_folder() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let machine = with_docs();
        let bad_name = |name: &[u8]| machine.path("docs").join(OsStr::from_bytes(name));
        fs::write(bad_name(b"caf\xe9.txt"), "").unwrap();
        fs::create_dir(bad_name(b"d\xe9j\xe0")).unwrap();
        fs::write(bad_name(b"d\xe9j\xe0/lost.txt"), "").unwrap();

        let tree = scan(&[machine.path("docs/")], true).unwrap();

        assert_eq!(file_places(&tree), ["a.txt", "deep/b.txt"]);
        assert_eq!(folder_places(&tree), ["deep", "empty"]);
        let failures = failures(&tree);
        assert_eq!(failures.len(), 2, "{failures:?}");
        for failure in &failures {
            assert!(failure.contains("not valid UTF-8"), "{failures:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_source_with_a_name_that_is_not_utf8_is_an_error() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let machine = Machine::without_terminal();
        let source = machine.path("").join(OsStr::from_bytes(b"d\xe9j\xe0"));
        fs::create_dir(&source).unwrap();

        let error = error_text(scan(&[source], true));

        assert!(error.contains("not valid UTF-8"), "{error}");
    }
}
