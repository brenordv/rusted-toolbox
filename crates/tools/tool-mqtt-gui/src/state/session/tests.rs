use super::*;
use crate::state::{Input, Job, SheetPurpose};
use crate::test_harness::builders::{
    answered, at, broker_lost, broker_up, connect, delivery, done, home_open, message, prepare,
    state, stopped, summary, with_profiles,
};
use chrono::TimeDelta;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_capture::session_log::SESSION_LOG_CAP;
use common_gui_rune::notices::ToastKind;
use rstest::rstest;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A state with a session, the session's id, and the commands the app sends it.
struct Live {
    s: AppState,
    id: u64,
    commands: mpsc::Receiver<SessionCommand>,
}

impl Live {
    /// Started; the broker has not answered.
    fn connecting() -> Self {
        Self::over(state())
    }

    fn over(mut s: AppState) -> Self {
        let (id, commands) = connect(&mut s, &runtime());
        Self { s, id, commands }
    }

    /// Accepted by the broker, which has not answered the topic filters.
    fn connected() -> Self {
        let mut live = Self::connecting();
        live.events(vec![broker_up(false, 0)]);
        live
    }

    /// Asked to stop.
    fn stopping() -> Self {
        let mut live = Self::connected();
        live.s.apply(Input::DisconnectPressed);
        live
    }

    fn events(&mut self, events: Vec<SessionEvent>) -> Outcome {
        self.s.apply(delivery(self.id, events))
    }
}

/// A state whose connect to `localhost` failed.
fn failed() -> AppState {
    let mut s = state();
    let attempt = prepare(&mut s);
    s.apply(Input::SessionReady {
        attempt,
        result: Err("no archive".to_owned()),
    });
    s
}

fn session(id: u64) -> EngineSession {
    detached_session(id, runtime().handle()).0
}

fn lines(s: &AppState) -> Vec<&str> {
    s.session_log
        .lines()
        .map(|line| line.text.as_str())
        .collect()
}

fn kinds(s: &AppState) -> Vec<LogKind> {
    s.session_log.lines().map(|line| line.kind).collect()
}

fn failure(s: &AppState) -> &Failure {
    match &s.connection {
        ConnectionState::Failed(failure) => failure,
        other => panic!("not failed: {other:?}"),
    }
}

fn retry_error(s: &AppState) -> Option<&str> {
    match &s.connection {
        ConnectionState::Connecting { retry_error, .. } => retry_error.as_deref(),
        other => panic!("not connecting: {other:?}"),
    }
}

/// The subscription and the loss a connected state shows.
fn link(s: &AppState) -> (Subscription, Option<&str>) {
    match &s.connection {
        ConnectionState::Connected {
            subscription,
            reconnecting,
            ..
        } => (*subscription, reconnecting.as_deref()),
        other => panic!("not connected: {other:?}"),
    }
}

fn toasts(s: &AppState) -> Vec<(ToastKind, String)> {
    s.notices()
        .toasts()
        .entries()
        .iter()
        .map(|entry| (entry.options.kind, entry.options.text.clone()))
        .collect()
}

// Connect and Disconnect.

#[rstest]
#[case::disconnected(state(), 0)]
#[case::failed(failed(), 1)]
fn connect_with_a_complete_form_prepares_the_next_attempt_and_closes_the_sheet(
    #[case] mut s: AppState,
    #[case] expected: u64,
) {
    s.apply(Input::OpenSheet(SheetPurpose::Connect));

    let out = s.apply(Input::ConnectPressed);

    let [Effect::PrepareSession { attempt, request }] = out.effects.as_slice() else {
        panic!("expected PrepareSession, got {:?}", out.effects);
    };
    assert_eq!(*attempt, expected);
    assert_eq!(request.config.target.host, "localhost");
    assert!(s.sheet.is_none());
    assert!(lines(&s).is_empty());
    assert!(matches!(
        &s.connection,
        ConnectionState::Connecting { attempt, session: None, retry_error: None, .. }
            if *attempt == expected
    ));
}

fn preparing() -> AppState {
    let mut s = state();
    prepare(&mut s);
    s
}

