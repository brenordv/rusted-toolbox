use super::*;
use crate::publish::run::Counts;
use crate::test_harness::builders::{at, home_config, publish_progress, publish_summary};
use chrono::TimeDelta;
use common_capture_store::paths::DataPaths;
use common_gui_rune::notices::ToastKind;
use mqtt_core::config::{PasswordSource, SensitiveValues};
use mqtt_core::connection::Qos;
use mqtt_core::publisher::PublishEnd;
use rstest::rstest;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn connection() -> ConnectRequest {
    ConnectRequest {
        config: Arc::new(home_config()),
        given: SensitiveValues::default(),
        paths: DataPaths::new(PathBuf::from("data")),
    }
}

/// What a press depends on when nothing refuses it.
fn free() -> PressContext {
    PressContext {
        sheet_open: false,
        window_closed: false,
        profile_loading: false,
        blocked: false,
        target: Ok(connection()),
    }
}

/// A composer that publishes `count` messages to `home/office`.
fn composed(count: &str) -> PublishState {
    let mut s = PublishState::default();
    s.composer.topic.replace_text("home/office");
    s.composer.common.body.replace_text("21.4");
    s.composer.common.count.replace_text(count);
    s
}

/// `composed("3")` after a press: run 1 prepares.
fn preparing() -> PublishState {
    let mut s = composed("3");
    s.press(free());
    assert!(matches!(s.run, PublishRun::Preparing { run: 1, .. }));
    s
}

/// [`preparing`] after a first progress with nothing sent.
fn publishing() -> PublishState {
    let mut s = preparing();
    s.progressed(1, &publish_progress(0, 0), at());
    s
}

fn done(end: PublishEnd) -> PublishState {
    let mut s = publishing();
    s.finished(1, publish_summary(3, 3, end));
    s
}

/// The counts the worker posted, the ones on screen, and the seconds the run shows.
fn counts(s: &PublishState) -> (Counts, Counts, i64) {
    match &s.run {
        PublishRun::Publishing {
            counts,
            shown,
            elapsed_secs,
            ..
        } => (*counts, *shown, *elapsed_secs),
        other => panic!("not publishing: {other:?}"),
    }
}

fn sent(sent: u64, confirmed: u64) -> Counts {
    Counts { sent, confirmed }
}

// A press.

#[rstest]
#[case::idle(composed("3"), 1)]
#[case::completed(done(PublishEnd::Completed), 2)]
#[case::cancelled(done(PublishEnd::Cancelled), 2)]
#[case::failed(done(PublishEnd::Failed("refused".to_owned())), 2)]
fn a_press_starts_the_next_run_with_what_was_composed(
    #[case] mut s: PublishState,
    #[case] expected: u64,
) {
    let out = s.press(free());

    let request = out.start.expect("a run starts");
    assert_eq!(request.run, expected);
    assert_eq!(request.target.config.target.host, "broker.example");
    assert!(format!("{:?}", request.plan).contains("count: 3"));
    assert!(!request.cancel.load(Ordering::Acquire));
    let PublishRun::Preparing { asked, .. } = &s.run else {
        panic!("not preparing: {:?}", s.run);
    };
    assert_eq!(
        (asked.count, asked.topic.as_str(), asked.qos),
        (3, "home/office", Qos::AtLeastOnce)
    );
    assert_eq!(asked.broker.host, "broker.example");
    assert!(out.changed && !s.run.cancel_requested());
}

#[test]
fn a_press_with_issues_shows_them_and_asks_for_the_first_one_once() {
    let mut s = PublishState::default();
    let before = s.shown_issues(None).len();

    let out = s.press(free());

    assert_eq!(before, 0, "an untouched composer shows no issue");
    assert!(out.start.is_none() && out.changed);
    assert_eq!(s.shown_issues(None).len(), 2);
    assert_eq!(s.take_focus(), Some(PublishField::Topic));
    assert_eq!(s.take_focus(), None);
    assert!(matches!(s.run, PublishRun::Idle));
}

#[test]
fn a_run_that_starts_hides_the_issues_until_the_next_refused_press() {
    let mut s = composed("");
    s.press(free());
    let refused = s.shown_issues(None).len();
    s.composer.common.count.replace_text("3");
    s.press(free());

    s.composer.topic.replace_text("");
    let running = s.shown_issues(None).len();
    s.finished(1, publish_summary(3, 3, PublishEnd::Completed));
    let ended = s.shown_issues(None).len();
    s.press(free());

    assert_eq!((refused, running, ended), (1, 0, 0));
    assert_eq!(s.shown_issues(None).len(), 1);
}

#[test]
fn a_press_with_no_broker_names_the_broker() {
    let mut s = composed("1");

    let out = s.press(PressContext {
        target: Err(NO_BROKER.to_owned()),
        ..free()
    });

    assert!(out.start.is_none());
    assert_eq!(s.take_focus(), Some(PublishField::Broker));
}

fn sheet_open() -> PressContext {
    PressContext {
        sheet_open: true,
        ..free()
    }
}

fn window_closed() -> PressContext {
    PressContext {
        window_closed: true,
        ..free()
    }
}

