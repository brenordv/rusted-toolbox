//! Runs that compare the hashes of the files.

use super::dry_run::changes;
use super::interruptions::interrupt;
use super::sync::{assert_docs, docs_config};
use super::*;
use crate::models::RemoteFile;
use crate::test_server::WINDOWS_SOFTWARE;
use crate::test_support::Session;

const EQUAL: &str = "/home/tester/docs/equal";
const CONTENT: &str = "/home/tester/docs/content";

/// Local: `docs` with four files of five bytes. The server has the first three. One of them is equal and
/// has another time, one has the same time and another content, and one is longer.
async fn start_with_docs(setup: Setup) -> (TestServer, Machine) {
    let (server, machine) = start(setup).await;
    machine.answer_again(PASSWORD);
    for name in ["equal", "content", "size", "missing"] {
        write_with_time(&machine.path("docs").join(name), "local", 0);
    }
    for (name, content, seconds) in [
        ("equal", "local", 60),
        ("content", "other", 0),
        ("size", "longer", 0),
    ] {
        write_with_time(&server.local_path("docs").join(name), content, seconds);
    }
    (server, machine)
}

/// The names in the lines about files, with the reasons.
fn reasons(seen: &Seen) -> Vec<&str> {
    let lines = seen.stdout.lines().filter(|line| line.contains("copy "));
    let mut reasons: Vec<&str> = lines
        .filter_map(|line| line.rsplit(['/', '\\']).next())
        .filter(|line| line.ends_with(')'))
        .collect();
    reasons.sort_unstable();
    reasons
}

#[tokio::test]
async fn a_checksum_run_copies_another_content_and_skips_another_time() {
    let (server, machine) = start_with_docs(Setup::default()).await;

    let config = docs_config(&server, &machine, CompareMode::Hashes);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(seen.warnings.is_empty(), "{:?}", seen.warnings);
    assert_eq!(
        reasons(&seen),
        [
            "content (content differs)",
            "missing (new)",
            "size (size differs)"
        ]
    );
    assert_eq!(
        seen.summary(),
        "Copied 3 files (15 bytes), skipped 1, failed 0."
    );
    let expected = ["equal", "content", "size", "missing"].map(|name| (name, "local"));
    assert_docs(&server, expected);
    let time = fs::metadata(server.local_path(EQUAL)).unwrap().modified();
    let old_time = UNIX_EPOCH + Duration::from_secs(A_TIME + 60);
    assert_eq!(time.unwrap(), old_time, "the server keeps the equal file");

    let mut hashed = server.hashed_files();
    hashed.sort_unstable();
    assert_eq!(hashed, [CONTENT, EQUAL], "only files of the same size");
    assert_eq!(server.commands().len(), 2, "one check and one list");
}

#[tokio::test]
async fn a_dry_run_with_checksums_only_reads() {
    let (server, machine) = start_with_docs(Setup::default()).await;
    let config = docs_config(&server, &machine, CompareMode::Hashes);

    let dry = CopyConfig {
        dry_run: true,
        verify: true,
        ..config.clone()
    };
    let seen = run_and_watch(&dry, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Would copy 3 files (15 bytes), skipped 1, failed 0."
    );
    assert_eq!(changes(&server), []);
    assert_eq!(server.commands().len(), 2, "one check and one list");
    let real = run_and_watch(&config, &machine).await;
    assert_eq!(reasons(&seen), reasons(&real));
}

#[tokio::test]
async fn one_file_with_a_new_name_is_compared_by_its_hash() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.path("a.txt");
    write_with_time(&source, "local", 0);
    write_with_time(&server.local_path("b.txt"), "local", 60);
    let config = CopyConfig {
        compare: CompareMode::Hashes,
        ..config(&server, &source, "b.txt")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        "Copied 0 files (0 bytes), skipped 1, failed 0.\n"
    );
    assert_eq!(server.hashed_files(), ["/home/tester/b.txt"]);
}

#[rstest]
#[case::all(CompareMode::All)]
#[case::sync(CompareMode::Times)]
#[case::ignore_existing(CompareMode::Missing)]
#[tokio::test]
async fn a_run_without_hashes_sends_no_command(#[case] compare: CompareMode) {
    let (server, machine) = start_with_docs(Setup::default()).await;

    let config = docs_config(&server, &machine, compare);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(server.commands(), [""; 0]);
}

#[tokio::test]
async fn a_file_without_a_hash_is_copied_and_one_warning_counts_them() {
    let fault = Fault::Refuse("Permission denied");
    let setup = Setup::default().and_fault_at(Operation::HashFile, EQUAL, fault);
    let (server, machine) = start_with_docs(setup).await;

    let config = docs_config(&server, &machine, CompareMode::Hashes);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        reasons(&seen),
        [
            "content (content differs)",
            "equal (no hash)",
            "missing (new)",
            "size (size differs)"
        ]
    );
    assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    let expected = "the server gave no hash for 1 file (exit code 123): sha256sum: \
                    /home/tester/docs/equal: Permission denied";
    assert!(seen.warnings[0].contains(expected), "{:?}", seen.warnings);
}