#[rstest]
#[case::preparing(preparing())]
#[case::connecting(Live::connecting().s)]
#[case::connected(Live::connected().s)]
#[case::stopping(Live::stopping().s)]
fn connect_while_a_session_is_active_changes_nothing(#[case] mut s: AppState) {
    let before = format!("{:?}", s.connection);

    let out = s.apply(Input::ConnectPressed);

    assert!(out.effects.is_empty(), "{:?}", out.effects);
    assert!(!out.changed);
    assert_eq!(format!("{:?}", s.connection), before);
}

#[test]
fn connect_with_a_blank_host_shows_the_issues_and_emits_nothing() {
    let mut s = state();
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.form.host.replace_text("");

    let out = s.apply(Input::ConnectPressed);

    assert!(out.effects.is_empty());
    assert!(out.changed && s.show_issues && s.sheet.is_some());
    assert!(matches!(s.connection, ConnectionState::Disconnected));
}

#[test]
fn a_prepared_session_connects_and_forgets_the_typed_password() {
    let mut s = state();
    s.form.username.replace_text("reader");
    s.form.password_edit_mut().replace_text("marker-7");
    let attempt = prepare(&mut s);

    s.apply(Input::SessionReady {
        attempt,
        result: Ok(session(attempt)),
    });

    assert_eq!(s.connection.session().map(EngineSession::id), Some(0));
    assert!(!s.form.password_is_typed());
}

/// `s` after a session took the password typed for its user name and ended.
fn after_a_session_with_a_typed_password(mut s: AppState) -> AppState {
    s.form.username.replace_text("reader");
    s.form.password_edit_mut().replace_text("marker-7");
    let mut live = Live::over(s);
    live.s.apply(stopped(live.id));
    live.s
}

#[test]
fn a_second_connect_asks_for_the_password_the_first_one_used() {
    let mut s = after_a_session_with_a_typed_password(state());

    let out = s.apply(Input::ConnectPressed);

    assert!(out.effects.is_empty(), "{:?}", out.effects);
    assert!(s.show_issues && s.form.issues().password.is_some());
}

#[test]
fn save_profile_after_a_session_asks_for_the_password_instead_of_removing_the_stored_one() {
    let mut s = after_a_session_with_a_typed_password(home_open());

    let out = s.apply(Input::SavePressed);

    assert!(out.effects.is_empty(), "{:?}", out.effects);
    assert!(s.show_issues && !s.save_status.is_saving());
}

#[test]
fn save_as_profile_after_a_session_makes_no_profile_without_the_password() {
    let mut s = after_a_session_with_a_typed_password(with_profiles(state()));
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.apply(Input::NewProfileOpened);
    s.new_profile_row_mut().name_mut().replace_text("second");

    let out = s.apply(Input::CreateProfilePressed);

    assert!(out.effects.is_empty(), "{:?}", out.effects);
    assert!(s.show_issues && s.save_status.creating().is_none());
}

#[test]
fn a_save_that_answers_after_the_session_started_keeps_the_password_stored() {
    let mut s = home_open();
    s.form.password_edit_mut().replace_text("marker-7");
    s.apply(Input::SavePressed);
    let mut live = Live::over(s);

    live.s.apply(Input::ConfigSaved(Ok(())));
    live.s.apply(stopped(live.id));
    let out = live.s.apply(Input::SavePressed);

    assert!(live.s.form.password_is_stored());
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::SaveConfig(request)] if request.config.target.auth.stored.is_some()
    ));
}

#[test]
fn a_failed_prepare_fails_the_start_and_says_so_in_the_session_log() {
    let s = failed();

    assert_eq!(
        failure(&s),
        &Failure {
            stage: FailureStage::Starting,
            text: "no archive".to_owned()
        }
    );
    assert_eq!(lines(&s), ["no archive"]);
    assert_eq!(kinds(&s), [LogKind::Error]);
    assert!(toasts(&s).is_empty(), "the content shows it in place");
}

#[test]
fn an_abandoned_attempts_session_is_stopped_and_leaves_the_new_attempt_and_the_form_alone() {
    let mut s = state();
    let first = prepare(&mut s);
    s.apply(Input::DisconnectPressed);
    let second = prepare(&mut s);
    s.form.username.replace_text("reader");
    s.form.password_edit_mut().replace_text("marker-7");

    let out = s.apply(Input::SessionReady {
        attempt: first,
        result: Ok(session(first)),
    });

    assert_eq!((first, second), (0, 1));
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::StopOrphan(orphan)] if orphan.id() == first
    ));
    assert!(s.form.password_is_typed());
    assert!(s.abandoned_attempts().is_empty());
    assert!(matches!(
        &s.connection,
        ConnectionState::Connecting {
            attempt: 1,
            session: None,
            ..
        }
    ));
}

