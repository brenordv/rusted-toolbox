//! Runs that upload several files at the same time.

use super::dry_run::changes;
use super::interruptions::{incomplete, interrupt};
use super::sync::{docs_config, opened_files};
use super::*;

const SIX: [&str; 6] = ["1.txt", "2.txt", "3.txt", "4.txt", "5.txt", "6.txt"];

/// The settings of a run that copies the files [`SIX`] to the home folder with four workers. Each file
/// has one byte.
fn six_files(server: &TestServer, machine: &Machine) -> CopyConfig {
    for name in SIX {
        machine.write_file(name, "x");
    }
    CopyConfig {
        workers: 4,
        ..config_for(server, machine, &SIX, "")
    }
}

/// The largest number of files that were open on the server at the same time.
fn most_open_files(server: &TestServer) -> usize {
    let mut open = 0;
    let mut most = 0;
    let requests = server.requests().into_iter();
    // The end of a listing is also a `Close`. All listings come before the first file.
    for request in requests.skip_while(|request| !matches!(request, Request::Open { .. })) {
        match request {
            Request::Open { .. } => open += 1,
            Request::Close => open -= 1,
            _ => {}
        }
        most = most.max(open);
    }
    most
}

#[tokio::test]
async fn many_files_arrive_once_and_at_most_four_are_open() {
    let (server, machine) = start(Setup::default()).await;
    let files: Vec<String> = (0..200)
        .map(|number| format!("docs/{number:03}.txt"))
        .collect();
    for file in &files {
        machine.write_file(file, file);
    }
    let config = CopyConfig {
        workers: 4,
        ..docs_config(&server, &machine, CompareMode::All)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 200 files (2.34 KB), skipped 0, failed 0."
    );
    assert_eq!(files_on(&server), files);
    for file in &files {
        let content = fs::read_to_string(server.local_path(file)).unwrap();
        assert_eq!(content, *file);
    }
    assert_eq!(opened_files(&server), 200);
    let most = most_open_files(&server);
    assert!((2..=4).contains(&most), "{most} files were open");
}

#[tokio::test]
async fn ctrl_c_with_four_workers_names_the_four_open_files() {
    let (server, machine) = start(Setup::with_fault(Operation::Write, Fault::Silence)).await;
    let config = six_files(&server, &machine);

    let seen = interrupt(&server, &machine, &config, |_| opened_files(&server) == 4).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 4, not reached 2."
    );
    assert_eq!(seen.stdout.lines().count(), 5, "{}", seen.stdout);
    assert_eq!(seen.errors.len(), 4, "{:?}", seen.errors);
    for name in &SIX[..4] {
        assert_eq!(incomplete(&seen, name), 1, "{name} in {:?}", seen.errors);
    }
    assert_eq!(opened_files(&server), 4);
}

/// The connection ends while `4.txt` is written. The server does not answer the writes of the others, and
/// it can be too early for some of them.
#[tokio::test]
async fn a_lost_connection_with_four_workers_counts_every_file_once() {
    let mut setup = Setup::default().and_fault_at(
        Operation::Write,
        "/home/tester/4.txt",
        Fault::HangUp("server is going down"),
    );
    for path in [
        "/home/tester/1.txt",
        "/home/tester/2.txt",
        "/home/tester/3.txt",
    ] {
        setup = setup.and_fault_at(Operation::Write, path, Fault::Silence);
    }
    let (server, machine) = start(setup).await;

    let seen = run_and_watch(&six_files(&server, &machine), &machine).await;

    assert_eq!(seen.outcome, RunOutcome::Completed);
    assert!(!seen.all_ok);
    let (reason, others) = seen.errors.split_last().unwrap();
    assert!(
        reason.contains("the server said: server is going down"),
        "{:?}",
        seen.errors
    );
    assert_eq!(incomplete(&seen, "4.txt"), 1, "{:?}", seen.errors);
    let counts = SIX.map(|name| incomplete(&seen, name));
    assert!(counts.iter().all(|count| *count <= 1), "{:?}", seen.errors);
    let failed = counts.iter().sum::<usize>();
    assert_eq!(others.len(), failed, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        format!(
            "Stopped early. Copied 0 files (0 bytes), skipped 0, failed {failed}, not reached {}.",
            6 - failed
        )
    );
}

