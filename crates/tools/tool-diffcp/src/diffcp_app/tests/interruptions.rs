//! Runs that end before their last file: Ctrl+C and a lost connection.

use super::*;
use std::pin::pin;
use std::sync::atomic::Ordering;

const B: &str = "/home/tester/b.txt";

/// Runs. Ctrl+C comes when the server has all the requests that `is_time` looks for, or never when the
/// run ends before that.
pub(super) async fn interrupt(
    server: &TestServer,
    machine: &Machine,
    config: &CopyConfig,
    is_time: impl Fn(&[Request]) -> bool,
) -> Seen {
    let ctrl_c = Arc::new(AtomicBool::new(false));

    let mut run = pin!(run_with(config, machine, || Arc::clone(&ctrl_c)));
    tokio::select! {
        seen = &mut run => seen,
        () = server.wait_for(is_time) => {
            ctrl_c.store(true, Ordering::Relaxed);
            run.await
        }
    }
}

fn opens(path: &str) -> impl Fn(&[Request]) -> bool {
    move |requests| {
        requests
            .iter()
            .any(|request| matches!(request, Request::Open { path: opened, .. } if opened == path))
    }
}

/// The number of the errors that call the file `path` incomplete.
fn incomplete(seen: &Seen, path: &str) -> usize {
    let texts = seen.errors.iter();
    texts
        .filter(|text| text.contains(path) && text.contains("incomplete on the server"))
        .count()
}

#[rstest]
#[case::open(Operation::Open)]
#[case::write(Operation::Write)]
#[case::close(Operation::Close)]
#[tokio::test]
async fn ctrl_c_names_the_incomplete_file_and_counts_the_rest(#[case] operation: Operation) {
    let setup = Setup::default().and_fault_at(operation, C, Fault::Silence);
    let (server, machine) = start(setup).await;
    let config = three_files(&server, &machine);

    let seen = interrupt(&server, &machine, &config, opens(C)).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 1 file (1 bytes), skipped 0, failed 1, not reached 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert_eq!(incomplete(&seen, C), 1, "{:?}", seen.errors);
    assert_eq!(seen.warnings.len(), 1, "{:?}", seen.warnings);
    assert!(seen.warnings[0].contains("Stopping"), "{:?}", seen.warnings);
}

#[tokio::test]
async fn ctrl_c_after_a_refused_write_names_each_file_once() {
    let setup = Setup::default()
        .and_fault_at(Operation::Write, B, Fault::Refuse("Failure"))
        .and_fault_at(Operation::Write, C, Fault::Silence);
    let (server, machine) = start(setup).await;
    let config = three_files(&server, &machine);

    let seen = interrupt(&server, &machine, &config, opens(C)).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 2, not reached 1."
    );
    assert_eq!(seen.errors.len(), 2, "{:?}", seen.errors);
    assert_eq!(incomplete(&seen, B), 1, "{:?}", seen.errors);
    assert_eq!(incomplete(&seen, C), 1, "{:?}", seen.errors);
}

#[rstest]
#[case::start_of_sftp(Operation::StartSftp, Request::StartSftp)]
#[case::look_at_the_destination(Operation::Stat, Request::Stat(HOME.to_owned()))]
#[case::list(Operation::OpenFolder, Request::OpenFolder(HOME.to_owned()))]
#[tokio::test]
async fn ctrl_c_before_the_decisions_leaves_no_file(
    #[case] operation: Operation,
    #[case] last: Request,
) {
    let (server, machine) = start(Setup::with_fault(operation, Fault::Silence)).await;
    machine.write_file("docs/b.txt", "b");
    let config = config_for(&server, &machine, &["docs/"], "");

    let is_time = |requests: &[Request]| requests.contains(&last);
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    assert!(!server.local_path("b.txt").exists());
}

#[rstest]
#[case::ctrl_c(Fault::Silence, RunOutcome::Interrupted)]
#[case::lost_connection(Fault::HangUp("server is going down"), RunOutcome::Completed)]
#[tokio::test]
async fn a_dry_run_that_ends_during_the_listing_has_no_result(
    #[case] fault: Fault,
    #[case] outcome: RunOutcome,
) {
    let (server, machine) = start(Setup::with_fault(Operation::OpenFolder, fault)).await;
    machine.write_file("docs/b.txt", "b");
    let config = CopyConfig {
        dry_run: true,
        ..config_for(&server, &machine, &["docs/"], "")
    };

    let list = Request::OpenFolder(HOME.to_owned());
    let has_ctrl_c = outcome == RunOutcome::Interrupted;
    let is_time = |requests: &[Request]| has_ctrl_c && requests.contains(&list);
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, outcome);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert!(!seen.all_ok);
    assert!(files_on(&server).is_empty());
}