#[test]
fn an_abandoned_attempt_that_fails_is_forgotten_and_shows_nothing() {
    let mut s = state();
    let attempt = prepare(&mut s);
    s.apply(Input::DisconnectPressed);

    let out = s.apply(Input::SessionReady {
        attempt,
        result: Err("late".to_owned()),
    });

    assert!(out.effects.is_empty());
    assert!(s.abandoned_attempts().is_empty());
    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert!(lines(&s).is_empty());
}

#[test]
fn an_answer_for_an_attempt_nobody_recorded_changes_nothing_but_stops_its_session() {
    let mut s = state();

    let failed = s.apply(Input::SessionReady {
        attempt: 9,
        result: Err("late".to_owned()),
    });
    let ready = s.apply(Input::SessionReady {
        attempt: 9,
        result: Ok(session(9)),
    });

    assert!(!failed.changed && failed.effects.is_empty());
    assert!(!ready.changed);
    assert!(matches!(ready.effects.as_slice(), [Effect::StopOrphan(_)]));
}

#[test]
fn disconnect_while_preparing_abandons_the_attempt_and_holds_the_data_folder_until_it_answers() {
    let mut s = state();
    let attempt = prepare(&mut s);

    let out = s.apply(Input::DisconnectPressed);
    let held = s.data_folder_lock();
    let late = s.apply(Input::SessionReady {
        attempt,
        result: Ok(session(attempt)),
    });

    assert!(out.effects.is_empty());
    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert_eq!(
        held,
        Some("The data folder can change once the cancelled connection stops.")
    );
    assert!(matches!(late.effects.as_slice(), [Effect::StopOrphan(_)]));
    assert_eq!(s.data_folder_lock(), None);
}

#[rstest]
#[case::connecting(Live::connecting())]
#[case::connected(Live::connected())]
fn disconnect_stops_a_started_session_and_waits_for_its_end(#[case] mut live: Live) {
    let out = live.s.apply(Input::DisconnectPressed);

    assert!(matches!(out.effects.as_slice(), [Effect::StopSession]));
    assert!(matches!(
        &live.s.connection,
        ConnectionState::Stopping { session, .. } if session.id() == live.id
    ));
    assert!(live.commands.try_recv().is_err(), "the effect stops it");
}

#[rstest]
#[case::disconnected(state())]
#[case::failed(failed())]
#[case::stopping(Live::stopping().s)]
fn disconnect_with_nothing_to_stop_is_refused(#[case] mut s: AppState) {
    let before = format!("{:?}", s.connection);

    let out = s.apply(Input::DisconnectPressed);

    assert!(out.effects.is_empty() && !out.changed);
    assert_eq!(format!("{:?}", s.connection), before);
}

// What a session reports.

#[rstest]
#[case::at_once(false, 0)]
#[case::after_two_failed_attempts(false, 2)]
#[case::said_to_be_a_reconnect(true, 1)]
fn the_first_accepted_connect_waits_for_the_filters_whatever_it_reports(
    #[case] reconnect: bool,
    #[case] attempts: u32,
) {
    let mut live = Live::connecting();

    let out = live.events(vec![broker_up(reconnect, attempts)]);

    assert_eq!(
        link(&live.s),
        (Subscription::Pending { requested: 1 }, None)
    );
    assert_eq!(lines(&live.s), ["Connected to localhost:1883"]);
    assert_eq!(live.s.session_log.lines().next().unwrap().at, at());
    assert_eq!(out.motion, Motion::Animated);
}

#[test]
fn a_connect_that_fails_before_the_first_answer_is_retried_and_logged_once_per_error() {
    let mut live = Live::connecting();

    live.events(vec![broker_lost("connection refused")]);
    let first = retry_error(&live.s).map(str::to_owned);
    let repeated = live.events(vec![broker_lost("connection refused")]);
    live.events(vec![broker_lost("timed out")]);

    assert_eq!(first.as_deref(), Some("connection refused"));
    assert!(!repeated.changed);
    assert_eq!(retry_error(&live.s), Some("timed out"));
    assert_eq!(
        lines(&live.s),
        [
            "Could not connect to localhost:1883: connection refused; retrying in 1s",
            "Could not connect to localhost:1883: timed out; retrying in 1s",
        ]
    );
    assert_eq!(kinds(&live.s), [LogKind::Error, LogKind::Error]);
}