/// The server refuses to open one file, and refuses the time of another one.
#[tokio::test]
async fn four_workers_set_the_times_and_check_the_copies() {
    let setup = Setup::default()
        .and_fault_at(
            Operation::Open,
            "/home/tester/2.txt",
            Fault::Refuse("Permission denied"),
        )
        .and_fault_at(
            Operation::SetTimes,
            "/home/tester/3.txt",
            Fault::Refuse("Failure"),
        );
    let (server, machine) = start(setup).await;
    let config = CopyConfig {
        verify: true,
        preserve_timestamp: true,
        progress: true,
        ..six_files(&server, &machine)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 4 files (4 bytes), skipped 0, failed 2. Verified 4."
    );
    let mut errors = seen.errors;
    errors.sort_unstable();
    assert_eq!(errors.len(), 2, "{errors:?}");
    for (error, name, reason) in [
        (&errors[0], "2.txt", "Permission denied"),
        (&errors[1], "3.txt", "The content of the file arrived"),
    ] {
        assert!(error.contains(name) && error.contains(reason), "{error}");
    }
    let mut checked = server.hashed_files();
    checked.sort_unstable();
    let expected = ["1.txt", "4.txt", "5.txt", "6.txt"].map(|name| format!("{HOME}/{name}"));
    assert_eq!(checked, expected);
}

#[tokio::test]
async fn a_closed_stdout_does_not_stop_the_workers() {
    let (server, machine) = start(Setup::default()).await;
    let config = six_files(&server, &machine);

    let result = run(&config, &machine.environment, ClosedPipe, Arc::default).await;

    assert!(result.all_ok);
    assert_eq!(files_on(&server), SIX);
}

/// The first channel is for SFTP. With a check of the copies, the second one was for the look for the hash
/// command. It is closed when the others open, and this server counts it all the same.
#[rstest]
#[case::copy(false, 4, "a channel for SFTP: ")]
#[case::copy_and_check(true, 6, "a channel for the hash command: ")]
#[tokio::test]
async fn a_server_with_too_few_channels_gets_no_folder_and_no_file(
    #[case] verify: bool,
    #[case] channels: usize,
    #[case] expected: &str,
) {
    for (channels, is_enough) in [(channels - 1, false), (channels, true)] {
        let setup = Setup {
            channels,
            ..Setup::default()
        };
        let (server, machine) = start(setup).await;
        let config = CopyConfig {
            verify,
            destination: server.target("new"),
            ..six_files(&server, &machine)
        };

        let seen = run_and_watch(&config, &machine).await;

        assert_eq!(seen.all_ok, is_enough, "{:?}", seen.errors);
        if is_enough {
            assert_eq!(files_on(&server).len(), 6);
            continue;
        }
        let summary =
            "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 0, not reached 6.";
        assert!(seen.stdout.starts_with(summary), "{}", seen.stdout);
        assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
        let error = &seen.errors[0];
        assert!(error.contains(expected), "{error}");
        assert!(error.ends_with(". Use a lower --workers"), "{error}");
        assert_eq!(changes(&server), []);
    }
}

/// SFTP has the only channel, so a lower number of workers does not help.
#[tokio::test]
async fn a_server_with_one_channel_cannot_check_the_copies() {
    let setup = Setup {
        channels: 1,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    let config = CopyConfig {
        verify: true,
        ..six_files(&server, &machine)
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    let error = &seen.errors[0];
    assert!(
        error.contains("a channel for the hash command: "),
        "{error}"
    );
    assert!(!error.contains("--workers"), "{error}");
    assert_eq!(changes(&server), []);
}

/// The server has every file already.
#[rstest]
#[case::one_worker(
    1,
    6,
    CompareMode::All,
    "Copied 6 files (6 bytes), skipped 0, failed 0."
)]
#[case::one_file(
    4,
    1,
    CompareMode::All,
    "Copied 1 file (1 bytes), skipped 0, failed 0."
)]
#[case::no_file_to_copy(
    4,
    6,
    CompareMode::Missing,
    "Copied 0 files (0 bytes), skipped 6, failed 0."
)]
#[tokio::test]
async fn a_second_channel_opens_only_for_a_second_worker_with_a_file(
    #[case] workers: usize,
    #[case] files: usize,
    #[case] compare: CompareMode,
    #[case] summary: &str,
) {
    let setup = Setup {
        channels: 1,
        ..Setup::default()
    };
    let (server, machine) = start(setup).await;
    for name in SIX {
        fs::write(server.local_path(name), "old").unwrap();
    }
    let mut config = CopyConfig {
        workers,
        compare,
        ..six_files(&server, &machine)
    };
    config.sources.truncate(files);

    let seen = run_and_watch(&config, &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(seen.summary(), summary);
}
