//! Runs that check the copied files on the server.

use super::dry_run::changes;
use super::interruptions::interrupt;
use super::sync::docs_config;
use super::*;
use crate::test_support::Session;

const D: &str = "/home/tester/d.txt";

/// Copies [`three_files`] with a check to a server with `setup`.
async fn copy_and_check(setup: Setup) -> (TestServer, Seen) {
    copy_with(setup, |_| {}).await
}

/// Like [`copy_and_check`], with other settings.
async fn copy_with(setup: Setup, change: impl FnOnce(&mut CopyConfig)) -> (TestServer, Seen) {
    let (server, machine) = start(setup).await;
    let mut config = CopyConfig {
        verify: true,
        ..three_files(&server, &machine)
    };
    change(&mut config);
    let seen = run_and_watch(&config, &machine).await;
    (server, seen)
}

#[tokio::test]
async fn good_copies_pass_the_check_in_one_command() {
    let (server, seen) = copy_and_check(Setup::default()).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(seen.warnings.is_empty(), "{:?}", seen.warnings);
    assert_eq!(
        seen.summary(),
        "Copied 3 files (6 bytes), skipped 0, failed 0. Verified 3."
    );
    assert_eq!(server.hashed_files(), [B, C, D]);
    assert_eq!(server.commands().len(), 2, "one check and one list");
}

#[tokio::test]
async fn another_hash_on_the_server_is_a_failure_of_the_file() {
    let setup = Setup {
        change_hash_line: |line| {
            let digits = "0".repeat(64);
            let is_c = line.ends_with("/c.txt");
            Some(if is_c { digits + &line[64..] } else { line })
        },
        ..Setup::default()
    };

    let (_server, seen) = copy_and_check(setup).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (4 bytes), skipped 0, failed 1. Verified 2."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let error = &seen.errors[0];
    assert!(error.contains("cannot verify the copy of "), "{error}");
    assert!(
        error.contains(
            "c.txt to /home/tester/c.txt on the server: the hash on the server is different"
        ),
        "{error}"
    );
    assert!(seen.warnings.is_empty(), "{:?}", seen.warnings);
}

#[tokio::test]
async fn a_copy_without_a_hash_is_a_failure_of_the_file() {
    let fault = Fault::Refuse("Permission denied");
    let setup = Setup::default().and_fault_at(Operation::HashFile, C, fault);

    let (_server, seen) = copy_and_check(setup).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (4 bytes), skipped 0, failed 1. Verified 2."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0]
            .contains("c.txt to /home/tester/c.txt on the server: the server gave no hash"),
        "{:?}",
        seen.errors
    );
    assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    assert!(
        seen.warnings[0].contains(
            "the server gave no hash for 1 file (exit code 123): sha256sum: /home/tester/c.txt: \
             Permission denied"
        ),
        "{:?}",
        seen.warnings
    );
}

#[rstest]
#[case::three_files(
    3,
    "3 files arrived but were not checked",
    "Copied 0 files (0 bytes), skipped 0, failed 3. Verified 0."
)]
#[case::one_file(
    1,
    "1 file arrived but was not checked",
    "Copied 0 files (0 bytes), skipped 0, failed 1. Verified 0."
)]
#[tokio::test]
async fn an_answer_that_does_not_match_the_list_is_one_error_for_all_files(
    #[case] files: usize,
    #[case] start_of_error: &str,
    #[case] summary: &str,
) {
    let setup = Setup {
        closes_channel_at: Some(Operation::HashFile),
        ..Setup::default()
    };

    let (_server, seen) = copy_with(setup, |config| config.sources.truncate(files)).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.summary(), summary);
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let expected = format!(
        "{start_of_error}: the answer of the server does not match the list of files (exit code 0)"
    );
    assert!(seen.errors[0].contains(&expected), "{:?}", seen.errors);
    assert!(seen.warnings.is_empty(), "{:?}", seen.warnings);
}

#[tokio::test]
async fn only_the_copied_files_are_checked() {
    let (server, machine) = start(Setup::default()).await;
    fs::write(server.local_path("b.txt"), "old").unwrap();
    let config = CopyConfig {
        compare: CompareMode::Missing,
        verify: true,
        ..three_files(&server, &machine)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (5 bytes), skipped 1, failed 0. Verified 2."
    );
    assert_eq!(server.hashed_files(), [C, D]);
}

#[rstest]
#[case::refused_write(Operation::Write)]
#[case::refused_time(Operation::SetTimes)]
#[tokio::test]
async fn a_file_that_failed_already_is_not_checked(#[case] operation: Operation) {
    let setup = Setup::default().and_fault_at(operation, C, Fault::Refuse("Failure"));

    let (server, seen) = copy_with(setup, |config| config.preserve_timestamp = true).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (4 bytes), skipped 0, failed 1. Verified 2."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert_eq!(server.hashed_files(), [B, D]);
}

