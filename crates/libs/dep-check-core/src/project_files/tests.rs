use super::testing::{quoting, silent, write};
use super::*;
use rstest::rstest;
use std::io::ErrorKind;

const CRATES_IO_LOCK: &str = "[[package]]\nname = \"serde\"\nversion = \"1.0.215\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";

#[rstest]
#[case::cargo_lock("Cargo.lock", Some(FileKind::CargoLock))]
#[case::npm_lock("web/package-lock.json", Some(FileKind::NpmLock))]
#[case::uv_lock("uv.lock", Some(FileKind::UvLock))]
#[case::pyproject("pyproject.toml", Some(FileKind::Pyproject))]
#[case::requirements("requirements.txt", Some(FileKind::Requirements))]
#[case::any_text_file("requirements-dev.txt", Some(FileKind::Requirements))]
#[case::csproj("src/App.csproj", Some(FileKind::Csproj))]
#[case::any_props("Versions.props", Some(FileKind::Props))]
#[case::lower_case_lock("cargo.lock", None)]
#[case::yarn_lock("yarn.lock", None)]
#[case::package_json("package.json", None)]
#[case::no_name("..", None)]
fn a_named_path_has_the_kind_its_file_name_gives(
    #[case] path: &str,
    #[case] kind: Option<FileKind>,
) {
    assert_eq!(FileKind::of(Path::new(path)), kind);
}

#[rstest]
#[case::requirements("requirements.txt", Some(FileKind::Requirements))]
#[case::another_text_file("requirements-dev.txt", None)]
#[case::central_versions("Directory.Packages.props", Some(FileKind::Props))]
#[case::build_props("Directory.Build.props", Some(FileKind::Props))]
#[case::another_props("Versions.props", None)]
#[case::csproj("App.csproj", Some(FileKind::Csproj))]
#[case::cargo_lock("Cargo.lock", Some(FileKind::CargoLock))]
fn a_scan_takes_fewer_names_than_a_named_path(#[case] name: &str, #[case] kind: Option<FileKind>) {
    assert_eq!(FileKind::in_scan(name), kind);
}

#[rstest]
#[case::cargo(FileKind::CargoLock, Ecosystem::Cargo)]
#[case::npm(FileKind::NpmLock, Ecosystem::Npm)]
#[case::uv(FileKind::UvLock, Ecosystem::Pypi)]
#[case::requirements(FileKind::Requirements, Ecosystem::Pypi)]
#[case::pyproject(FileKind::Pyproject, Ecosystem::Pypi)]
#[case::csproj(FileKind::Csproj, Ecosystem::Nuget)]
#[case::props(FileKind::Props, Ecosystem::Nuget)]
fn each_kind_belongs_to_one_ecosystem(#[case] kind: FileKind, #[case] ecosystem: Ecosystem) {
    assert_eq!(kind.ecosystem(), ecosystem);
}

#[test]
fn a_parser_s_message_is_shown_on_one_line_with_control_characters_as_spaces() {
    let message = "unexpected \u{1b}[31mkey\u{202e} here\nsecond line";

    let line = quoting("Cargo.lock").parse_refusal(Some(7), message);

    assert_eq!(
        line,
        "Cargo.lock: line 7: unexpected  [31mkey  here second line"
    );
}

#[test]
fn a_long_parser_message_is_cut_at_140_characters() {
    let message = "x".repeat(300);

    let line = quoting("Cargo.lock").parse_refusal(None, &message);

    assert_eq!(line, format!("Cargo.lock: {}…", "x".repeat(140)));
}

#[rstest]
#[case::with_a_line(Some(3), "uv.lock: not a valid uv.lock file (line 3)")]
#[case::without_a_line(None, "uv.lock: not a valid uv.lock file")]
fn a_parser_s_message_is_left_out_when_the_file_may_not_be_quoted(
    #[case] line: Option<usize>,
    #[case] expected: &str,
) {
    let refusal = silent("uv.lock").parse_refusal(line, "MARKER from the file");

    assert_eq!(refusal, expected);
}