#[tokio::test]
async fn an_answer_that_does_not_match_the_list_copies_every_file() {
    let setup = Setup {
        change_hash_line: |line| Some(format!("{line}\n{line}")),
        ..Setup::default()
    };
    let (server, machine) = start_with_docs(setup).await;

    let config = docs_config(&server, &machine, CompareMode::Hashes);
    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        reasons(&seen),
        [
            "content (no hash)",
            "equal (no hash)",
            "missing (new)",
            "size (size differs)"
        ]
    );
    assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    assert!(
        seen.warnings[0].contains("no hash for 2 files (exit code 0)"),
        "{:?}",
        seen.warnings
    );
}

/// Compares the files `docs/a` and `docs/gone`, which are equal on both sides. `docs/gone` goes away on
/// this machine between the scan and the comparison. The run knows that the server has the `folders`, and
/// it cannot create another one. Returns the result and the output.
async fn compare_after_a_loss(folders: &[&str], ctrl_c: bool) -> (Result<(), Failure>, String) {
    let refuse = Fault::Refuse("Failure");
    let setup = Setup::with_fault(Operation::MakeFolder, refuse).and_fault_at(
        Operation::Stat,
        "/home/tester/docs",
        refuse,
    );
    let session = Session::start(setup).await;
    let server = &session.server;
    let mut existing = Existing::new();
    for folder in folders {
        existing.insert((*folder).to_owned(), Ok(RemoteEntry::Folder));
    }
    for name in ["docs/a", "docs/gone"] {
        session.machine.write_file(name, "local");
        write_with_time(&server.local_path(name), "local", 0);
        let found = RemoteFile {
            size: Some(5),
            modified: None,
            mode: None,
        };
        existing.insert(name.to_owned(), Ok(RemoteEntry::File(found)));
    }
    let config = docs_config(server, &session.machine, CompareMode::Hashes);
    let tree = scan(&config.sources, config.recursive).unwrap();
    fs::remove_file(session.machine.path("docs/gone")).unwrap();
    let mut stdout = Vec::new();
    let mut report = Report::new(&mut stdout, true, false);

    let hasher = RemoteHasher::find(&session.connection).await.unwrap();
    let result = session
        .tree_copy(&config, &mut report, &mut Workers::default())
        .with_hasher(hasher, Arc::new(AtomicBool::new(ctrl_c)))
        .run(tree, existing)
        .await;
    report.finish();
    (result, String::from_utf8(stdout).unwrap())
}

#[tokio::test]
async fn ctrl_c_ends_the_hashing_of_the_local_files() {
    let (result, stdout) = compare_after_a_loss(&["", "docs"], true).await;

    assert!(
        matches!(&result, Err(Failure::Step(error)) if error.is::<Interrupted>()),
        "{result:?}"
    );
    assert_eq!(stdout, "Copied 0 files (0 bytes), skipped 0, failed 0.\n");
}

/// Another program can create `docs` and its files in the time between two looks of the tool.
#[tokio::test]
async fn compared_files_in_a_folder_that_fails_count_once() {
    let (result, stdout) = compare_after_a_loss(&[""], false).await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        stdout,
        "create folder /home/tester/docs\nCopied 0 files (0 bytes), skipped 1, failed 2.\n"
    );
}

#[tokio::test]
async fn a_local_file_that_cannot_be_read_fails_and_is_not_copied() {
    let log = LogCapture::start_with_log_records();

    let (result, stdout) = compare_after_a_loss(&["", "docs"], false).await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(stdout, "Copied 0 files (0 bytes), skipped 1, failed 1.\n");
    let errors = log.at("ERROR", "");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains(
            "gone to /home/tester/docs/gone on the server: failed to open the local file: "
        ),
        "{errors:?}"
    );
}

/// The server has the file with the name of the folder `docs/file`, so one local file fails before the
/// comparison starts.
async fn start_with_one_failure(fault: Fault) -> (TestServer, Machine) {
    let (server, machine) = start_with_docs(Setup::with_fault(Operation::HashFile, fault)).await;
    machine.write_file("docs/file/x", "x");
    fs::write(server.local_path("docs/file"), "a file").unwrap();
    (server, machine)
}

#[rstest]
#[case::run(
    false,
    "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 1, not reached 4.\n"
)]
#[case::dry_run(true, "Stopped early. No file was copied.\n")]
#[tokio::test]
async fn ctrl_c_during_the_comparison_ends_the_run(#[case] dry_run: bool, #[case] expected: &str) {
    let (server, machine) = start_with_one_failure(Fault::Silence).await;
    let config = CopyConfig {
        dry_run,
        ..docs_config(&server, &machine, CompareMode::Hashes)
    };

    let is_time = |requests: &[Request]| {
        let mut requests = requests.iter();
        requests.any(|request| matches!(request, Request::HashFile(_)))
    };
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(seen.stdout, expected);
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert_eq!(changes(&server), []);
}