#[test]
fn the_brokers_answer_to_the_filters_shows_what_it_granted_and_refused() {
    let mut live = Live::connected();

    let out = live.events(vec![answered(1, 1)]);

    assert!(out.changed);
    assert_eq!(
        link(&live.s).0,
        Subscription::Answered {
            granted: 1,
            refused: 1
        }
    );
}

#[rstest]
#[case::three(3, "Reconnected after 3 attempts")]
#[case::one(1, "Reconnected after 1 attempt")]
fn a_loss_and_a_reconnect_toggle_reconnecting_and_ask_for_the_filters_again(
    #[case] attempts: u32,
    #[case] line: &str,
) {
    let mut live = Live::connected();
    live.events(vec![answered(1, 0)]);

    live.events(vec![broker_lost("reset by peer")]);
    let lost = link(&live.s).1.map(str::to_owned);
    live.events(vec![broker_lost("reset by peer")]);
    live.events(vec![broker_up(true, attempts)]);

    assert_eq!(lost.as_deref(), Some("reset by peer"));
    assert_eq!(
        link(&live.s),
        (Subscription::Pending { requested: 1 }, None)
    );
    assert_eq!(
        lines(&live.s),
        [
            "Connected to localhost:1883",
            "Subscribed to granted/0 (QoS 0)",
            "Connection lost: reset by peer; retrying in 1s",
            line
        ]
    );
}

#[test]
fn another_error_while_reconnecting_writes_another_line() {
    let mut live = Live::connected();

    live.events(vec![broker_lost("reset by peer"), broker_lost("timed out")]);

    assert_eq!(link(&live.s).1, Some("timed out"));
    assert_eq!(
        lines(&live.s)[1..],
        [
            "Connection lost: reset by peer; retrying in 1s",
            "Connection lost: timed out; retrying in 1s"
        ]
    );
}

#[test]
fn a_reconnect_with_no_loss_seen_before_it_stays_connected_and_is_logged() {
    let mut live = Live::connected();

    live.events(vec![broker_up(true, 1)]);

    assert_eq!(link(&live.s).1, None);
    assert_eq!(lines(&live.s)[1], "Reconnected after 1 attempt");
}

#[test]
fn the_pill_counts_losses_and_failures_but_no_step_that_went_as_it_should() {
    let mut live = Live::connected();
    let connected = live.s.session_log.unseen();

    live.events(vec![broker_lost("reset by peer")]);
    let lost = live.s.session_log.unseen();
    live.events(vec![broker_up(true, 1)]);
    let back = live.s.session_log.unseen();
    live.s.apply(done(
        live.id,
        SessionEnd::Failed("the archive is full".to_owned()),
        2,
    ));

    assert_eq!((connected, lost, back), (0, 1, 1));
    assert_eq!(live.s.session_log.unseen(), 2);
}

#[test]
fn a_session_that_ran_and_stopped_cleanly_leaves_the_pill_without_a_count() {
    let mut live = Live::stopping();

    live.s.apply(stopped(live.id));

    assert_eq!(lines(&live.s), ["Connected to localhost:1883", "Stopped"]);
    assert_eq!(live.s.session_log.unseen(), 0);
}

#[test]
fn a_wait_shorter_than_a_second_is_said_as_one() {
    let mut live = Live::connecting();

    live.events(vec![SessionEvent::ConnectionLost {
        error: "refused".to_owned(),
        retry_in: Duration::from_millis(250),
        ever_connected: false,
    }]);

    assert!(lines(&live.s)[0].ends_with("; retrying in 1s"));
}

