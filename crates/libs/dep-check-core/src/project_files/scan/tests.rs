use super::*;
use crate::project_files::testing::write;

const LOCK: &str = "version = 4\n";

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

fn scan_default(root: &Path) -> Scan {
    scan(root, false, MAX_WALKED_ENTRIES).unwrap()
}

#[test]
fn files_are_matched_by_exact_name_and_sorted_by_path() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "web/package-lock.json",
        "Cargo.lock",
        "api/App.csproj",
        "api/Directory.Build.props",
        "Directory.Packages.props",
        "api/notes.txt",
        "api/Other.props",
        "api/cargo.lock.bak",
        "web/package.json",
    ] {
        write(dir.path(), name, LOCK);
    }

    let found = scan_default(dir.path());

    assert_eq!(
        found.files,
        paths(&[
            "Cargo.lock",
            "Directory.Packages.props",
            "api/App.csproj",
            "api/Directory.Build.props",
            "web/package-lock.json",
        ])
    );
    assert_eq!(found.unreadable, []);
    assert_eq!(found.passed_over, []);
}

#[test]
fn pruned_folders_are_not_entered_and_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "Cargo.lock",
        "node_modules/left-pad/package-lock.json",
        "target/debug/Cargo.lock",
        "src/bin/Cargo.lock",
        "src/obj/App.csproj",
        ".venv/uv.lock",
        "tools/Cargo.lock",
    ] {
        write(dir.path(), name, LOCK);
    }

    let found = scan_default(dir.path());

    assert_eq!(found.files, paths(&["Cargo.lock", "tools/Cargo.lock"]));
    assert_eq!(found.folders_pruned, 5);
}

#[test]
fn a_scanned_folder_whose_own_name_starts_with_a_dot_is_still_scanned() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join(".hidden");
    write(&root, "Cargo.lock", LOCK);

    let found = scan_default(&root);

    assert_eq!(found.files, paths(&["Cargo.lock"]));
}

#[test]
fn each_folder_gives_one_python_file_and_lists_the_ones_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "a/uv.lock",
        "a/requirements.txt",
        "a/pyproject.toml",
        "b/requirements.txt",
        "b/pyproject.toml",
        "c/pyproject.toml",
        "c/Cargo.lock",
    ] {
        write(dir.path(), name, LOCK);
    }

    let found = scan_default(dir.path());

    assert_eq!(
        found.files,
        paths(&[
            "a/uv.lock",
            "b/requirements.txt",
            "c/Cargo.lock",
            "c/pyproject.toml"
        ])
    );
    assert_eq!(
        found.passed_over,
        [
            (
                PathBuf::from("a/pyproject.toml"),
                PathBuf::from("a/uv.lock")
            ),
            (
                PathBuf::from("a/requirements.txt"),
                PathBuf::from("a/uv.lock")
            ),
            (
                PathBuf::from("b/pyproject.toml"),
                PathBuf::from("b/requirements.txt")
            ),
        ]
    );
}

#[test]
fn a_folder_with_a_project_file_s_name_is_unreadable_and_still_entered() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "Cargo.lock/uv.lock", LOCK);

    let found = scan_default(dir.path());

    assert_eq!(found.files, paths(&["Cargo.lock/uv.lock"]));
    assert_eq!(
        found.unreadable,
        [(PathBuf::from("Cargo.lock"), Unreadable::NotRegular)]
    );
}

#[test]
fn a_folder_that_does_not_exist_is_one_unreadable_entry() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("missing");

    let found = scan_default(&root);

    assert_eq!(found.files, paths(&[]));
    assert_eq!(
        found.unreadable,
        [(root, Unreadable::Io(io::ErrorKind::NotFound))]
    );
}

#[test]
fn a_walk_that_follows_links_past_the_entry_cap_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a/Cargo.lock", "b/Cargo.lock", "c/Cargo.lock"] {
        write(dir.path(), name, LOCK);
    }

    let error = scan(dir.path(), true, 4).unwrap_err();

    assert_eq!(
        error,
        "--follow-links walked more than 4 entries; check a smaller folder, or leave the flag out"
    );
}

