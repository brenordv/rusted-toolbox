use super::*;
use crate::local_scan::scan;
use crate::models::{LocalFile, LocalFolder};
use crate::test_server::{Fault, HOME, Operation, Request, Setup};
use crate::test_support::{Session, step_error};
use rstest::rstest;
use russh_sftp::protocol::File as SftpFile;
use std::fs;
use std::path::PathBuf;

const FOLDER: &str = "/home/tester/docs";

/// The folders that the server listed, in the order of the alphabet.
fn listed(session: &Session) -> Vec<String> {
    let requests = session.server.requests().into_iter();
    let mut folders: Vec<String> = requests
        .filter_map(|request| match request {
            Request::OpenFolder(path) => Some(path),
            _ => None,
        })
        .collect();
    folders.sort_unstable();
    folders
}

/// The places that the tool asked about one by one, in the order of the alphabet.
fn looked_up(session: &Session) -> Vec<String> {
    let requests = session.server.requests().into_iter();
    let mut places: Vec<String> = requests
        .filter_map(|request| match request {
            Request::Stat(path) => Some(path),
            _ => None,
        })
        .collect();
    places.sort_unstable();
    places
}

/// Looks in the home folder on the server for what the `sources` hold.
async fn find(session: &Session, sources: &[&str]) -> Existing {
    find_more(session, sources, Existing::new()).await
}

/// Like [`find`], with what is `known` before the look.
async fn find_more(session: &Session, sources: &[&str], known: Existing) -> Existing {
    let paths: Vec<_> = sources
        .iter()
        .map(|source| session.machine.path(source))
        .collect();
    let tree = scan(&paths, true).unwrap();
    find_existing(&session.sftp, HOME, &tree, known)
        .await
        .unwrap()
}

/// The places with a file and the places with a folder, each in the order of the alphabet.
fn places(existing: &Existing) -> (Vec<&str>, Vec<&str>) {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for (place, entry) in existing {
        match entry {
            Ok(RemoteEntry::File(_)) => files.push(&**place),
            Ok(RemoteEntry::Folder) => folders.push(&**place),
            other => panic!("{place}: {other:?}"),
        }
    }
    files.sort_unstable();
    folders.sort_unstable();
    (files, folders)
}