#[rstest]
#[case::ends_live(
    vec![broker_lost("reset"), broker_up(true, 10), answered(1, 0)],
    (Subscription::Answered { granted: 1, refused: 0 }, None)
)]
#[case::ends_live_with_unstable_between(
    vec![
        broker_lost("reset"),
        SessionEvent::Unstable { drops: 3, typed_client_id: false },
        broker_up(true, 10),
        SessionEvent::Unstable { drops: 3, typed_client_id: false },
        answered(1, 0),
    ],
    (Subscription::Answered { granted: 1, refused: 0 }, None)
)]
#[case::ends_lost(
    vec![broker_up(true, 10), answered(1, 0), broker_lost("reset")],
    (Subscription::Answered { granted: 1, refused: 0 }, Some("reset"))
)]
fn a_folded_queue_of_control_events_ends_on_the_live_state_it_reports(
    #[case] events: Vec<SessionEvent>,
    #[case] expected: (Subscription, Option<&str>),
) {
    let mut live = Live::connected();

    live.events(events);

    assert_eq!(link(&live.s), expected);
}

#[rstest]
#[case::message(message("home/kitchen", 1))]
#[case::skipped(SessionEvent::Skipped {
    topic: "home/kitchen".to_owned(),
    reason: mqtt_core::session::SkipReason::Filtered,
    permit: mqtt_core::session::ViewPermit::none(),
})]
fn events_this_window_does_not_show_change_nothing(#[case] event: SessionEvent) {
    let mut live = Live::connected();
    let shown = |s: &AppState| {
        let link = format!("{:?}", link(s));
        (lines(s).len(), link, s.read.list.len())
    };
    let before = shown(&live.s);

    let out = live.events(vec![event]);

    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(shown(&live.s), before);
}

#[test]
fn a_connection_that_keeps_ending_says_what_to_look_at_once_and_counts_as_new() {
    let mut live = Live::connected();
    live.events(vec![broker_lost("reset"), broker_up(true, 1)]);
    let before = (lines(&live.s).len(), live.s.session_log.unseen());

    let out = live.events(vec![
        SessionEvent::Unstable {
            drops: 3,
            typed_client_id: false,
        },
        broker_lost("reset"),
        broker_up(true, 1),
    ]);

    assert!(out.changed);
    assert_eq!(
        lines(&live.s)[before.0..],
        [
            "The broker keeps closing the connection right after it opens. It may be refusing a \
             topic filter; check the Subscribed lines.",
            "Connection lost: reset; retrying in 1s",
            "Reconnected after 1 attempt"
        ]
    );
    assert_eq!(live.s.session_log.unseen(), before.1 + 2);
}

#[test]
fn an_answer_to_the_filters_logs_a_line_for_each_and_counts_the_refused_ones() {
    let mut live = Live::connected();

    live.events(vec![answered(2, 1)]);

    assert_eq!(
        lines(&live.s)[1..],
        [
            "Subscribed to granted/0 (QoS 0)",
            "Subscribed to granted/1 (QoS 0)",
            "The broker refused refused/0"
        ]
    );
    assert_eq!(
        kinds(&live.s)[1..],
        [LogKind::Connection, LogKind::Connection, LogKind::Error]
    );
    assert_eq!(live.s.session_log.unseen(), 1);
    assert!(matches!(
        live.s.connection,
        ConnectionState::Connected { .. }
    ));
}

#[test]
fn the_same_answer_after_a_reconnect_logs_nothing_and_another_one_does() {
    let mut live = Live::connected();
    live.events(vec![answered(1, 1)]);
    let first = lines(&live.s).len();

    live.events(vec![broker_lost("reset"), broker_up(true, 1)]);
    live.events(vec![answered(1, 1)]);
    let repeated = lines(&live.s).len();
    let shown = link(&live.s).0;
    live.events(vec![answered(1, 0)]);

    assert_eq!(repeated, first + 2);
    assert_eq!(
        shown,
        Subscription::Answered {
            granted: 1,
            refused: 1
        }
    );
    assert_eq!(
        lines(&live.s).last(),
        Some(&"Subscribed to granted/0 (QoS 0)")
    );
}

/// The lines of the session log that tell the broker's answer to the topic filters.
fn answer_lines(s: &AppState) -> Vec<String> {
    s.session_log
        .lines()
        .map(|line| line.text.clone())
        .filter(|text| text.starts_with("Subscribed to") || text.starts_with("The broker refused"))
        .collect()
}