fn profile_loading() -> PressContext {
    PressContext {
        profile_loading: true,
        ..free()
    }
}

fn blocked() -> PressContext {
    PressContext {
        blocked: true,
        ..free()
    }
}

#[rstest]
#[case::sheet_open(sheet_open())]
#[case::window_closed(window_closed())]
#[case::profile_loading(profile_loading())]
#[case::password_gone(blocked())]
fn a_press_is_refused_while_something_stands_in_its_way(#[case] cx: PressContext) {
    let mut s = composed("3");

    let out = s.press(cx);

    assert!(out.start.is_none() && !out.changed);
    assert!(!s.show_issues && matches!(s.run, PublishRun::Idle));
}

#[rstest]
#[case::preparing(preparing())]
#[case::publishing(publishing())]
fn a_press_while_a_run_goes_on_is_refused(#[case] mut s: PublishState) {
    let before = format!("{:?}", s.run);

    let out = s.press(free());

    assert!(out.start.is_none() && !out.changed);
    assert_eq!(format!("{:?}", s.run), before);
}

#[test]
fn a_refused_press_still_closes_the_placeholders() {
    let mut s = composed("3");
    s.composer.common.placeholders_open = true;

    let out = s.press(sheet_open());

    assert!(out.changed && !s.composer.common.placeholders_open);
}

// Progress.

#[test]
fn the_first_progress_shows_its_counts_and_a_later_one_waits_for_the_tick() {
    let mut s = preparing();

    let first = s.progressed(1, &publish_progress(1, 0), at());
    let shown_at_once = counts(&s);
    let later = s.progressed(1, &publish_progress(2, 1), at());
    let waiting = counts(&s);
    let ticked = s.run.tick(at() + TimeDelta::seconds(5));
    let shown = counts(&s);
    let quiet = s.run.tick(at() + TimeDelta::seconds(5));

    assert!(first.changed && !later.changed && ticked && !quiet);
    assert_eq!(shown_at_once, (sent(1, 0), sent(1, 0), 0));
    assert_eq!(waiting, (sent(2, 1), sent(1, 0), 0));
    assert_eq!(shown, (sent(2, 1), sent(2, 1), 5));
}

#[test]
fn counts_and_time_never_go_down() {
    let mut s = publishing();
    s.progressed(1, &publish_progress(3, 2), at());
    s.run.tick(at() + TimeDelta::seconds(9));

    s.progressed(1, &publish_progress(1, 1), at());
    s.run.tick(at() + TimeDelta::seconds(4));

    assert_eq!(counts(&s), (sent(3, 2), sent(3, 2), 9));
}

fn stalled(s: &PublishState) -> bool {
    match &s.run {
        PublishRun::Publishing { stalled, .. } => *stalled,
        other => panic!("not publishing: {other:?}"),
    }
}

#[test]
fn a_stall_shows_when_it_starts_and_when_it_ends() {
    let mut s = publishing();
    let waits = PublishProgress {
        stalled: true,
        ..publish_progress(2, 1)
    };

    let began = s.progressed(1, &waits, at());
    let during = (stalled(&s), counts(&s).1);
    let goes_on = s.progressed(1, &waits, at());
    let ended = s.progressed(1, &publish_progress(3, 2), at());

    assert_eq!(during, (true, sent(2, 1)));
    assert!(began.changed && !goes_on.changed && ended.changed);
    assert!(!stalled(&s));
}

#[rstest]
#[case::idle(composed("3"))]
#[case::preparing(preparing())]
#[case::publishing(publishing())]
#[case::done(done(PublishEnd::Completed))]
fn what_another_run_reports_is_dropped(#[case] mut s: PublishState) {
    let before = format!("{:?}", s.run);

    let progress = s.progressed(7, &publish_progress(3, 3), at());
    let finished = s.finished(7, publish_summary(3, 3, PublishEnd::Completed));

    assert!(!progress.changed && !finished.changed && finished.ended.is_none());
    assert_eq!(format!("{:?}", s.run), before);
}

#[test]
fn a_run_that_ended_takes_no_more_progress_and_no_second_end() {
    let mut s = done(PublishEnd::Completed);
    let before = format!("{:?}", s.run);

    let progress = s.progressed(1, &publish_progress(3, 3), at());
    let finished = s.finished(1, publish_summary(0, 0, PublishEnd::Cancelled));

    assert!(!progress.changed && finished.ended.is_none());
    assert_eq!(format!("{:?}", s.run), before);
}

// Cancel.

/// Whether the worker of a request sees the cancel.
fn asked_to_stop(s: &PublishState) -> bool {
    match &s.run {
        PublishRun::Preparing { cancel, .. } | PublishRun::Publishing { cancel, .. } => {
            cancel.load(Ordering::Acquire)
        }
        PublishRun::Idle | PublishRun::Done { .. } => false,
    }
}