#[tokio::test]
async fn ctrl_c_after_a_skipped_file_counts_every_file_once() {
    let setup = Setup::default().and_fault_at(Operation::Write, C, Fault::Silence);
    let (server, machine) = start(setup).await;
    fs::write(server.local_path("b.txt"), "old").unwrap();
    let config = CopyConfig {
        compare: CompareMode::Missing,
        ..three_files(&server, &machine)
    };

    let seen = interrupt(&server, &machine, &config, opens(C)).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 0 files (0 bytes), skipped 1, failed 1, not reached 1."
    );
    assert_eq!(incomplete(&seen, C), 1, "{:?}", seen.errors);
}

#[tokio::test]
async fn ctrl_c_during_the_creation_of_a_folder_leaves_every_file_out() {
    let setup = Setup::with_fault(Operation::MakeFolder, Fault::Silence);
    let (server, machine) = start(setup).await;
    machine.write_file("docs/b.txt", "b");
    let config = config_for(&server, &machine, &["docs"], "");

    let folder = Request::MakeFolder(format!("{HOME}/docs"));
    let is_time = |requests: &[Request]| requests.contains(&folder);
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 0, not reached 1."
    );
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
}

#[tokio::test]
async fn ctrl_c_while_the_time_is_set_leaves_a_copied_file() {
    let setup = Setup::default().and_fault_at(Operation::SetTimes, C, Fault::Silence);
    let (server, machine) = start(setup).await;
    let config = CopyConfig {
        preserve_timestamp: true,
        ..three_files(&server, &machine)
    };

    let sets_the_time =
        |request: &Request| matches!(request, Request::SetTimes { path, .. } if path == C);
    let is_time = |requests: &[Request]| requests.iter().any(sets_the_time);
    let seen = interrupt(&server, &machine, &config, is_time).await;

    assert_eq!(seen.outcome, RunOutcome::Interrupted);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 2 files (3 bytes), skipped 0, failed 0, not reached 1."
    );
    assert!(seen.errors.is_empty(), "{:?}", seen.errors);
    assert_eq!(fs::read(server.local_path("c.txt")).unwrap(), b"cc");
}

#[tokio::test]
async fn a_connection_that_drops_in_the_middle_counts_every_file_once() {
    let fault = Fault::HangUp("server is going down");
    let setup = Setup::default().and_fault_at(Operation::Write, C, fault);
    let (server, machine) = start(setup).await;
    let config = three_files(&server, &machine);

    let seen = run_and_watch(&config, &machine).await;

    assert_eq!(seen.outcome, RunOutcome::Completed);
    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 1 file (1 bytes), skipped 0, failed 1, not reached 1."
    );
    assert_eq!(seen.errors.len(), 2, "{:?}", seen.errors);
    assert_eq!(incomplete(&seen, C), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[1].contains("the server said: server is going down"),
        "{:?}",
        seen.errors
    );
}

#[rstest]
#[case::home(Operation::RealPath, None, "")]
#[case::look_at_the_destination(Operation::Stat, Some("/home/tester/new"), "new")]
#[case::look_at_the_folder_above(Operation::Stat, Some(HOME), "new")]
#[case::list(Operation::OpenFolder, None, "")]
#[tokio::test]
async fn a_connection_that_drops_before_the_decisions_stops_the_run(
    #[case] operation: Operation,
    #[case] path: Option<&'static str>,
    #[case] destination: &str,
) {
    let mut setup = Setup::default();
    let fault = Fault::HangUp("server is going down");
    setup.faults.insert((operation, path), fault);
    let (server, machine) = start(setup).await;
    machine.write_file("docs/a.txt", "a");

    let seen = copy_all(&server, &machine, &["docs/"], destination).await;

    assert!(!seen.all_ok);
    assert_eq!(seen.stdout, "Stopped early. No file was copied.\n");
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
    assert!(
        seen.errors[0].contains("the connection was lost"),
        "{:?}",
        seen.errors
    );
}

#[tokio::test]
async fn a_connection_that_drops_at_a_new_folder_stops_the_run() {
    let fault = Fault::HangUp("server is going down");
    let (server, machine) = start(Setup::with_fault(Operation::MakeFolder, fault)).await;
    machine.write_file("docs/a.txt", "a");

    let seen = copy_all(&server, &machine, &["docs"], "").await;

    assert!(!seen.all_ok);
    assert_eq!(
        seen.summary(),
        "Stopped early. Copied 0 files (0 bytes), skipped 0, failed 0, not reached 1."
    );
    assert_eq!(seen.errors.len(), 1, "{:?}", seen.errors);
}

/// Before the login, nothing is written yet, and Ctrl+C ends the program like any other.
#[tokio::test]
async fn ctrl_c_is_watched_from_the_end_of_the_login() {
    let (server, machine) = start(Setup::default()).await;
    let source = machine.write_file("a.txt", "hello");
    let mut requests_before = None;

    let config = config(&server, &source, "");
    let result = run(&config, &machine.environment, std::io::sink(), || {
        requests_before = Some(server.requests());
        Arc::default()
    })
    .await;

    assert!(result.all_ok);
    assert_eq!(requests_before, Some(vec![Request::Password]));
}