#[test]
fn the_answer_stays_in_the_log_through_a_hundred_reconnects() {
    let mut live = Live::connected();
    live.events(vec![answered(3, 2)]);
    let told = answer_lines(&live.s);

    for reconnect in 1..=100 {
        live.events(vec![broker_lost("reset"), broker_up(true, 1)]);
        live.events(vec![answered(3, 2)]);
        let kept = answer_lines(&live.s);
        assert!(kept.ends_with(&told), "reconnect {reconnect}: {kept:?}");
    }

    assert_eq!(told.len(), 5);
    assert_eq!(live.s.session_log.unseen(), 2 + 100);
    let refused = live
        .s
        .session_log
        .lines()
        .rfind(|line| line.text.starts_with("The broker refused"));
    assert_eq!(refused.unwrap().kind, LogKind::Error);
}

/// Loses the connection, each time for another reason, until the log's line `id` is gone.
fn push_out(live: &mut Live, id: u64) {
    let mut losses = 0;
    while live.s.session_log.lines().next().unwrap().id <= id {
        losses += 1;
        live.events(vec![broker_lost(&format!("loss {losses}"))]);
    }
}

/// Reconnects with the answer `filters` granted; whether the log tells the answer again.
fn told_again(live: &mut Live, filters: usize) -> bool {
    live.events(vec![broker_up(true, 1), answered(filters, 0)]);
    lines(&live.s).last() != Some(&"Reconnected after 1 attempt")
}

#[rstest]
#[case::half_of_the_log(SESSION_LOG_CAP / 2, true)]
#[case::more_than_half_of_the_log(SESSION_LOG_CAP / 2 + 1, false)]
#[case::more_than_the_log(SESSION_LOG_CAP + 50, false)]
fn an_answer_comes_back_once_the_log_lost_its_first_line_or_the_last_one_of_a_long_answer(
    #[case] filters: usize,
    #[case] back_after_the_first_line: bool,
) {
    let mut live = Live::connected();
    let before = live.s.session_log.lines().next_back().unwrap().id;
    live.events(vec![answered(filters, 0)]);
    let (first, last) = (before + 1, before + filters as u64);

    let at_once = told_again(&mut live, filters);
    push_out(&mut live, first);
    let after_the_first_line = told_again(&mut live, filters);
    push_out(&mut live, last);
    let after_the_last_line = told_again(&mut live, filters);

    assert!(!at_once);
    assert_eq!(after_the_first_line, back_after_the_first_line);
    assert_eq!(after_the_last_line, !back_after_the_first_line);
}

#[test]
fn a_filter_granted_at_another_qos_after_a_reconnect_is_logged_again() {
    let granted = |qos| SessionEvent::Subscribed {
        granted: vec![(TopicFilter::parse("home/#").unwrap(), qos)],
        refused: Vec::new(),
    };
    let mut live = Live::connected();
    live.events(vec![granted(Qos::ExactlyOnce)]);

    live.events(vec![broker_lost("reset"), broker_up(true, 1)]);
    live.events(vec![granted(Qos::AtMostOnce)]);

    assert_eq!(lines(&live.s).last(), Some(&"Subscribed to home/# (QoS 0)"));
}

#[test]
fn the_next_sessions_first_answer_is_logged_though_it_is_the_same() {
    let mut live = Live::connected();
    live.events(vec![answered(1, 0)]);
    live.s.apply(stopped(live.id));
    let mut next = Live::over(live.s);

    next.events(vec![broker_up(false, 0), answered(1, 0)]);

    assert_eq!(
        lines(&next.s),
        [
            "Connected to localhost:1883",
            "Subscribed to granted/0 (QoS 0)"
        ]
    );
}

#[test]
fn a_filter_is_logged_on_one_line_without_control_characters() {
    let mut live = Live::connected();
    let filter = TopicFilter::parse("home/\u{202e}kitchen\n/#").unwrap();

    live.events(vec![SessionEvent::Subscribed {
        granted: vec![(filter.clone(), Qos::AtLeastOnce)],
        refused: vec![filter],
    }]);

    assert_eq!(
        lines(&live.s)[1..],
        [
            "Subscribed to home/ kitchen /# (QoS 1)",
            "The broker refused home/ kitchen /#"
        ]
    );
}

#[test]
fn the_same_loss_reported_five_times_is_one_line() {
    let mut live = Live::connected();

    for _ in 0..5 {
        live.events(vec![broker_lost("reset by peer")]);
    }

    assert_eq!(
        lines(&live.s)[1..],
        ["Connection lost: reset by peer; retrying in 1s"]
    );
}