#[rstest]
#[case::preparing(preparing())]
#[case::publishing(publishing())]
fn a_cancel_reaches_the_worker_once_and_the_run_waits_for_its_end(#[case] mut s: PublishState) {
    let before = asked_to_stop(&s);

    let first = s.cancel_pressed();
    let second = s.cancel_pressed();

    assert!(!before && asked_to_stop(&s) && s.run.cancel_requested());
    assert!(first.changed && !second.changed);
    assert!(s.run.is_running());
}

#[test]
fn a_cancel_while_preparing_lasts_into_publishing() {
    let mut s = preparing();
    s.cancel_pressed();

    s.progressed(1, &publish_progress(1, 0), at());

    assert!(matches!(s.run, PublishRun::Publishing { .. }));
    assert!(s.run.cancel_requested() && asked_to_stop(&s));
}

#[rstest]
#[case::idle(composed("3"))]
#[case::done(done(PublishEnd::Completed))]
fn a_cancel_with_nothing_running_changes_nothing(#[case] mut s: PublishState) {
    let out = s.cancel_pressed();

    assert!(!out.changed && !s.run.cancel_requested());
}

// The end.

#[rstest]
#[case::preparing(preparing())]
#[case::publishing(publishing())]
fn an_end_keeps_what_was_asked_and_the_summary(#[case] mut s: PublishState) {
    let out = s.finished(1, publish_summary(2, 1, PublishEnd::Cancelled));

    let PublishRun::Done {
        run,
        asked,
        summary,
    } = &s.run
    else {
        panic!("not done: {:?}", s.run);
    };
    assert_eq!((*run, asked.count, summary.sent), (1, 3, 2));
    assert_eq!(summary.end, PublishEnd::Cancelled);
    assert!(out.changed && !s.run.is_running());
}

#[rstest]
#[case::completed(
    PublishEnd::Completed,
    false,
    Some((ToastKind::Info, "Published 3 messages to home/office"))
)]
#[case::cancelled(PublishEnd::Cancelled, false, None)]
#[case::failed(
    PublishEnd::Failed("the broker\nclosed".to_owned()),
    true,
    Some((ToastKind::Danger, "The publish failed: the broker closed"))
)]
fn an_end_says_what_another_section_toasts(
    #[case] end: PublishEnd,
    #[case] failed: bool,
    #[case] toast: Option<(ToastKind, &str)>,
) {
    let mut s = publishing();

    let ended = s
        .finished(1, publish_summary(3, 3, end))
        .ended
        .expect("the run ended");

    assert_eq!(ended.failed, failed);
    assert_eq!(
        ended.toast,
        toast.map(|(kind, text)| (kind, text.to_owned()))
    );
}

#[test]
fn a_toast_cuts_a_long_topic_in_the_middle() {
    let mut s = composed("1");
    let topic = format!("start/{}/end", "x".repeat(200));
    s.composer.topic.replace_text(&topic);
    s.press(free());

    let ended = s
        .finished(1, publish_summary(1, 1, PublishEnd::Completed))
        .ended
        .expect("the run ended");

    let (_, text) = ended.toast.expect("a completed run has a toast");
    let shown = text
        .strip_prefix("Published 1 message to ")
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(shown.chars().count(), 60);
    assert!(shown.starts_with("start/") && shown.ends_with("/end"));
}

// What the log and a panic message can hold.

#[test]
fn debug_of_a_request_and_of_every_input_shows_no_content() {
    let mut s = composed("1");
    s.composer.topic.replace_text("marker/topic");
    s.composer.common.body.replace_text("marker-body");
    let mut config = home_config();
    config.target.host = "marker.example".to_owned();
    config.target.auth.username = Some("marker-user".to_owned());
    let request = s
        .press(PressContext {
            target: Ok(ConnectRequest {
                config: Arc::new(config),
                given: SensitiveValues {
                    password: Some(("marker-password".to_owned().into(), PasswordSource::Typed)),
                },
                paths: DataPaths::new(PathBuf::from("data")),
            }),
            ..free()
        })
        .start
        .expect("a run starts");
    let running = format!("{s:?}");
    let failed = PublishEnd::Failed("could not render marker-body".to_owned());

    let shown = [
        format!("{request:?}"),
        running,
        format!(
            "{:?}",
            PublishInput::Finished {
                run: 1,
                summary: publish_summary(0, 0, failed),
            }
        ),
        format!(
            "{:?}",
            PublishInput::Progress {
                run: 1,
                progress: publish_progress(1, 1),
                at: at(),
            }
        ),
    ];

    for text in &shown {
        assert!(!text.contains("marker"), "{text}");
    }
}

#[rstest]
#[case::missing(Destination::Missing, false)]
#[case::sign_in_issue(
    Destination::SignInIssue { target: home_config().target, issue: "why".to_owned() },
    false
)]
#[case::form(Destination::Form(home_config().target), false)]
#[case::session(
    Destination::Session { config: Arc::new(home_config()), password_gone: false },
    false
)]
#[case::password_gone(
    Destination::Session { config: Arc::new(home_config()), password_gone: true },
    true
)]
fn only_a_session_whose_password_is_gone_blocks(
    #[case] destination: Destination,
    #[case] blocked: bool,
) {
    assert_eq!(destination.is_blocked(), blocked);
}