#[test]
fn a_walk_that_follows_no_link_has_no_entry_cap() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a/Cargo.lock", "b/Cargo.lock", "c/Cargo.lock"] {
        write(dir.path(), name, LOCK);
    }

    let found = scan(dir.path(), false, 4).unwrap();

    assert_eq!(found.files.len(), 3);
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    fn make_fifo(path: &Path) {
        let status = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(status.success());
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_linked_folder_is_not_entered_and_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "Cargo.lock", LOCK);
        write(dir.path(), "Cargo.lock", LOCK);
        symlink(outside.path(), dir.path().join("vendor")).unwrap();

        let found = scan_default(dir.path());

        assert_eq!(found.files, paths(&["Cargo.lock"]));
        assert_eq!(
            found.unreadable,
            [(PathBuf::from("vendor"), Unreadable::Link)]
        );
    }

    #[test]
    fn a_project_file_link_into_a_pruned_folder_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), ".hidden/package-lock.json", LOCK);
        symlink(&target, dir.path().join("package-lock.json")).unwrap();

        let found = scan_default(dir.path());

        assert_eq!(found.files, paths(&[]));
        assert_eq!(
            found.unreadable,
            [(PathBuf::from("package-lock.json"), Unreadable::Link)]
        );
    }

    #[test]
    fn a_link_to_a_file_with_another_name_is_skipped_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), "notes.md", "notes");
        symlink(&target, dir.path().join("README.md")).unwrap();

        let found = scan_default(dir.path());

        assert_eq!(found.unreadable, []);
        assert_eq!(found.links_skipped, 1);
    }

    #[test]
    fn a_folder_and_a_found_file_that_cannot_be_read_are_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let locked_file = write(dir.path(), "Cargo.lock", LOCK);
        write(dir.path(), "closed/Cargo.lock", LOCK);
        set_mode(&locked_file, 0o000);
        set_mode(&dir.path().join("closed"), 0o000);

        let found = scan_default(dir.path());
        set_mode(&dir.path().join("closed"), 0o755);

        assert_eq!(found.files, paths(&[]));
        assert_eq!(
            found.unreadable,
            [
                (
                    PathBuf::from("Cargo.lock"),
                    Unreadable::Io(io::ErrorKind::PermissionDenied)
                ),
                (
                    PathBuf::from("closed"),
                    Unreadable::Io(io::ErrorKind::PermissionDenied)
                ),
            ]
        );
    }

    #[test]
    fn a_fifo_with_a_project_file_s_name_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        make_fifo(&dir.path().join("Cargo.lock"));

        let found = scan_default(dir.path());

        assert_eq!(
            found.unreadable,
            [(PathBuf::from("Cargo.lock"), Unreadable::NotRegular)]
        );
    }

    #[test]
    fn with_links_followed_a_linked_folder_is_entered_and_its_lock_file_found() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "Cargo.lock", LOCK);
        symlink(outside.path(), dir.path().join("vendor")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(found.files, paths(&["vendor/Cargo.lock"]));
        assert_eq!((found.unreadable.len(), found.links_skipped), (0, 0));
    }

    #[test]
    fn with_links_followed_a_project_file_link_to_the_same_name_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path(), ".hidden/package-lock.json", LOCK);
        symlink(&target, dir.path().join("package-lock.json")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(found.files, paths(&["package-lock.json"]));
        assert_eq!(found.unreadable, []);
    }

    #[test]
    fn with_links_followed_a_link_loop_is_one_unreadable_entry_and_the_walk_ends() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a/Cargo.lock", LOCK);
        symlink(dir.path(), dir.path().join("a").join("back")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(found.files, paths(&["a/Cargo.lock"]));
        assert_eq!(
            found.unreadable,
            [(PathBuf::from("a/back"), Unreadable::Walk)]
        );
    }

    #[test]
    fn with_links_followed_a_link_with_no_target_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        symlink(dir.path().join("gone"), dir.path().join("vendor")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(
            found.unreadable,
            [(
                PathBuf::from("vendor"),
                Unreadable::Io(io::ErrorKind::NotFound)
            )]
        );
    }

    #[test]
    fn with_links_followed_a_link_with_no_target_under_a_pruned_name_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        symlink(dir.path().join("gone"), dir.path().join("node_modules")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(
            found.unreadable,
            [(
                PathBuf::from("node_modules"),
                Unreadable::Io(io::ErrorKind::NotFound)
            )]
        );
        assert_eq!(found.folders_pruned, 0);
    }

    #[test]
    fn with_links_followed_a_fifo_is_still_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let fifo = outside.path().join("Cargo.lock");
        make_fifo(&fifo);
        symlink(&fifo, dir.path().join("Cargo.lock")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(
            found.unreadable,
            [(PathBuf::from("Cargo.lock"), Unreadable::NotRegular)]
        );
    }

    #[test]
    fn with_links_followed_a_linked_folder_with_a_pruned_name_is_still_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        write(outside.path(), "Cargo.lock", LOCK);
        symlink(outside.path(), dir.path().join("node_modules")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(found.files, paths(&[]));
        assert_eq!((found.folders_pruned, found.unreadable.len()), (1, 0));
    }

    #[test]
    fn with_links_followed_a_cargo_lock_link_to_a_file_of_another_name_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = write(outside.path(), "private-notes", "MARKER\n");
        symlink(&target, dir.path().join("Cargo.lock")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(found.files, paths(&[]));
        assert_eq!(
            found.unreadable,
            [(PathBuf::from("Cargo.lock"), Unreadable::Link)]
        );
    }

    #[test]
    fn with_links_followed_a_requirements_link_to_another_text_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = write(outside.path(), "notes.txt", "MARKER\n");
        symlink(&target, dir.path().join("requirements.txt")).unwrap();

        let found = scan(dir.path(), true, MAX_WALKED_ENTRIES).unwrap();

        assert_eq!(
            found.unreadable,
            [(PathBuf::from("requirements.txt"), Unreadable::Link)]
        );
    }
}