/// The run and the hashing of the local file both look at the flag, and each of them can see it first.
#[tokio::test]
async fn ctrl_c_during_the_hashing_of_a_large_local_file_is_no_error() {
    const LARGE: u64 = 256 * 1024 * 1024;
    let setup = Setup::with_fault(Operation::HashFile, Fault::Silence);
    let (server, machine) = start(setup).await;
    let source = machine.write_file("a.txt", "");
    for path in [&source, &server.local_path("a.txt")] {
        File::create(path).unwrap().set_len(LARGE).unwrap();
    }
    let config = CopyConfig {
        compare: CompareMode::Hashes,
        ..config(&server, &source, "")
    };

    let is_time = |requests: &[Request]| {
        requests.contains(&Request::HashFile("/home/tester/a.txt".to_owned()))
    };
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    assert_eq!(
        seen.stdout,
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 0, not reached 1.\n"
    );
}

#[tokio::test]
async fn a_connection_that_drops_during_the_comparison_stops_the_run() {
    let (server, machine) = start_with_one_failure(Fault::HangUp("server is going down")).await;

    let config = docs_config(&server, &machine, CompareMode::Hashes);
    let seen = run_and_watch(&config, &machine).await;

    assert_eq!(seen.outcome, RunOutcome::Completed);
    assert!(!seen.all_ok);
    assert_eq!(
        seen.stdout,
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 1, not reached 4.\n"
    );
    assert_eq!(seen.errors.len(), 2, "{:?}", seen.errors);
    assert!(
        seen.errors[1].contains("the server said: server is going down"),
        "{:?}",
        seen.errors
    );
}

/// The server is empty, so no file needs a hash for the comparison.
#[rstest]
#[case::checksum(CompareMode::Hashes, false)]
#[case::test(CompareMode::All, true)]
#[tokio::test]
async fn a_server_that_cannot_hash_stops_the_run_before_it_changes_anything(
    #[case] compare: CompareMode,
    #[case] verify: bool,
    #[values(false, true)] dry_run: bool,
    #[values(true, false)] runs_commands: bool,
) {
    let setup = Setup {
        hash_command: None,
        commands: if runs_commands { usize::MAX } else { 0 },
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "a");
    let config = CopyConfig {
        verify,
        dry_run,
        ..docs_config(&server, &machine, compare)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let expected = if runs_commands {
        "the server cannot hash files"
    } else {
        "the server refused to run the command"
    };
    assert!(seen.errors[0].contains(expected), "{:?}", seen.errors);
    assert_eq!(changes(&server), []);
}

#[rstest]
#[case::checksum(CompareMode::Hashes, false)]
#[case::test(CompareMode::All, true)]
#[tokio::test]
async fn a_windows_server_gets_no_command_and_no_file(
    #[case] compare: CompareMode,
    #[case] verify: bool,
) {
    let setup = Setup {
        software: WINDOWS_SOFTWARE,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "a");
    let config = CopyConfig {
        verify,
        ..docs_config(&server, &machine, compare)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert!(
        seen.errors[0].contains("do not work with a server that runs Windows"),
        "{:?}",
        seen.errors
    );
    assert_eq!(server.requests(), [Request::Password, Request::StartSftp]);
}

#[tokio::test]
async fn the_log_tells_about_the_command_and_each_decision() {
    let (server, machine) = start_with_docs(Setup::default()).await;
    let config = docs_config(&server, &machine, CompareMode::Hashes);
    let log = LogCapture::start_with_log_records();

    let result = run(&config, &machine.environment, std::io::sink(), Arc::default).await;

    assert!(result.all_ok);
    for part in [
        "step started step=\"check the hash command\"",
        "step ended step=\"check the hash command\" command=\"xargs -0 sha256sum\" elapsed_ms=",
        "step started step=\"compare hashes\" files=2 bytes=10",
        "step ended step=\"compare hashes\" elapsed_ms=",
        "hash command ended command=\"xargs -0 sha256sum\" exit_code=0",
    ] {
        assert_eq!(log.at("DEBUG", part).len(), 1, "{part}");
    }
    let decisions = log.at("DEBUG", "file decided");
    assert_eq!(decisions.len(), 4, "{decisions:?}");
    for (path, decision) in [
        (EQUAL, "decision=\"skip\""),
        (CONTENT, "decision=\"copy\" reason=content differs"),
    ] {
        let found = decisions
            .iter()
            .any(|line| line.contains(path) && line.contains(decision));
        assert!(found, "{path} {decision} in {decisions:?}");
    }
}