#[tokio::test]
async fn a_check_without_a_copied_file_runs_no_command() {
    let setup = Setup::with_fault(Operation::Open, Fault::Refuse("Failure"));

    let (server, seen) = copy_and_check(setup).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 0, failed 3. Verified 0."
    );
    assert_eq!(server.commands().len(), 1, "only the look for the command");
}

#[tokio::test]
async fn a_check_without_a_file_to_copy_needs_no_more_channels() {
    let setup = Setup {
        channels: 2,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "a");
    write_with_time(&server.local_path("docs/a.txt"), "old", 0);
    let config = CopyConfig {
        verify: true,
        ..docs_config(&server, &machine, CompareMode::Missing)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 0 files (0 bytes), skipped 1, failed 0. Verified 0."
    );
}

/// The first channel is for SFTP, and the second one for the look for the command.
#[tokio::test]
async fn a_server_that_refuses_the_channel_for_the_check_gets_no_file() {
    let setup = Setup {
        channels: 2,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "a");
    let config = CopyConfig {
        verify: true,
        ..docs_config(&server, &machine, CompareMode::All)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.stdout,
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 0, not reached 1. Not \
         verified 0.\n"
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the server did not open a channel for the hash command"),
        "{:?}",
        seen.errors
    );
    assert!(!seen.errors[0].contains("--workers"), "{:?}", seen.errors);
    assert_eq!(changes(&server), []);
}

const NOT_VERIFIED: &str = "Stopped early. Copied 3 files (6 bytes), skipped 0, failed 0, not \
                            reached 0. Not verified 3.";

#[tokio::test]
async fn a_command_that_is_refused_after_the_copy_leaves_the_files_without_a_check() {
    let setup = Setup {
        commands: 1,
        ..Setup::default()
    };

    let (server, seen) = copy_and_check(setup).await;

    assert_eq!(seen.outcome, RunOutcome::Completed);
    assert!(!seen.all_ok);
    assert_eq!(seen.summary(), NOT_VERIFIED);
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the server refused to run the command"),
        "{:?}",
        seen.errors
    );
    assert_eq!(files_on(&server), ["b.txt", "c.txt", "d.txt"]);
}

#[tokio::test]
async fn a_connection_that_drops_during_the_check_leaves_the_files_without_a_check() {
    let fault = Fault::HangUp("server is going down");
    let setup = Setup::default().and_fault_at(Operation::HashFile, C, fault);

    let (_server, seen) = copy_and_check(setup).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.summary(), NOT_VERIFIED);
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the server said: server is going down"),
        "{:?}",
        seen.errors
    );
}

#[tokio::test]
async fn ctrl_c_during_the_check_leaves_the_files_without_a_check() {
    let setup = Setup::default().and_fault_at(Operation::HashFile, C, Fault::Silence);
    let (server, machine) = start(setup).await;
    let config = CopyConfig {
        verify: true,
        ..three_files(&server, &machine)
    };

    let is_time = |requests: &[Request]| requests.contains(&Request::HashFile(C.to_owned()));
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(seen.summary(), NOT_VERIFIED);
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
}

#[tokio::test]
async fn a_run_can_compare_hashes_and_check_the_copies() {
    let (server, machine) = start(Setup::default()).await;
    let config = CopyConfig {
        compare: CompareMode::Hashes,
        verify: true,
        ..three_files(&server, &machine)
    };
    fs::write(server.local_path("b.txt"), "b").unwrap();
    fs::write(server.local_path("c.txt"), "xx").unwrap();

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 2 files (5 bytes), skipped 1, failed 0. Verified 2."
    );
    assert_eq!(server.hashed_files(), [B, C, D, C]);
}

#[tokio::test]
async fn a_check_without_a_hash_command_copies_nothing() {
    let session = Session::start(Setup::default()).await;
    let config = CopyConfig {
        verify: true,
        ..three_files(&session.server, &session.machine)
    };
    let tree = scan(&config.sources, config.recursive).unwrap();
    let mut report = Report::new(std::io::sink(), false, false);

    let result = session
        .tree_copy(&config, &mut report, &mut Workers::default())
        .run(tree, Existing::new())
        .await;

    assert!(matches!(result, Err(Failure::Step(_))), "{result:?}");
    assert_eq!(changes(&session.server), []);
}

#[tokio::test]
async fn the_log_has_the_check_as_a_step() {
    let (server, machine) = start(Setup::default()).await;
    let config = CopyConfig {
        verify: true,
        ..three_files(&server, &machine)
    };
    let log = LogCapture::start_with_log_records();

    let result = run(&config, &machine.environment, std::io::sink(), Arc::default).await;

    assert!(result.all_ok);
    for part in [
        "step started step=\"verify\" files=3 bytes=6",
        "step ended step=\"verify\" elapsed_ms=",
    ] {
        assert_eq!(log.at("DEBUG", part).len(), 1, "{part}");
    }
}
