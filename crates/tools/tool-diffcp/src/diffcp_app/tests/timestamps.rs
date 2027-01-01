//! The time of a copied file.

use super::*;
use std::fs::File;
use std::time::{SystemTime, UNIX_EPOCH};

const A_TIME: u64 = 1_000_000_000;

fn set_local_time(path: &Path, time: SystemTime) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

/// Copies `a.txt` with the text `hello` and the modification time `time`, and preserves the time.
async fn copy_with_time(server: &TestServer, machine: &Machine, time: SystemTime) -> Seen {
    let source = machine.write_file("a.txt", "hello");
    set_local_time(&source, time);
    let config = CopyConfig {
        preserve_timestamp: true,
        ..config(server, &source, "")
    };
    run_and_watch(&config, machine).await
}

fn time_on(server: &TestServer) -> SystemTime {
    let metadata = fs::metadata(server.local_path("a.txt")).unwrap();
    metadata.modified().unwrap()
}

fn set_times(server: &TestServer) -> Vec<Request> {
    let mut requests = server.requests();
    requests.retain(|request| matches!(request, Request::SetTimes { .. }));
    requests
}

#[tokio::test]
async fn a_preserved_time_is_right_to_the_second() {
    let (server, machine) = start(Setup::default()).await;
    let time = UNIX_EPOCH + Duration::from_secs(A_TIME);

    let seen = copy_with_time(&server, &machine, time + Duration::from_millis(900)).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(time_on(&server), time);
    let time = Some(A_TIME as u32);
    let request = Request::SetTimes {
        path: format!("{HOME}/a.txt"),
        accessed: time,
        modified: time,
    };
    assert_eq!(set_times(&server), [request]);
}

#[tokio::test]
async fn without_the_flag_the_file_has_the_time_of_the_copy() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.write_file("a.txt", "hello");
    set_local_time(&source, UNIX_EPOCH + Duration::from_secs(A_TIME));

    let seen = run_and_watch(&config(&server, &source, ""), &machine).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert!(set_times(&server).is_empty());
    assert!(time_on(&server) > UNIX_EPOCH + Duration::from_secs(A_TIME + 1));
}

#[rstest]
#[case::before_1970(UNIX_EPOCH - Duration::from_secs(5))]
#[case::after_2106(UNIX_EPOCH + Duration::from_secs(u32::MAX as u64 + 5))]
#[tokio::test]
async fn a_time_that_sftp_does_not_have_gives_a_warning(#[case] time: SystemTime) {
    let (server, machine) = start(Setup::default()).await;

    let seen = copy_with_time(&server, &machine, time).await;

    assert!(seen.all_ok, "{:?}", seen.errors);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (5 bytes), skipped 0, failed 0."
    );
    assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    assert!(
        seen.warnings[0].contains("a.txt was not set on the server"),
        "{:?}",
        seen.warnings
    );
    assert!(set_times(&server).is_empty());
}

#[tokio::test]
async fn a_refused_time_is_a_failure_that_says_that_the_content_arrived() {
    let fault = Fault::Refuse("Operation\u{1b}c refused");
    let setup = Setup::default().and_fault_at(Operation::SetTimes, "/home/tester/b.txt", fault);
    let (server, machine) = start(setup).await;
    machine.write_file("a.txt", "a");
    machine.write_file("b.txt", "bbbb");
    let config = CopyConfig {
        preserve_timestamp: true,
        ..config_for(&server, &machine, &["a.txt", "b.txt"], "")
    };

    let seen = run_and_watch(&config, &machine).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Copied 1 file (1 bytes), skipped 0, failed 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    for part in [
        "b.txt to /home/tester/b.txt on the server",
        r"failed to set the time: Operation\u{1b}c refused",
        "The content of the file arrived",
    ] {
        assert!(seen.errors[0].contains(part), "{part} in {:?}", seen.errors);
    }
    assert_eq!(fs::read(server.local_path("b.txt")).unwrap(), b"bbbb");
}

#[tokio::test]
async fn a_connection_that_drops_at_the_time_leaves_a_copied_file() {
    let fault = Fault::HangUp("server is going down");
    let (server, machine) = start(Setup::with_fault(Operation::SetTimes, fault)).await;

    let seen = copy_with_time(&server, &machine, UNIX_EPOCH).await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 1 file (5 bytes), skipped 0, failed 0, not reached 0."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the connection was lost"),
        "{:?}",
        seen.errors
    );
}