#[rstest]
#[case::io(
    Unreadable::Io(ErrorKind::PermissionDenied),
    "x: could not be read (permission denied)"
)]
#[case::link(Unreadable::Link, "x: could not be read (a link)")]
#[case::not_regular(Unreadable::NotRegular, "x: could not be read (not a regular file)")]
#[case::walk(Unreadable::Walk, "x: could not be read (a link loop)")]
fn a_path_that_may_not_be_opened_has_its_refusal_line(
    #[case] closed: Unreadable,
    #[case] line: &str,
) {
    assert_eq!(closed_line("x", &closed), line);
}

#[test]
fn a_file_is_read_into_its_packages_and_counts() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "requirements.txt",
        "requests==2.32.3\nclick>=8\n-e .\n-r dev.txt\n",
    );

    let read = read_file(&path, "requirements.txt", Reached::Named).unwrap();

    let inputs: Vec<&str> = read.packages.iter().map(|p| p.input.as_str()).collect();
    assert_eq!(inputs, ["requests@2.32.3", "click"]);
    assert_eq!(
        (read.kind, read.unpinned, read.skipped, read.not_checked),
        (FileKind::Requirements, 1, 1, 1)
    );
    assert_eq!(
        (read.shown.as_str(), read.versions_from),
        ("requirements.txt", None)
    );
}

#[test]
fn a_leading_byte_order_mark_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "Cargo.lock",
        &format!("\u{feff}{CRATES_IO_LOCK}"),
    );

    let read = read_file(&path, "Cargo.lock", Reached::Named).unwrap();

    assert_eq!(read.packages.len(), 1);
}

#[test]
fn an_unknown_file_name_is_refused_listing_the_names_that_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "yarn.lock", "");

    let error = read_file(&path, "yarn.lock", Reached::Named).unwrap_err();

    assert_eq!(
        error,
        "yarn.lock: not a lock or project file dep-check reads; it reads Cargo.lock, package-lock.json, uv.lock, pyproject.toml, *.txt (pip requirements), *.csproj, *.props"
    );
}

#[test]
fn a_file_that_is_not_utf8_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Cargo.lock");
    std::fs::write(&path, [b'x', 0xFF, b'\n']).unwrap();

    let error = read_file(&path, "Cargo.lock", Reached::Named).unwrap_err();

    assert_eq!(error, "Cargo.lock: is not UTF-8 text");
}

#[test]
fn a_file_at_the_size_limit_is_read_and_one_byte_more_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "notes.txt", "0123456789abcdef");

    let at_the_limit = read_bounded(&path, 16);
    let past_the_limit = read_bounded(&path, 15);

    assert_eq!(at_the_limit, Ok("0123456789abcdef".to_owned()));
    assert_eq!(past_the_limit, Err("holds more than 15 bytes".to_owned()));
}

#[test]
fn the_size_limit_of_a_file_reads_in_mebibytes() {
    assert_eq!(size_phrase(MAX_FILE_BYTES), "64 MiB");
}

#[test]
fn a_named_path_that_is_missing_is_refused_with_the_could_not_be_read_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nowhere").join("Cargo.lock");

    let error = read_file(&path, "nowhere/Cargo.lock", Reached::Named).unwrap_err();

    assert_eq!(
        error,
        format!(
            "nowhere/Cargo.lock: could not be read ({})",
            ErrorKind::NotFound
        )
    );
}

#[rstest]
#[case::named(Reached::Named)]
#[case::found(Reached::Found { follow_links: false })]
#[case::found_with_links_followed(Reached::Found { follow_links: true })]
fn a_folder_with_a_project_file_s_name_is_refused(#[case] how: Reached) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Cargo.lock");
    std::fs::create_dir(&path).unwrap();

    let error = read_file(&path, "Cargo.lock", how).unwrap_err();

    assert_eq!(error, "Cargo.lock: could not be read (not a regular file)");
}