#[test]
fn a_delivery_from_another_session_changes_nothing() {
    let mut live = Live::connecting();

    let out = live
        .s
        .apply(delivery(live.id + 1, vec![broker_up(false, 0)]));

    assert!(!out.changed);
    assert!(matches!(
        live.s.connection,
        ConnectionState::Connecting { .. }
    ));
    assert!(lines(&live.s).is_empty());
}

#[test]
fn a_delivery_while_preparing_or_disconnected_changes_nothing() {
    for mut s in [state(), preparing(), failed()] {
        let before = format!("{:?}", s.connection);

        let out = s.apply(delivery(0, vec![broker_up(false, 0), broker_lost("x")]));

        assert!(!out.changed);
        assert_eq!(format!("{:?}", s.connection), before);
    }
}

#[test]
fn late_deliveries_while_stopping_only_write_log_lines() {
    let mut live = Live::stopping();

    let out = live.events(vec![
        broker_lost("reset"),
        broker_up(true, 1),
        answered(1, 0),
        message("home/kitchen", 1),
    ]);

    assert!(out.changed && out.effects.is_empty());
    assert!(matches!(
        live.s.connection,
        ConnectionState::Stopping { .. }
    ));
    assert_eq!(
        lines(&live.s)[1..],
        [
            "Connection lost: reset; retrying in 1s",
            "Connected to localhost:1883"
        ]
    );
}

// How a session ends.

#[rstest]
#[case::connecting(Live::connecting())]
#[case::connected(Live::connected())]
#[case::stopping(Live::stopping())]
fn a_clean_end_disconnects_and_logs_stopped(#[case] mut live: Live) {
    let out = live.s.apply(stopped(live.id));

    assert!(out.effects.is_empty());
    assert!(matches!(live.s.connection, ConnectionState::Disconnected));
    assert_eq!(lines(&live.s).last(), Some(&"Stopped"));
    assert_eq!(live.s.data_folder_lock(), None);
}

#[test]
fn a_session_the_broker_never_accepted_names_the_broker_it_could_not_connect_to() {
    let mut s = state();
    s.form.host.replace_text("broker.example");
    let mut live = Live::over(s);
    let end = SessionEnd::Failed("the broker refused the user name or password".to_owned());

    live.s.apply(done(live.id, end, 0));

    let text =
        "Could not connect to broker.example:1883: the broker refused the user name or password";
    assert_eq!(
        failure(&live.s),
        &Failure {
            stage: FailureStage::Starting,
            text: text.to_owned()
        }
    );
    assert_eq!(lines(&live.s), [text]);
}

#[rstest]
#[case::connected(Live::connected())]
#[case::stopping(Live::stopping())]
fn a_session_that_ran_and_failed_shows_its_own_words(#[case] mut live: Live) {
    live.s.apply(done(
        live.id,
        SessionEnd::Failed("the archive is full".to_owned()),
        1,
    ));

    assert_eq!(
        failure(&live.s),
        &Failure {
            stage: FailureStage::Run,
            text: "the archive is full".to_owned()
        }
    );
}

fn ended(
    engine: Result<SessionSummary, String>,
    finish: Result<ExportOutcome, String>,
) -> Option<String> {
    let done = EngineDone {
        session: 0,
        engine,
        finish,
    };
    session_failure(&done, &MqttConfig::defaults().target)
}

fn unwritten(failed: u64) -> Result<ExportOutcome, String> {
    Ok(ExportOutcome {
        failed,
        ..ExportOutcome::default()
    })
}

#[rstest]
#[case::clean(Ok(summary(SessionEnd::Stopped, 1)), unwritten(0), None)]
#[case::one_file(
    Ok(summary(SessionEnd::Stopped, 1)),
    unwritten(1),
    Some("1 message file could not be written; the message is in the archive")
)]
#[case::files(
    Ok(summary(SessionEnd::Stopped, 1)),
    unwritten(3),
    Some("3 message files could not be written; the messages are in the archive")
)]
#[case::finish_failed(
    Ok(summary(SessionEnd::Stopped, 1)),
    Err("disk full".to_owned()),
    Some("Failed to write the message files: disk full")
)]
#[case::no_summary(Err("engine task panicked".to_owned()), unwritten(0), Some("engine task panicked"))]
#[case::both(
    Ok(summary(SessionEnd::Failed("the archive is full".to_owned()), 1)),
    Err("disk full".to_owned()),
    Some("the archive is full; Failed to write the message files: disk full")
)]
fn every_failure_of_an_ended_session_is_reported(
    #[case] engine: Result<SessionSummary, String>,
    #[case] finish: Result<ExportOutcome, String>,
    #[case] expected: Option<&str>,
) {
    assert_eq!(ended(engine, finish).as_deref(), expected);
}

