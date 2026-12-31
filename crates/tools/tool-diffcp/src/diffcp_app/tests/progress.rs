//! The progress bar of a run.

use super::*;
use crate::models::RemoteFile;
use crate::test_support::{Screen, Session};
use std::io;

/// Copies [`three_files`], which have 6 bytes, and returns the bytes of the bar at the end. Calls `change`
/// with the path of `c.txt` when the tool knows its size and has not opened it yet.
async fn bar_after(setup: Setup, workers: usize, change: fn(&Path)) -> (u64, Option<u64>) {
    let session = Session::start(setup).await;
    let config = CopyConfig {
        workers,
        ..three_files(&session.server, &session.machine)
    };
    let tree = scan(&config.sources, config.recursive).unwrap();
    change(&session.machine.path("c.txt"));
    let mut report = Report::new(io::sink(), false, false);

    session
        .tree_copy(&config, &mut report, &mut Workers::default())
        .run(tree, Existing::new())
        .await
        .unwrap();
    report.progress().bytes()
}

#[rstest]
#[case::copied(|_: &Path| {})]
#[case::missing(|path: &Path| fs::remove_file(path).unwrap())]
#[case::shorter(|path: &Path| fs::write(path, "c").unwrap())]
#[case::longer(|path: &Path| fs::write(path, "a long text").unwrap())]
#[tokio::test]
async fn the_bar_has_the_bytes_to_copy_and_ends_full(
    #[case] change: fn(&Path),
    #[values(1, 3)] workers: usize,
) {
    let bar = bar_after(Setup::default(), workers, change).await;

    assert_eq!(bar, (6, Some(6)));
}

#[tokio::test]
async fn a_refused_file_leaves_no_gap_in_the_bar() {
    let fault = Fault::Refuse("Failure");
    let setup = Setup::default().and_fault_at(Operation::Open, C, fault);

    assert_eq!(bar_after(setup, 1, |_| {}).await, (6, Some(6)));
}

/// `b.txt` is skipped, and the folder `docs` fails.
#[tokio::test]
async fn the_bar_leaves_out_the_files_that_are_not_copied() {
    let fault = Fault::Refuse("Failure");
    let session = Session::start(Setup::with_fault(Operation::MakeFolder, fault)).await;
    session.machine.write_file("docs/large.txt", "a long text");
    let mut config = CopyConfig {
        compare: CompareMode::Missing,
        ..three_files(&session.server, &session.machine)
    };
    config.sources.push(session.machine.path("docs"));
    let tree = scan(&config.sources, config.recursive).unwrap();
    let found = RemoteFile {
        size: None,
        modified: None,
        mode: None,
    };
    let existing = Existing::from([("b.txt".to_owned(), Ok(RemoteEntry::File(found)))]);
    let mut report = Report::new(io::sink(), false, false);

    session
        .tree_copy(&config, &mut report, &mut Workers::default())
        .run(tree, existing)
        .await
        .unwrap();

    assert_eq!(report.progress().bytes(), (5, Some(5)));
}

/// An output on the same terminal as the progress bar. The bar must be away when a line arrives.
struct SameTerminal(Screen);

impl Write for SameTerminal {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        assert_eq!(self.0.text(), "", "{}", String::from_utf8_lossy(text));
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copies [`three_files`] with the settings that `change` leaves, and draws the bar on the screen that it
/// returns. Fails when a line is printed next to the bar, or when the run leaves the bar there.
async fn run_on_a_screen(
    setup: Setup,
    change: fn(&mut CopyConfig),
    ctrl_c: bool,
) -> (RunResult, Screen) {
    let (server, machine) = start(setup).await;
    let mut config = three_files(&server, &machine);
    change(&mut config);
    let screen = Screen::default();
    let mut report = Report::new(SameTerminal(screen.clone()), true, false);
    report.progress().draw_on(&screen);

    let watch = || Arc::new(AtomicBool::new(ctrl_c));
    let result = run_with_report(&config, &machine.environment, &mut report, watch).await;

    assert_eq!(screen.text(), "", "the bar is still there");
    (result, screen)
}

#[rstest]
#[case::complete(Setup::default(), false, "3 of 3 files")]
#[case::refused_file(
    Setup::default().and_fault_at(Operation::Open, C, Fault::Refuse("Failure")),
    false,
    "3 of 3 files"
)]
#[case::ctrl_c(Setup::default(), true, "Starting SFTP")]
#[case::lost_connection(
    Setup::default().and_fault_at(Operation::Write, C, Fault::HangUp("server is going down")),
    false,
    "1 of 3 files"
)]
#[tokio::test]
async fn the_bar_is_away_for_each_line_and_after_the_end(
    #[case] setup: Setup,
    #[case] ctrl_c: bool,
    #[case] last_text: &str,
) {
    let (_, screen) = run_on_a_screen(setup, |_| {}, ctrl_c).await;

    assert!(screen.has_shown(last_text), "{screen:?}");
}

#[tokio::test]
async fn the_bar_is_away_for_a_warning_about_the_check() {
    let fault = Fault::Refuse("Permission denied");
    let setup = Setup::default().and_fault_at(Operation::HashFile, C, fault);

    let (result, screen) = run_on_a_screen(setup, |config| config.verify = true, false).await;

    assert!(!result.all_ok);
    assert!(screen.has_shown("Checking the copies"), "{screen:?}");
    // For the lines of the three copies, the warning, the error, and at the end.
    assert_eq!(screen.times_cleared(), 6);
}

#[tokio::test]
async fn the_option_moves_the_bar_to_stderr() {
    let show = |config: &mut CopyConfig| config.progress = true;

    let (result, screen) = run_on_a_screen(Setup::default(), show, false).await;

    assert!(result.all_ok);
    assert!(!screen.has_shown(""), "{screen:?}");
}
