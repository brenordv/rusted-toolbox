//! Which path on the server a source goes to. Paths on the server always use `/`.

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
pub fn join(folder: &str, name: &str) -> String {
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
}
