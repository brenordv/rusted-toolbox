use super::*;
use chrono::TimeZone;
use common_cli::test_log::LogCapture;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    MessageExport,
    BulkExport,
    Save,
}

impl QuitJob for Job {
    fn doing(self) -> &'static str {
        match self {
            Self::MessageExport => "exporting a message from Read",
            Self::BulkExport => "writing the export",
            Self::Save => "saving the config",
        }
    }

    fn at_risk(self) -> &'static str {
        match self {
            Self::MessageExport | Self::BulkExport => "the file may be incomplete",
            Self::Save => "the save may be incomplete",
        }
    }
}

const BOTH: [Job; 2] = [Job::BulkExport, Job::Save];
const JUST_PAST: TimeDelta = TimeDelta::milliseconds(30_001);

fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
}

/// A watch whose window reopened for [`BOTH`].
fn reopened() -> QuitWatch<Job> {
    let mut quit = QuitWatch::default();
    quit.close(at());
    let reopen = quit.reopen_when_overdue(at() + JUST_PAST, BOTH.to_vec());
    assert_eq!(reopen, QuitReopen::Reopen(BOTH.to_vec()));
    quit
}

#[test]
fn an_open_window_never_quits_nor_reopens() {
    let mut quit = QuitWatch::<Job>::default();

    assert!(!quit.window_closed());
    assert_eq!(quit.waited(), None);
    assert!(!quit.quit_due(&[]));
    assert_eq!(
        quit.reopen_when_overdue(at() + JUST_PAST, BOTH.to_vec()),
        QuitReopen::NotDue
    );
}

#[test]
fn a_close_with_nothing_running_quits_once() {
    let mut quit = QuitWatch::<Job>::default();
    quit.close(at());

    assert!(quit.window_closed());
    assert!(quit.quit_due(&[]));
    assert!(!quit.quit_due(&[]), "the quit is asked for once");
}

#[test]
fn a_close_with_a_job_running_waits_for_it_and_then_quits() {
    let mut quit = QuitWatch::default();
    quit.close(at());

    assert!(!quit.quit_due(&[Job::Save]));
    assert!(quit.quit_due(&[]));
}

#[test]
fn a_wait_of_exactly_the_bound_does_not_reopen_and_a_longer_one_does() {
    let mut quit = QuitWatch::default();
    quit.close(at());

    let at_bound = quit.reopen_when_overdue(at() + STILL_FINISHING_AFTER, BOTH.to_vec());
    let still_closed = quit.window_closed();
    let past = quit.reopen_when_overdue(at() + JUST_PAST, BOTH.to_vec());

    assert_eq!(at_bound, QuitReopen::NotDue);
    assert!(still_closed);
    assert_eq!(past, QuitReopen::Reopen(BOTH.to_vec()));
    assert!(!quit.window_closed());
    assert_eq!(quit.waited(), Some(&BOTH[..]));
}

#[test]
fn an_overdue_close_with_nothing_running_does_not_reopen() {
    let mut quit = QuitWatch::<Job>::default();
    quit.close(at());

    let reopen = quit.reopen_when_overdue(at() + JUST_PAST, Vec::new());

    assert_eq!(reopen, QuitReopen::NotDue);
    assert!(quit.window_closed());
}

#[test]
fn a_reopen_for_the_apps_own_reason_waits_for_no_job() {
    let mut quit = QuitWatch::<Job>::default();
    quit.close(at());

    let opens = quit.reopened();

    assert!(opens && !quit.window_closed());
    assert_eq!(quit.waited(), None);
    assert!(!quit.quit_due(&[]));
}

#[test]
fn a_second_close_after_a_reopen_waits_from_zero() {
    let mut quit = reopened();
    let again = at() + TimeDelta::seconds(60);
    quit.close(again);

    let waited = quit.waited().map(<[Job]>::to_vec);
    let early = quit.reopen_when_overdue(again + STILL_FINISHING_AFTER, BOTH.to_vec());
    let late = quit.reopen_when_overdue(again + JUST_PAST, BOTH.to_vec());

    assert_eq!(waited, None);
    assert_eq!(early, QuitReopen::NotDue);
    assert_eq!(late, QuitReopen::Reopen(BOTH.to_vec()));
}

#[test]
fn force_quit_is_refused_unless_the_window_reopened_for_jobs() {
    let mut open = QuitWatch::default();
    let mut closed = QuitWatch::default();
    closed.close(at());

    assert!(!open.force_quit(&[Job::Save]));
    assert!(!closed.force_quit(&[Job::Save]));
    assert!(
        closed.quit_due(&[]),
        "a refused Force quit leaves the quit to the rule"
    );
}

#[test]
fn an_accepted_force_quit_leaves_nothing_for_the_quit_rule() {
    let mut quit = reopened();

    let accepted = quit.force_quit(&BOTH);
    quit.close(at() + TimeDelta::seconds(60));

    assert!(accepted);
    assert!(!quit.quit_due(&[]), "the app would quit twice");
}

