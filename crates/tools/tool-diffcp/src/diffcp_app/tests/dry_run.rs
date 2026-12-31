//! Runs that only say what they would do.

use super::*;

/// The requests that change something on the server.
fn changes(server: &TestServer) -> Vec<Request> {
    let mut requests = server.requests();
    requests.retain(|request| {
        matches!(
            request,
            Request::MakeFolder(_)
                | Request::Open { .. }
                | Request::Write(_)
                | Request::SetTimes { .. }
        )
    });
    requests
}

/// Every file in the home folder on the server, with its content and its time.
fn content_of(server: &TestServer) -> Vec<(String, Vec<u8>, SystemTime)> {
    let files = files_on(server).into_iter();
    files
        .map(|file| {
            let path = server.local_path(&file);
            let time = fs::metadata(&path).unwrap().modified().unwrap();
            (file, fs::read(path).unwrap(), time)
        })
        .collect()
}

fn sorted_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.lines().collect();
    lines.sort_unstable();
    lines
}

/// Local: files that are the same on the server, different, and missing there. The server has a folder
/// with the name of the file `docs/folder`, and a file with the name of the folder `docs/file`.
async fn start_with_everything() -> (TestServer, Machine) {
    let (server, machine) = start(Setup::default()).await;
    machine.answer_again(PASSWORD);
    let time = UNIX_EPOCH + Duration::from_secs(A_TIME);
    for file in ["same", "size", "folder", "file/x", "new/deep/y", "z"] {
        let path = machine.write_file(&format!("docs/{file}"), "local");
        set_modified(&path, time);
    }
    fs::create_dir_all(machine.path("docs/empty")).unwrap();
    fs::create_dir_all(server.local_path("docs/folder")).unwrap();
    for (file, content) in [("same", "other"), ("size", "longer"), ("file", "a file")] {
        let path = server.local_path("docs").join(file);
        fs::write(&path, content).unwrap();
        set_modified(&path, time);
    }
    (server, machine)
}

#[rstest]
#[case::all(
    CompareMode::All,
    "",
    "Would copy 4 files (20 bytes), skipped 0, failed 2."
)]
#[case::sync(
    CompareMode::Times,
    "",
    "Would copy 3 files (15 bytes), skipped 1, failed 2."
)]
#[case::ignore_existing(
    CompareMode::Missing,
    "",
    "Would copy 2 files (10 bytes), skipped 2, failed 2."
)]
#[case::new_destination(
    CompareMode::Times,
    "new",
    "Would copy 6 files (30 bytes), skipped 0, failed 0."
)]
#[tokio::test]
async fn a_dry_run_changes_nothing_and_says_what_the_run_then_does(
    #[case] compare: CompareMode,
    #[case] destination: &str,
    #[case] summary: &str,
) {
    let (server, machine) = start_with_everything().await;
    let config = CopyConfig {
        compare,
        preserve_timestamp: true,
        ..config_for(&server, &machine, &["docs"], destination)
    };
    let before = content_of(&server);

    let dry = CopyConfig {
        dry_run: true,
        ..config.clone()
    };
    let dry = run_and_watch(&dry, &machine).await;

    assert_eq!(changes(&server), []);
    assert_eq!(content_of(&server), before);
    assert!(!server.local_path("new").exists());
    assert_eq!(dry.summary(), summary);
    assert_eq!(dry.all_ok, summary.ends_with("failed 0."));

    let real = run_and_watch(&config, &machine).await;

    let as_done = dry
        .stdout
        .replace("would ", "")
        .replace("Would copy", "Copied");
    assert_eq!(sorted_lines(&as_done), sorted_lines(&real.stdout));
    assert_eq!(dry.all_ok, real.all_ok);
    let [mut dry_errors, mut real_errors] = [dry.errors, real.errors];
    dry_errors.sort_unstable();
    real_errors.sort_unstable();
    assert_eq!(dry_errors, real_errors);
}

#[tokio::test]
async fn a_dry_run_has_a_line_for_each_action_without_the_verbose_flag() {
    let (server, machine) = start(Setup::default()).await;
    machine.write_file("docs/a.txt", "hello");
    let config = CopyConfig {
        dry_run: true,
        verbose: false,
        ..config_for(&server, &machine, &["docs"], "new")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        format!(
            "would create folder /home/tester/new\n\
             would create folder /home/tester/new/docs\n\
             would copy {} (new)\n\
             Would copy 1 file (5 bytes), skipped 0, failed 0.\n",
            shown_path(&machine.path("docs").join("a.txt"))
        )
    );
}

/// Copies `a.txt` with five bytes to `destination` in a dry run.
async fn dry_copy_hello(setup: Setup, destination: &str) -> Seen {
    let (server, machine) = start(setup).await;
    fs::create_dir(server.local_path("docs")).unwrap();
    fs::write(server.local_path("a-file"), "old").unwrap();
    let source = machine.write_file("a.txt", "hello");
    let config = CopyConfig {
        dry_run: true,
        ..config(&server, &source, destination)
    };
    let seen = run_and_watch(&config, &machine).await;
    assert_eq!(changes(&server), []);
    seen
}

#[rstest]
#[case::new_name("docs/b.txt", "(new)")]
#[case::name_of_a_file("a-file", "(overwrites)")]
#[tokio::test]
async fn a_dry_run_of_one_file_with_a_new_name_finds_the_folder(
    #[case] destination: &str,
    #[case] reason: &str,
) {
    let seen = dry_copy_hello(Setup::default(), destination).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(seen.stdout.contains(reason), "{}", seen.stdout);
    assert_eq!(
        seen.summary(),
        "Would copy 1 file (5 bytes), skipped 0, failed 0."
    );
}

#[rstest]
#[case::missing("typo/b.txt", "there is no folder /home/tester/typo")]
#[case::file("a-file/b.txt", "there is no folder /home/tester/a-file")]
#[case::refused_look(
    "closed/b.txt",
    "cannot look at /home/tester/closed on the server: Failure"
)]
#[tokio::test]
async fn a_dry_run_of_one_file_fails_without_the_folder_above(
    #[case] destination: &str,
    #[case] reason: &str,
) {
    let fault = Fault::Refuse("Failure");
    let setup = Setup::default().and_fault_at(Operation::Stat, "/home/tester/closed", fault);

    let seen = dry_copy_hello(setup, destination).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.stdout,
        "Would copy 0 files (0 bytes), skipped 0, failed 1.\n"
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let expected = format!("/home/tester/{destination} on the server: {reason}");
    assert!(seen.errors[0].contains(&expected), "{:?}", seen.errors);
}

#[tokio::test]
async fn a_connection_that_drops_at_the_folder_above_stops_a_dry_run() {
    let fault = Fault::HangUp("server is going down");
    let setup = Setup::default().and_fault_at(Operation::Stat, "/home/tester/typo", fault);

    let seen = dry_copy_hello(setup, "typo/b.txt").await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the connection was lost"),
        "{:?}",
        seen.errors
    );
}