#[tokio::test]
async fn only_folders_that_both_sides_have_are_listed() {
    let session = Session::start(Setup::default()).await;
    for file in ["docs/a.txt", "docs/deep/b.txt", "docs/local/c.txt"] {
        session.machine.write_file(file, "");
    }
    for folder in ["docs/deep/other", "docs/remote", "other"] {
        fs::create_dir_all(session.server.local_path(folder)).unwrap();
    }
    for file in ["docs/a.txt", "docs/deep/b.txt", "docs/deep/x.txt", "x.txt"] {
        fs::write(session.server.local_path(file), "12345").unwrap();
    }

    let existing = find(&session, &["docs"]).await;

    let files = vec!["docs/a.txt", "docs/deep/b.txt"];
    assert_eq!(places(&existing), (files, vec!["", "docs", "docs/deep"]));
    assert_eq!(listed(&session), [FOLDER, "/home/tester/docs/deep"]);
    match &existing["docs/a.txt"] {
        Ok(RemoteEntry::File(file)) => {
            assert_eq!(file.size, Some(5));
            assert!(file.modified.is_some());
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_folder_that_two_sources_have_is_listed_once() {
    let session = Session::start(Setup::default()).await;
    session.machine.write_file("docs/a.txt", "");
    session.machine.write_file("all/docs/b.txt", "");
    fs::create_dir(session.server.local_path("docs")).unwrap();

    let existing = find(&session, &["docs", "all/"]).await;

    assert_eq!(places(&existing), (vec![], vec!["", "docs"]));
    assert_eq!(listed(&session), [HOME, FOLDER]);
}

#[tokio::test]
async fn a_local_folder_with_the_name_of_a_remote_file_is_not_listed() {
    let session = Session::start(Setup::default()).await;
    session.machine.write_file("docs/x", "");
    session.machine.write_file("docs/y/a.txt", "");
    fs::create_dir_all(session.server.local_path("docs/x")).unwrap();
    fs::write(session.server.local_path("docs/y"), "").unwrap();

    let existing = find(&session, &["docs"]).await;

    let expected = (vec!["docs/y"], vec!["", "docs", "docs/x"]);
    assert_eq!(places(&existing), expected);
    assert_eq!(listed(&session), [FOLDER]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_on_the_server_counts_as_what_it_points_to() {
    use std::os::unix::fs::symlink;
    let session = Session::start(Setup::default()).await;
    for file in ["docs/a.txt", "docs/deep/b.txt", "docs/broken"] {
        session.machine.write_file(file, "");
    }
    let remote = |path: &str| session.server.local_path(path);
    fs::create_dir(remote("docs")).unwrap();
    fs::create_dir(remote("folder")).unwrap();
    fs::write(remote("folder/b.txt"), "").unwrap();
    fs::write(remote("file"), "12345").unwrap();
    symlink(remote("folder"), remote("docs/deep")).unwrap();
    symlink(remote("file"), remote("docs/a.txt")).unwrap();
    symlink(remote("nothing"), remote("docs/broken")).unwrap();

    let mut existing = find(&session, &["docs"]).await;

    let broken = existing.remove("docs/broken");
    assert!(
        matches!(broken, Some(Ok(RemoteEntry::Missing))),
        "{broken:?}"
    );
    let files = vec!["docs/a.txt", "docs/deep/b.txt"];
    assert_eq!(places(&existing), (files, vec!["", "docs", "docs/deep"]));
    match &existing["docs/a.txt"] {
        Ok(RemoteEntry::File(file)) => assert_eq!(file.size, Some(5)),
        other => panic!("{other:?}"),
    }
}

/// Gives every entry of a listing the mode `mode`.
fn set_modes(names: &mut [SftpFile], mode: Option<u32>) {
    for name in names {
        name.attrs.permissions = mode;
    }
}

#[rstest]
#[case::no_mode(|names: &mut Vec<_>| set_modes(names, None))]
#[case::mode_without_a_type(|names: &mut Vec<_>| set_modes(names, Some(0o755)))]
#[tokio::test]
async fn the_tool_asks_for_an_entry_that_comes_without_a_type(
    #[case] change_listing: fn(&mut Vec<SftpFile>),
) {
    let setup = Setup {
        change_listing,
        ..Setup::default()
    };
    let session = Session::start(setup).await;
    session.machine.write_file("docs/deep/a.txt", "");
    fs::create_dir_all(session.server.local_path("docs/deep")).unwrap();
    fs::write(session.server.local_path("docs/deep/a.txt"), "").unwrap();

    let existing = find(&session, &["docs"]).await;

    let expected = (vec!["docs/deep/a.txt"], vec!["", "docs", "docs/deep"]);
    assert_eq!(places(&existing), expected);
}

/// Adds the files `shown` to a listing, and hides the entry `hidden`.
fn show_instead(names: &mut Vec<SftpFile>, hidden: &str, shown: &[&str]) {
    let file = FileAttributes {
        size: Some(1),
        permissions: Some(0o100_644),
        ..FileAttributes::empty()
    };
    names.retain(|name| name.filename != *hidden);
    names.extend(shown.iter().map(|name| SftpFile::new(*name, file.clone())));
}

/// A server that ignores letter case has the file under the wanted name too. Another one has not.
#[rstest]
#[case::small("a.txt", |names: &mut Vec<_>| show_instead(names, "a.txt", &["A.TXT"]))]
#[case::capital("A.txt", |names: &mut Vec<_>| show_instead(names, "A.txt", &["a.txt"]))]
#[case::two_others("a.txt", |names: &mut Vec<_>| show_instead(names, "a.txt", &["A.txt", "a.TXT"]))]
#[case::two_small_forms("νέος.txt", |names: &mut Vec<_>| show_instead(names, "νέος.txt", &["ΝΈΟΣ.TXT"]))]
#[case::small_form_first("straße", |names: &mut Vec<_>| show_instead(names, "straße", &["STRAẞE"]))]
#[tokio::test]
async fn the_tool_asks_once_for_a_name_that_the_listing_has_in_other_letters(
    #[case] wanted: &str,
    #[case] change_listing: fn(&mut Vec<SftpFile>),
    #[values(true, false)] ignores_case: bool,
) {
    let setup = Setup {
        change_listing,
        ..Setup::default()
    };
    let session = Session::start(setup).await;
    let place = format!("docs/{wanted}");
    session.machine.write_file(&place, "");
    fs::create_dir(session.server.local_path("docs")).unwrap();
    if ignores_case {
        fs::write(session.server.local_path(&place), "12345").unwrap();
    }

    let existing = find(&session, &["docs"]).await;

    match &existing[&place] {
        Ok(RemoteEntry::File(file)) if ignores_case => assert_eq!(file.size, Some(5)),
        Ok(RemoteEntry::Missing) if !ignores_case => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(existing.len(), 3, "{existing:?}");
    let asked = [FOLDER.to_owned(), format!("{HOME}/{place}")];
    assert_eq!(looked_up(&session), asked);
}

#[tokio::test]
async fn a_folder_that_the_listing_has_in_other_letters_is_listed() {
    let setup = Setup {
        change_listing: |names| {
            for name in names {
                name.filename = name.filename.replace("deep", "DEEP");
            }
        },
        ..Setup::default()
    };
    let session = Session::start(setup).await;
    session.machine.write_file("docs/deep/a.txt", "");
    fs::create_dir_all(session.server.local_path("docs/deep")).unwrap();
    fs::write(session.server.local_path("docs/deep/a.txt"), "").unwrap();

    let existing = find(&session, &["docs"]).await;

    let expected = (vec!["docs/deep/a.txt"], vec!["", "docs", "docs/deep"]);
    assert_eq!(places(&existing), expected);
    assert_eq!(listed(&session), [FOLDER, "/home/tester/docs/deep"]);
}

#[tokio::test]
async fn the_tool_never_asks_for_a_name_that_the_listing_has_or_does_not_have() {
    let setup = Setup {
        change_listing: |names| show_instead(names, "", &["A.TXT"]),
        ..Setup::default()
    };
    let session = Session::start(setup).await;
    session.machine.write_file("docs/a.txt", "");
    session.machine.write_file("docs/b.txt", "");
    fs::create_dir(session.server.local_path("docs")).unwrap();
    for file in ["docs/a.txt", "docs/c.txt"] {
        fs::write(session.server.local_path(file), "12345").unwrap();
    }

    let existing = find(&session, &["docs"]).await;

    assert_eq!(places(&existing), (vec!["docs/a.txt"], vec!["", "docs"]));
    assert_eq!(looked_up(&session), [FOLDER]);
}

#[tokio::test]
async fn a_refused_look_for_a_name_in_other_letters_is_the_error_of_its_place() {
    let setup = Setup {
        change_listing: |names| show_instead(names, "a.txt", &["A.TXT"]),
        ..Setup::default()
    };
    let fault = Fault::Refuse("Permission denied");
    let setup = setup.and_fault_at(Operation::Stat, "/home/tester/docs/a.txt", fault);
    let session = Session::start(setup).await;
    session.machine.write_file("docs/a.txt", "");
    fs::create_dir(session.server.local_path("docs")).unwrap();

    let mut existing = find(&session, &["docs"]).await;

    let error = existing.remove("docs/a.txt").unwrap().unwrap_err();
    assert_eq!(
        error.to_string(),
        "cannot look at /home/tester/docs/a.txt on the server: Permission denied"
    );
    assert_eq!(places(&existing), (vec![], vec!["", "docs"]));
}

#[rstest]
#[case::type_in_the_listing(|_: &mut Vec<_>| {})]
#[case::no_type_in_the_listing(|names: &mut Vec<_>| set_modes(names, None))]
#[case::other_letters_in_the_listing(|names: &mut Vec<_>| show_instead(names, "deep", &["DEEP"]))]
#[tokio::test]
async fn the_server_hears_nothing_about_what_is_known(
    #[case] change_listing: fn(&mut Vec<SftpFile>),
) {
    let setup = Setup {
        change_listing,
        ..Setup::default()
    };
    let session = Session::start(setup).await;
    session.machine.write_file("a.txt", "");
    session.machine.write_file("docs/deep/b.txt", "");
    fs::write(session.server.local_path("a.txt"), "").unwrap();
    fs::create_dir_all(session.server.local_path("docs/deep")).unwrap();
    let known = ["a.txt", "docs/deep"].map(|place| (place.to_owned(), Err(anyhow!("known"))));

    let mut existing = find_more(&session, &["a.txt", "docs"], known.into()).await;

    for place in ["a.txt", "docs/deep"] {
        let error = existing.remove(place).unwrap().unwrap_err();
        assert_eq!(error.to_string(), "known");
    }
    assert_eq!(places(&existing), (vec![], vec!["", "docs"]));
    assert_eq!(listed(&session), [FOLDER]);
    for place in ["a.txt", "docs/deep"] {
        let look = Request::Stat(format!("{HOME}/{place}"));
        assert!(!session.server.requests().contains(&look), "{place}");
    }
}

#[rstest]
#[case::backslash(r"docs/..\..\b.txt", r"one\two", r"the name contains `\`")]
#[case::colon("docs/10:30.log", "one:two", "the name contains `:`")]
#[case::dot_at_the_end("docs/a.txt.", "one.", "the name ends with a dot or a space")]
#[case::space_at_the_end("docs/a.txt ", "one ", "the name ends with a dot or a space")]
#[case::null_device("docs/NUL", "nul", "the name stands for a device")]
#[case::null_device_and_an_ending("docs/nul.tar.gz", "nul .d", "the name stands for a device")]
fn a_name_with_a_meaning_on_windows_is_impossible_there(
    #[case] bad_file: &str,
    #[case] bad_folder: &str,
    #[case] reason: &str,
) {
    let file = |place: &str| LocalFile {
        path: PathBuf::new(),
        place: place.to_owned(),
        size: 0,
        modified: None,
        mode: None,
    };
    let folder = |place: &str| LocalFolder {
        path: None,
        place: place.to_owned(),
    };
    let good_files = ["docs/a.txt", "docs/.nul", "docs/null.txt", "docs/a. b"].map(file);
    let tree = LocalTree {
        files: good_files.into_iter().chain([file(bad_file)]).collect(),
        folders: vec![folder(""), folder("docs"), folder(bad_folder)],
        ..LocalTree::default()
    };

    let impossible = impossible_on_windows(&tree);

    let mut places: Vec<_> = impossible.keys().collect();
    places.sort_unstable();
    assert_eq!(places, [bad_file, bad_folder]);
    for error in impossible.into_values() {
        let error = error.unwrap_err().to_string();
        assert!(error.contains(reason), "{error}");
    }
}

#[tokio::test]
async fn more_folders_than_the_limit_are_all_listed() {
    let session = Session::start(Setup::default()).await;
    let names: Vec<String> = (0..AT_ONCE * 2 + 1)
        .map(|number| format!("docs/{number:02}"))
        .collect();
    for name in &names {
        session.machine.write_file(&format!("{name}/a.txt"), "");
        fs::create_dir_all(session.server.local_path(name)).unwrap();
        fs::write(session.server.local_path(name).join("a.txt"), "").unwrap();
    }

    let existing = find(&session, &["docs"]).await;

    let (files, _) = places(&existing);
    let expected: Vec<String> = names.iter().map(|name| format!("{name}/a.txt")).collect();
    assert_eq!(files, expected);
}

#[tokio::test]
async fn create_folder_takes_a_folder_that_exists() {
    let session = Session::start(Setup::default()).await;

    create_folder(&session.sftp, FOLDER).await.unwrap();
    create_folder(&session.sftp, FOLDER).await.unwrap();

    assert!(session.server.local_path(FOLDER).is_dir());
}

#[rstest]
#[case::missing(None)]
#[case::refused_look(Some(Fault::Refuse("the look was refused")))]
#[tokio::test]
async fn create_folder_gives_the_refusal_of_the_creation(#[case] look: Option<Fault>) {
    let fault = Fault::Refuse("No space left");
    let mut setup = Setup::with_fault(Operation::MakeFolder, fault);
    if let Some(look) = look {
        setup = setup.and_fault_at(Operation::Stat, FOLDER, look);
    }
    let session = Session::start(setup).await;

    let error = step_error(create_folder(&session.sftp, FOLDER).await);

    assert_eq!(
        error,
        "cannot create the folder /home/tester/docs on the server: No space left"
    );
}

#[tokio::test]
async fn create_folder_fails_where_a_file_is() {
    let session = Session::start(Setup::default()).await;
    fs::write(session.server.local_path(FOLDER), "old").unwrap();

    let error = step_error(create_folder(&session.sftp, FOLDER).await);

    assert!(error.contains("cannot create the folder"), "{error}");
}

#[rstest]
#[case::creation(Setup::with_fault(Operation::MakeFolder, Fault::HangUp("bye")))]
#[case::look_after_a_refusal(
    Setup::with_fault(Operation::MakeFolder, Fault::Refuse("Failure"))
        .and_fault_at(Operation::Stat, FOLDER, Fault::HangUp("bye"))
)]
#[tokio::test]
async fn create_folder_tells_a_lost_connection_from_a_refusal(#[case] setup: Setup) {
    let session = Session::start(setup).await;

    let result = create_folder(&session.sftp, FOLDER).await;

    assert!(matches!(result, Err(Failure::Connection(_))), "{result:?}");
}
