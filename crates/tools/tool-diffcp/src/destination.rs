//! Which path on the server a source goes to. Paths on the server always use `/`.
//!
//! The *place* of a file or folder is its path below the destination folder. The place of the
//! destination folder itself is empty.

use std::ffi::OsStr;
use std::path::Path;

/// The name that the folder `source` gets in the destination. `None` when its content goes there
/// directly: a path that ends in a separator or a dot, or that has no name, such as `..` or `/`.
pub fn own_name(source: &Path) -> Option<&OsStr> {
    let name = source.file_name()?;
    // `file_name` looks through separators and dots at the end.
    let written = source.as_os_str().as_encoded_bytes();
    written.ends_with(name.as_encoded_bytes()).then_some(name)
}

/// The place of `name` in the folder with the place `folder`.
pub fn place_in(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The place of the folder that `place` is in.
fn folder_of(place: &str) -> &str {
    place.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The places of all folders that `place` is in, the closest one first. The destination folder is in
/// none.
pub fn folders_above(place: &str) -> impl Iterator<Item = &str> {
    let mut below = place;
    std::iter::from_fn(move || {
        if below.is_empty() {
            return None;
        }
        below = folder_of(below);
        Some(below)
    })
}

/// The full path of `place` on the server, below the folder `destination`.
pub fn remote_path(destination: &str, place: &str) -> String {
    if place.is_empty() {
        destination.to_owned()
    } else {
        join(destination, place)
    }
}

/// The full path of the folder that `path`, a full path, is in, and the name of `path` there.
pub fn split_last(path: &str) -> (&str, &str) {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    (if folder.is_empty() { "/" } else { folder }, name)
}

/// Whether `path`, as written on the command line, can only be a folder.
pub fn must_be_a_folder(path: &str) -> bool {
    path.is_empty() || path.ends_with('/')
}

/// `path` as a full path without a `/` at its end. A path without a `/` at its start begins in
/// `home`.
pub fn full_path(home: &str, path: &str) -> String {
    let full = if path.starts_with('/') {
        path.to_owned()
    } else {
        join(home, path)
    };
    let without_end = full.trim_end_matches('/');
    if without_end.is_empty() {
        "/".to_owned()
    } else {
        without_end.to_owned()
    }
}

/// The path of `name` in `folder`.
fn join(folder: &str, name: &str) -> String {
    format!("{}/{name}", folder.trim_end_matches('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::empty("", true)]
    #[case::slash_at_the_end("/srv/app/", true)]
    #[case::root("/", true)]
    #[case::name("/srv/app", false)]
    #[case::name_in_home("app", false)]
    fn an_empty_path_and_a_path_that_ends_in_a_slash_are_folders(
        #[case] path: &str,
        #[case] expected: bool,
    ) {
        assert_eq!(must_be_a_folder(path), expected);
    }

    #[rstest]
    #[case::full("/srv/app", "/srv/app")]
    #[case::full_folder("/srv/app/", "/srv/app")]
    #[case::root("/", "/")]
    #[case::two_slashes("//", "/")]
    #[case::home("", "/home/ana")]
    #[case::in_home("docs/x", "/home/ana/docs/x")]
    #[case::folder_in_home("docs/", "/home/ana/docs")]
    fn full_path_starts_in_the_home_folder(#[case] path: &str, #[case] expected: &str) {
        assert_eq!(full_path("/home/ana", path), expected);
    }

    #[rstest]
    #[case::folder("/srv", "/srv/a.txt")]
    #[case::folder_with_a_slash("/srv/", "/srv/a.txt")]
    #[case::root("/", "/a.txt")]
    fn join_puts_one_slash_between_the_folder_and_the_name(
        #[case] folder: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(join(folder, "a.txt"), expected);
    }

    #[rstest]
    #[case::name("dir", Some("dir"))]
    #[case::path("./up/dir", Some("dir"))]
    #[case::name_with_a_dot_at_the_end("dir.", Some("dir."))]
    #[case::slash_at_the_end("./dir/", None)]
    #[case::two_slashes_at_the_end("dir//", None)]
    #[case::dot_at_the_end("dir/.", None)]
    #[case::dot(".", None)]
    #[case::parent("..", None)]
    #[case::parent_of_a_folder("dir/..", None)]
    #[case::root("/", None)]
    fn a_source_has_a_name_unless_its_path_means_the_content(
        #[case] source: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(own_name(Path::new(source)), expected.map(OsStr::new));
    }

    #[cfg(windows)]
    #[rstest]
    #[case::path(r".\up\dir", Some("dir"))]
    #[case::backslash_at_the_end(r".\dir\", None)]
    #[case::dot_at_the_end(r"dir\.", None)]
    #[case::drive(r"C:\", None)]
    fn a_windows_source_follows_the_same_rule(
        #[case] source: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(own_name(Path::new(source)), expected.map(OsStr::new));
    }

    #[test]
    fn a_place_grows_from_the_destination_folder() {
        assert_eq!(place_in("", "docs"), "docs");
        assert_eq!(place_in("docs", "a.txt"), "docs/a.txt");
    }

    #[rstest]
    #[case::in_a_folder("docs/deep/a.txt", "docs/deep")]
    #[case::in_the_destination("a.txt", "")]
    #[case::destination("", "")]
    fn folder_of_goes_up_one_folder(#[case] place: &str, #[case] expected: &str) {
        assert_eq!(folder_of(place), expected);
    }

    #[rstest]
    #[case::deep("docs/deep/a.txt", &["docs/deep", "docs", ""])]
    #[case::in_the_destination("a.txt", &[""])]
    #[case::destination("", &[])]
    fn folders_above_goes_up_to_the_destination(#[case] place: &str, #[case] expected: &[&str]) {
        assert_eq!(folders_above(place).collect::<Vec<_>>(), expected);
    }

    #[rstest]
    #[case::destination("/srv", "", "/srv")]
    #[case::root("/", "", "/")]
    #[case::file("/srv", "docs/a.txt", "/srv/docs/a.txt")]
    #[case::file_in_the_root("/", "docs/a.txt", "/docs/a.txt")]
    fn remote_path_is_below_the_destination(
        #[case] destination: &str,
        #[case] place: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(remote_path(destination, place), expected);
    }

    #[rstest]
    #[case::deep("/srv/app/a.txt", ("/srv/app", "a.txt"))]
    #[case::in_the_root("/srv", ("/", "srv"))]
    #[case::root("/", ("/", ""))]
    fn split_last_gives_the_folder_as_a_full_path(
        #[case] path: &str,
        #[case] expected: (&str, &str),
    ) {
        assert_eq!(split_last(path), expected);
    }
}