#[test]
fn a_found_file_that_does_not_parse_in_a_followed_tree_is_refused_without_a_quote() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "Cargo.lock", "MARKER = [\n");

    let error = read_file(&path, "Cargo.lock", Reached::Found { follow_links: true }).unwrap_err();

    assert_eq!(error, "Cargo.lock: not a valid Cargo.lock file (line 1)");
}

#[test]
fn a_found_file_that_does_not_parse_is_refused_with_the_parser_s_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "Cargo.lock", "name = [\n");

    let error = read_file(
        &path,
        "Cargo.lock",
        Reached::Found {
            follow_links: false,
        },
    )
    .unwrap_err();

    assert!(error.starts_with("Cargo.lock: line 1: "), "{error}");
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::process::Command;

    fn make_fifo(path: &Path) {
        let status = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_found_file_that_is_a_link_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), "real/Cargo.lock", CRATES_IO_LOCK);
        let link = dir.path().join("Cargo.lock");
        symlink(&target, &link).unwrap();

        let error = read_file(
            &link,
            "Cargo.lock",
            Reached::Found {
                follow_links: false,
            },
        )
        .unwrap_err();

        assert_eq!(error, "Cargo.lock: could not be read (a link)");
    }

    #[rstest]
    #[case::found(Reached::Found { follow_links: false })]
    #[case::found_with_links_followed(Reached::Found { follow_links: true })]
    #[case::named(Reached::Named)]
    fn a_fifo_is_not_opened(#[case] how: Reached) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Cargo.lock");
        make_fifo(&path);

        let error = read_file(&path, "Cargo.lock", how).unwrap_err();

        assert_eq!(error, "Cargo.lock: could not be read (not a regular file)");
    }

    #[test]
    fn a_named_link_to_a_regular_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), "real/locked.toml", CRATES_IO_LOCK);
        let link = dir.path().join("Cargo.lock");
        symlink(&target, &link).unwrap();

        let read = read_file(&link, "Cargo.lock", Reached::Named).unwrap();

        assert_eq!(read.packages[0].input, "serde@1.0.215");
    }

    #[test]
    fn with_links_followed_a_found_link_to_a_file_of_the_same_name_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), "real/Cargo.lock", CRATES_IO_LOCK);
        let link = dir.path().join("Cargo.lock");
        symlink(&target, &link).unwrap();

        let read = read_file(&link, "Cargo.lock", Reached::Found { follow_links: true }).unwrap();

        assert_eq!(read.packages[0].input, "serde@1.0.215");
    }

    #[test]
    fn with_links_followed_a_found_link_to_a_file_of_another_name_is_never_opened() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("private-notes");
        make_fifo(&target);
        let link = dir.path().join("Cargo.lock");
        symlink(&target, &link).unwrap();

        let error =
            read_file(&link, "Cargo.lock", Reached::Found { follow_links: true }).unwrap_err();

        assert_eq!(error, "Cargo.lock: could not be read (a link)");
    }

    #[test]
    fn with_links_followed_a_linked_lock_file_that_does_not_parse_is_refused_without_a_quote() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), "real/Cargo.lock", "MARKER = [\n");
        let link = dir.path().join("Cargo.lock");
        symlink(&target, &link).unwrap();

        let error =
            read_file(&link, "Cargo.lock", Reached::Found { follow_links: true }).unwrap_err();

        assert_eq!(error, "Cargo.lock: not a valid Cargo.lock file (line 1)");
    }

    #[test]
    fn with_links_followed_a_found_link_with_no_target_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("Cargo.lock");
        symlink(dir.path().join("gone"), &link).unwrap();

        let error =
            read_file(&link, "Cargo.lock", Reached::Found { follow_links: true }).unwrap_err();

        assert_eq!(
            error,
            format!("Cargo.lock: could not be read ({})", ErrorKind::NotFound)
        );
    }
}