#[test]
fn once_the_quit_was_asked_for_no_window_opens() {
    let mut quit = reopened();
    quit.force_quit(&BOTH);
    let again = at() + TimeDelta::seconds(60);
    quit.close(again);

    let for_a_failure = quit.reopened();
    let overdue = quit.reopen_when_overdue(again + JUST_PAST, BOTH.to_vec());

    assert!(!for_a_failure);
    assert_eq!(overdue, QuitReopen::NotDue);
    assert!(quit.window_closed());
    assert_eq!(quit.waited(), None);
}

#[test]
fn a_force_quit_after_the_quit_was_asked_for_is_refused_and_noted() {
    let mut quit = reopened();
    quit.force_quit(&BOTH);
    let logs = LogCapture::start();

    let again = quit.force_quit(&BOTH);

    assert!(!again, "the app would quit twice");
    assert_eq!(
        logs.at("DEBUG", "Force quit ignored: the app is already quitting")
            .len(),
        1
    );
    assert!(
        logs.at("WARN", "force quit: stopped waiting for running work")
            .is_empty()
    );
}

#[test]
fn a_waited_job_that_ends_leaves_the_others_and_the_last_ends_the_notice() {
    let mut quit = reopened();

    let unchanged = quit.settle_waited(&BOTH);
    let one_ended = quit.settle_waited(&[Job::Save]);
    let left = quit.waited().map(<[Job]>::to_vec);
    let last_ended = quit.settle_waited(&[]);

    assert!(!unchanged);
    assert!(one_ended);
    assert_eq!(left, Some(vec![Job::Save]));
    assert!(last_ended);
    assert_eq!(quit.waited(), None);
    assert!(!quit.settle_waited(&[]), "nothing is waited for any more");
    assert!(!quit.force_quit(&[]), "Force quit went with the notice");
}

#[test]
fn a_job_that_starts_after_the_reopen_is_not_waited_for() {
    let mut quit = reopened();

    let changed = quit.settle_waited(&[Job::Save, Job::MessageExport]);

    assert!(changed);
    assert_eq!(quit.waited(), Some(&[Job::Save][..]));
}

#[test]
fn the_notice_shows_only_while_a_waited_job_runs() {
    let quit = reopened();

    assert!(quit.still_finishing_shows(&[Job::Save]));
    assert!(!quit.still_finishing_shows(&[Job::MessageExport]));
    assert!(!quit.still_finishing_shows(&[]));
    assert!(!QuitWatch::default().still_finishing_shows(&BOTH));
}

#[test]
fn the_reopen_is_logged_once_with_the_jobs_it_waited_for() {
    let logs = LogCapture::start();

    reopened();

    let lines = logs.at("INFO", "still finishing; reopening the window");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("still_running=[BulkExport, Save]"),
        "{lines:?}"
    );
}

#[test]
fn an_accepted_force_quit_is_warned_with_what_still_runs() {
    let mut quit = reopened();
    let logs = LogCapture::start();

    quit.force_quit(&[Job::Save]);

    let lines = logs.at("WARN", "force quit: stopped waiting for running work");
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("still_running=[Save]"), "{lines:?}");
}

#[test]
fn a_refused_force_quit_is_noted() {
    let logs = LogCapture::start();

    QuitWatch::<Job>::default().force_quit(&[]);

    assert_eq!(
        logs.at("DEBUG", "Force quit ignored: nothing is still finishing")
            .len(),
        1
    );
}

#[test]
fn the_end_of_the_last_waited_job_is_noted_once() {
    let mut quit = reopened();
    let logs = LogCapture::start();

    quit.settle_waited(&[Job::Save]);
    quit.settle_waited(&[]);
    quit.settle_waited(&[]);

    assert_eq!(
        logs.at("DEBUG", "every job the window reopened for ended")
            .len(),
        1
    );
}

#[test]
fn the_quit_is_logged_once() {
    let mut quit = QuitWatch::<Job>::default();
    quit.close(at());
    let logs = LogCapture::start();

    quit.quit_due(&[]);
    quit.quit_due(&[]);

    assert_eq!(
        logs.at("INFO", "window closed and nothing runs; quitting")
            .len(),
        1
    );
}

#[test]
fn the_notice_for_one_job_names_it_and_what_force_quit_costs() {
    assert_eq!(
        still_finishing_text("capture-gui", &[Job::BulkExport]),
        "Still writing the export. Force quit ends capture-gui now and everything it is running; \
         the file may be incomplete."
    );
}

#[test]
fn the_notice_for_several_jobs_names_each_job_and_each_cost_once() {
    assert_eq!(
        still_finishing_text(
            "capture-gui",
            &[Job::MessageExport, Job::BulkExport, Job::Save]
        ),
        "Still exporting a message from Read and writing the export and saving the config. \
         Force quit ends capture-gui now and everything it is running; the file may be \
         incomplete; the save may be incomplete."
    );
}