#[test]
fn the_end_of_another_session_changes_nothing() {
    let mut live = Live::connected();

    let out = live.s.apply(stopped(live.id + 1));

    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(link(&live.s).1, None);
}

// The window closes.

#[test]
fn closing_while_preparing_abandons_the_attempt_and_quits() {
    let mut s = state();
    prepare(&mut s);

    let out = s.apply(Input::WindowClosed(at()));

    assert!(matches!(out.effects.as_slice(), [Effect::Quit]));
    assert_eq!(s.abandoned_attempts(), [0]);
    assert!(matches!(s.connection, ConnectionState::Disconnected));
}

#[rstest]
#[case::connecting(Live::connecting())]
#[case::connected(Live::connected())]
fn closing_during_a_session_stops_it_once_and_quits_at_its_end(#[case] mut live: Live) {
    let first = live.s.apply(Input::WindowClosed(at()));
    let second = live.s.apply(Input::WindowClosed(at()));
    let end = live.s.apply(stopped(live.id));

    assert!(matches!(first.effects.as_slice(), [Effect::StopSession]));
    assert!(second.effects.is_empty(), "{:?}", second.effects);
    assert!(matches!(end.effects.as_slice(), [Effect::Quit]));
}

#[rstest]
#[case::connecting(Live::connecting())]
#[case::connected(Live::connected())]
fn a_failure_after_the_window_closed_reopens_it(#[case] mut live: Live) {
    live.s.apply(Input::WindowClosed(at()));

    let out = live.s.apply(done(
        live.id,
        SessionEnd::Failed("the archive is full".to_owned()),
        1,
    ));

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert_eq!(failure(&live.s).stage, FailureStage::Run);
    assert!(!live.s.window_is_closed());
}

#[test]
fn a_failure_the_still_finishing_notice_covers_is_toasted() {
    // A save that runs past the close's bound reopens the window with the notice.
    let mut s = crate::state::tests::saving();
    s.apply(Input::WindowClosed(at()));
    s.apply(Input::Tick(
        at() + STILL_FINISHING_AFTER + TimeDelta::seconds(1),
    ));
    let mut live = Live::over(s);
    let waited = live.s.waited().map(<[Job]>::to_vec);

    live.s
        .apply(done(live.id, SessionEnd::Failed("refused".to_owned()), 0));

    assert_eq!(waited, Some(vec![Job::Save]));
    assert_eq!(failure(&live.s).stage, FailureStage::Starting);
    assert_eq!(
        toasts(&live.s),
        [(
            ToastKind::Danger,
            "Could not connect to broker.example:1883: refused".to_owned()
        )]
    );
}

// How a broker is named.

#[rstest]
#[case::default_port("localhost", None, TlsConfig::Off, "localhost:1883", "localhost:1883")]
#[case::tls_port(
    "broker.example",
    None,
    TlsConfig::SystemRoots,
    "broker.example:8883",
    "broker.example:8883 · TLS"
)]
#[case::typed_port(
    "broker.example",
    Some(9001),
    TlsConfig::CaFile { path: "ca.crt".to_owned() },
    "broker.example:9001",
    "broker.example:9001 · TLS"
)]
#[case::control_characters("a\u{202e}b\nc", None, TlsConfig::Off, "a b c:1883", "a b c:1883")]
fn a_broker_is_one_safe_line_with_the_port_a_connection_uses(
    #[case] host: &str,
    #[case] port: Option<u16>,
    #[case] tls: TlsConfig,
    #[case] address: &str,
    #[case] line: &str,
) {
    let target = TargetConfig {
        host: host.to_owned(),
        port,
        tls,
        ..MqttConfig::defaults().target
    };

    assert_eq!(broker_address(&target), address);
    assert_eq!(broker_line(&target), line);
}
