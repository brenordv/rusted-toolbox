use super::*;
use crate::archive::{ArchiveEffect, BulkRequest, PageRequest, Results};
use crate::publish::PublishRequest;
use crate::publish::compose::PublishField;
use crate::publish::run::PublishRun;
use crate::state::{ConnectionState, Input, Job};
use crate::test_harness::builders::{
    archived, at, compose, connect, home_open, page_loaded, prepare, publish_at, publish_ended,
    publish_progress, start_publish, state, stopped,
};
use crate::test_harness::scenes::cursor;
use chrono::TimeDelta;
use common_capture::filters::{TextFilter, TimeFilter};
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::export::ExportOutcome;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::archive::BulkExport;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::inspector::{ExportPicks, InspectorInput};
use common_gui_capture::list::RowSource;
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_capture::rules::{TextMode, TimeMode, stamp};
use common_gui_rune::notices::ToastKind;
use mqtt_core::connection::Qos;
use mqtt_core::publisher::PublishEnd;
use rstest::rstest;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn toasts(s: &AppState) -> Vec<(ToastKind, String)> {
    s.notices()
        .toasts()
        .entries()
        .iter()
        .map(|entry| (entry.options.kind, entry.options.text.clone()))
        .collect()
}

fn danger(text: &str) -> (ToastKind, String) {
    (ToastKind::Danger, text.to_owned())
}

// Searching the archive.

/// The page read a Search press asks for.
fn search(s: &mut AppState) -> PageRequest {
    let mut out = s.apply(Input::Archive(ArchiveInput::SearchPressed));
    match out.effects.pop() {
        Some(Effect::Archive(ArchiveEffect::Search(request))) => request,
        other => panic!("Search asked for no page: {other:?}"),
    }
}

/// Which of three topics pass the topic condition of `request`; `None` when it has none.
fn passes(request: &PageRequest) -> Option<Vec<&'static str>> {
    let also = request.also.as_ref()?;
    let topics = [
        "home/kitchen/temperature",
        "home/kitchen/humidity",
        "garage/door",
    ];
    Some(
        topics
            .into_iter()
            .filter(|topic| also(&archived(topic, 1)))
            .collect(),
    )
}

#[test]
fn a_search_carries_the_time_window_the_text_and_the_topic_filter() {
    let mut s = state();
    let end = at() + TimeDelta::hours(1);
    s.archive.form.time_mode = TimeMode::Between;
    s.archive.form.time_start.replace_text(stamp(&at()));
    s.archive.form.time_end.replace_text(stamp(&end));
    s.archive.form.text_mode = TextMode::Contains;
    s.archive.form.text.replace_text("kitchen");
    s.topic_search.replace_text("home/+/temperature");

    let request = search(&mut s);

    assert_eq!(
        request.query.filters.time,
        Some(TimeFilter::Between { start: at(), end })
    );
    assert_eq!(
        request.query.filters.text,
        Some(TextFilter::Contains(vec!["kitchen".to_owned()]))
    );
    assert_eq!(passes(&request), Some(vec!["home/kitchen/temperature"]));
    assert_eq!(request.paths, s.data_paths());
}

#[test]
fn a_search_with_no_topic_filter_takes_every_topic() {
    let mut s = state();
    s.topic_search.replace_text("  ");

    let request = search(&mut s);

    assert!(request.also.is_none());
}

#[test]
fn a_second_search_replaces_the_rules_and_the_topic_filter_and_drops_the_first_ones_page() {
    let mut s = state();
    s.archive.form.text_mode = TextMode::Contains;
    s.archive.form.text.replace_text("kitchen");
    s.topic_search.replace_text("home/+/temperature");
    let first = search(&mut s);
    s.apply(page_loaded(first.generation, Vec::new(), None));
    s.archive.form.text.replace_text("door");
    s.topic_search.replace_text("garage/#");

    let second = search(&mut s);
    let late = s.apply(page_loaded(
        first.generation,
        vec![archived("home/kitchen/temperature", 1)],
        None,
    ));

    assert_eq!(
        second.query.filters.text,
        Some(TextFilter::Contains(vec!["door".to_owned()]))
    );
    assert_eq!(passes(&second), Some(vec!["garage/door"]));
    assert!(!late.changed && matches!(s.archive.results, Results::Loading { .. }));
}

/// `s` after a search for `home/+/temperature` whose first page has more pages after it. The
/// topic filter field says something else by now.
fn searched(mut s: AppState) -> AppState {
    s.topic_search.replace_text("home/+/temperature");
    let request = search(&mut s);
    let items = (1..=250)
        .map(|n| archived("home/kitchen/temperature", n))
        .collect();
    s.apply(page_loaded(request.generation, items, Some(cursor())));
    s.topic_search.replace_text("garage/#");
    s
}

#[test]
fn the_next_page_and_a_retry_keep_the_topic_filter_that_was_searched() {
    let mut s = searched(state());

    let mut next = s.apply(Input::Archive(ArchiveInput::VisibleRows { end: 200 }));
    let Some(Effect::Archive(ArchiveEffect::Search(next))) = next.effects.pop() else {
        panic!("the end of the rows asked for no page");
    };
    s.apply(Input::Archive(ArchiveInput::PageLoaded {
        generation: next.generation,
        elapsed_ms: 1,
        result: Err("disk".to_owned()),
    }));
    let mut retried = s.apply(Input::Archive(ArchiveInput::RetryPage));
    let Some(Effect::Archive(ArchiveEffect::Search(retried))) = retried.effects.pop() else {
        panic!("Retry asked for no page");
    };

    for request in [&next, &retried] {
        assert_eq!(passes(request), Some(vec!["home/kitchen/temperature"]));
        assert!(request.query.after.is_some());
    }
}

#[test]
fn a_topic_filter_that_is_not_valid_is_named_and_searches_nothing() {
    let mut s = state();
    s.topic_search.replace_text("home/#/x");

    let out = s.apply(Input::Archive(ArchiveInput::SearchPressed));

    assert_eq!(
        s.topic_search_issue().as_deref(),
        Some(
            "The topic filter has a misplaced wildcard: + must fill a whole level and # must be \
             the last level"
        )
    );
    assert!(out.effects.is_empty() && !out.changed);
    assert!(matches!(s.archive.results, Results::NotSearched));
}

#[test]
fn clear_empties_the_whole_form_and_keeps_the_results() {
    let mut s = searched(state());
    s.archive.form.text_mode = TextMode::Contains;
    s.archive.form.text.replace_text("kitchen");

    s.apply(Input::Archive(ArchiveInput::ClearForm));

    assert!(s.topic_search.text.is_empty() && s.archive.form.text.text.is_empty());
    assert_eq!(s.archive.count(), 250);
}

// Exporting every match.

fn press_bulk(s: &mut AppState) -> BulkRequest {
    let mut out = s.apply(Input::Archive(ArchiveInput::BulkExportPressed));
    match out.effects.pop() {
        Some(Effect::Archive(ArchiveEffect::BulkExport(request))) => request,
        other => panic!("Export all matches started nothing: {other:?}"),
    }
}

fn bulk_done(export: u64, result: Result<ExportOutcome, String>) -> Input {
    Input::Archive(ArchiveInput::BulkDone {
        export,
        elapsed_ms: 1,
        result,
    })
}

#[test]
fn a_bulk_export_takes_the_search_it_exports_and_holds_the_folder_and_the_quit() {
    let mut s = searched(state());

    let request = press_bulk(&mut s);

    let also = request.also.as_ref().expect("the topic filter");
    assert!(also(&archived("home/kitchen/temperature", 1)));
    assert!(!also(&archived("garage/door", 1)));
    assert_eq!(request.query.after, None);
    assert_eq!(s.running_jobs(), [Job::BulkExport]);
    assert_eq!(
        s.data_folder_lock(),
        Some("The data folder can change once the bulk export ends.")
    );
    s.apply(bulk_done(request.export, Ok(ExportOutcome::default())));
    assert_eq!((s.running_jobs(), s.data_folder_lock()), (vec![], None));
}

#[test]
fn closing_the_window_cancels_a_bulk_export_and_quits_at_its_end() {
    let mut s = searched(state());
    let request = press_bulk(&mut s);

    let closed = s.apply(Input::WindowClosed(at()));
    let cancelled = request.cancel.load(Ordering::Acquire);
    let ended = s.apply(bulk_done(
        request.export,
        Ok(ExportOutcome {
            cancelled: true,
            ..ExportOutcome::default()
        }),
    ));

    assert!(cancelled && closed.effects.is_empty());
    assert!(matches!(ended.effects.as_slice(), [Effect::Quit]));
}

#[test]
fn a_bulk_export_that_fails_after_the_window_closed_reopens_it() {
    let mut s = searched(state());
    let request = press_bulk(&mut s);
    s.apply(Input::WindowClosed(at()));

    let out = s.apply(bulk_done(request.export, Err("disk full".to_owned())));

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert!(!s.window_is_closed());
}

#[rstest]
#[case::export_shows_it(Section::Export, vec![])]
#[case::read_toasts_it(Section::Read, vec![danger("The export stopped: disk full")])]
#[case::publish_toasts_it(Section::Publish, vec![danger("The export stopped: disk full")])]
fn a_failed_bulk_export_is_toasted_where_its_bar_is_not(
    #[case] section: Section,
    #[case] expected: Vec<(ToastKind, String)>,
) {
    let mut s = searched(state());
    let request = press_bulk(&mut s);
    s.apply(Input::SectionPicked(section));

    let out = s.apply(bulk_done(request.export, Err("disk full".to_owned())));

    assert_eq!(toasts(&s), expected);
    assert!(matches!(s.archive.bulk, BulkExport::Done { .. }));
    assert!(out.effects.is_empty(), "the window is open");
}

#[test]
fn exporting_one_message_from_export_holds_the_folder_and_its_failure_is_toasted() {
    let mut s = searched(state());
    s.apply(Input::Archive(ArchiveInput::Select("s1".to_owned())));
    let input = |input| Input::inspector(ListSection::Export, input);
    s.apply(input(InspectorInput::ExportPressed));
    let (owner, key) = (0, ("home/kitchen/temperature".to_owned(), 1));

    let mut out = s.apply(input(InspectorInput::ExportAnswered {
        owner,
        key: key.clone(),
        answer: Ok(Some(PathBuf::from("one.json"))),
    }));
    let running = (s.running_jobs(), s.data_folder_lock());
    let Some(Effect::Archive(ArchiveEffect::ExportOne(request))) = out.effects.pop() else {
        panic!("the picked file started no export");
    };
    s.apply(input(InspectorInput::ExportDone {
        owner,
        key,
        key_str: "s1".to_owned(),
        picks: ExportPicks::default(),
        result: Err("disk full".to_owned()),
        now: at(),
    }));

    assert_eq!(request.section, ListSection::Export);
    assert_eq!(
        running,
        (
            vec![Job::ArchiveMessageExport],
            Some("The data folder can change once the message export ends.")
        )
    );
    assert_eq!(
        toasts(&s),
        [danger("Could not export the message: disk full")]
    );
}

#[test]
fn one_message_that_fails_to_export_after_the_close_brings_the_window_back() {
    let mut s = searched(state());
    s.apply(Input::Archive(ArchiveInput::Select("s1".to_owned())));
    let input = |input| Input::inspector(ListSection::Export, input);
    let (owner, key) = (0, ("home/kitchen/temperature".to_owned(), 1));
    s.apply(input(InspectorInput::ExportPressed));
    s.apply(input(InspectorInput::ExportAnswered {
        owner,
        key: key.clone(),
        answer: Ok(Some(PathBuf::from("one.json"))),
    }));
    let closed = s.apply(Input::WindowClosed(at()));

    let out = s.apply(input(InspectorInput::ExportDone {
        owner,
        key,
        key_str: "s1".to_owned(),
        picks: ExportPicks::default(),
        result: Err("disk full".to_owned()),
        now: at(),
    }));

    assert!(closed.effects.is_empty(), "{:?}", closed.effects);
    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert_eq!(
        toasts(&s),
        [danger("Could not export the message: disk full")]
    );
}

#[test]
fn another_data_folder_drops_the_results_of_the_old_one() {
    let mut s = searched(state());

    s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));

    assert!(matches!(s.archive.results, Results::NotSearched));
}

// Where a publish goes.

/// `s` with "21.4" composed for `home/office`.
fn composed(mut s: AppState) -> AppState {
    compose(&mut s, "home/office", "21.4");
    s
}

fn press_publish(s: &mut AppState) -> crate::state::Outcome {
    s.apply(Input::Publish(PublishInput::PublishPressed))
}

fn typed_password(request: &PublishRequest) -> bool {
    request.target.given.password.is_some()
}

#[test]
fn with_no_session_a_publish_goes_to_the_broker_of_the_form_with_its_typed_password() {
    let mut s = composed(home_open());
    s.form.host.replace_text("typed.example");
    s.form.password_edit_mut().replace_text("marker-7");

    let request = start_publish(&mut s);

    assert_eq!(request.target.config.target.host, "typed.example");
    assert!(typed_password(&request));
    assert_eq!(request.target.paths, s.data_paths());
    assert!(s.form.password_is_typed(), "the form keeps it");
}

#[test]
fn with_a_session_a_publish_goes_to_its_broker_whatever_the_form_says_now() {
    let mut s = composed(home_open());
    connect(&mut s, &runtime());
    s.form.host.replace_text("typed.example");
    s.form.username.replace_text("someone-else");

    let request = start_publish(&mut s);

    let session = s.connection.target().expect("the session's config");
    assert!(Arc::ptr_eq(&request.target.config, session));
    assert_eq!(request.target.config.target.host, "broker.example");
    assert!(!typed_password(&request));
}

#[test]
fn after_the_session_ended_a_publish_goes_to_the_form_again() {
    let mut s = composed(home_open());
    let (id, _commands) = connect(&mut s, &runtime());
    s.apply(stopped(id));
    s.form.host.replace_text("typed.example");
    s.form.username.replace_text("");

    let request = start_publish(&mut s);

    assert_eq!(request.target.config.target.host, "typed.example");
}

#[test]
fn a_session_that_used_a_typed_password_blocks_a_publish_until_a_save_stores_it() {
    let mut s = composed(home_open());
    s.form.password_edit_mut().replace_text("marker-7");
    s.apply(Input::SavePressed);
    connect(&mut s, &runtime());
    let blocked = s.destination().is_blocked();

    let refused = press_publish(&mut s);
    s.apply(Input::ConfigSaved(Ok(())));

    assert!(blocked && refused.effects.is_empty() && !refused.changed);
    assert!(!s.destination().is_blocked());
    assert_eq!(start_publish(&mut s).run, 1);
}

const SAVED: &str = "marker-saved";
const SIGNED_IN: &str = "marker-signed-in";

/// `s` with a running save of the password [`SAVED`] and [`SIGNED_IN`] typed after it.
fn typed_during_a_save(mut s: AppState) -> AppState {
    s.form.password_edit_mut().replace_text(SAVED);
    s.apply(Input::SavePressed);
    s.form.password_edit_mut().replace_text(SIGNED_IN);
    s
}

fn given_password(request: &PublishRequest) -> Option<&str> {
    let (password, _) = request.target.given.password.as_ref()?;
    Some(password.expose())
}

fn landed() -> Option<Input> {
    Some(Input::ConfigSaved(Ok(())))
}

fn failed() -> Option<Input> {
    Some(Input::ConfigSaved(Err("disk full".to_owned())))
}

#[rstest]
#[case::the_save_lands_first(landed(), None)]
#[case::the_save_lands_after(None, landed())]
#[case::the_save_fails_first(failed(), None)]
#[case::the_save_fails_after(None, failed())]
#[case::the_save_still_runs(None, None)]
fn a_session_publishes_with_the_password_it_signed_in_with_whatever_a_running_save_stores(
    #[case] while_preparing: Option<Input>,
    #[case] once_started: Option<Input>,
) {
    let mut s = composed(typed_during_a_save(home_open()));
    let attempt = prepare(&mut s);
    if let Some(answer) = while_preparing {
        s.apply(answer);
    }
    let (session, _commands) = detached_session(attempt, runtime().handle());
    s.apply(Input::SessionReady {
        attempt,
        result: Ok(session),
    });
    if let Some(answer) = once_started {
        s.apply(answer);
    }

    let blocked = s.destination().is_blocked();
    let request = start_publish(&mut s);

    assert!(!blocked);
    assert_eq!(given_password(&request), Some(SIGNED_IN));
    let session = s.connection.target().expect("the session's config");
    assert!(Arc::ptr_eq(&request.target.config, session));
    let shown = format!("{s:?} {request:?}");
    assert!(
        !shown.contains(SAVED) && !shown.contains(SIGNED_IN),
        "{shown}"
    );
}

#[test]
fn after_the_session_a_publish_uses_the_password_the_save_stored() {
    let mut s = composed(typed_during_a_save(home_open()));
    let (id, _commands) = connect(&mut s, &runtime());
    s.apply(Input::ConfigSaved(Ok(())));

    s.apply(stopped(id));

    assert!(s.form.password_is_stored());
    assert_eq!(given_password(&start_publish(&mut s)), None);
}

#[rstest]
#[case::the_save_runs(None)]
#[case::the_save_lands(landed())]
#[case::the_save_fails(failed())]
fn a_save_of_another_password_during_the_session_leaves_it_the_one_it_signed_in_with(
    #[case] answer: Option<Input>,
) {
    let mut s = composed(typed_during_a_save(home_open()));
    connect(&mut s, &runtime());
    s.apply(Input::ConfigSaved(Ok(())));
    s.form.password_edit_mut().replace_text("marker-newer");

    s.apply(Input::SavePressed);
    if let Some(answer) = answer {
        s.apply(answer);
    }

    assert!(!s.destination().is_blocked());
    assert_eq!(given_password(&start_publish(&mut s)), Some(SIGNED_IN));
}

#[test]
fn a_running_save_for_another_user_name_leaves_the_session_as_it_is() {
    let mut s = composed(typed_during_a_save(home_open()));
    s.form.username.replace_text("writer");
    s.form.broker_edited();

    connect(&mut s, &runtime());
    s.apply(Input::ConfigSaved(Ok(())));

    assert!(s.destination().is_blocked());
}

#[test]
fn a_session_with_a_stored_password_or_none_publishes() {
    let mut stored = composed(home_open());
    connect(&mut stored, &runtime());
    let mut none = composed(state());
    connect(&mut none, &runtime());

    for s in [&mut stored, &mut none] {
        assert!(!s.destination().is_blocked());
        start_publish(s);
    }
}

#[rstest]
#[case::no_host("host")]
#[case::port("port")]
fn a_form_that_names_no_broker_is_the_first_issue(#[case] wrong: &str) {
    let mut s = composed(state());
    match wrong {
        "host" => s.form.host.replace_text(""),
        _ => s.form.port.replace_text("70000"),
    }

    let out = press_publish(&mut s);

    assert!(s.destination().broker().is_none() && out.effects.is_empty());
    let issues = s.publish.shown_issues(s.destination().issue());
    assert_eq!(issues.broker.as_deref(), Some("Set up the broker first"));
    assert_eq!(issues.len(), 1);
}

fn password_without_a_user(s: &mut AppState) {
    s.form.username.replace_text("");
    s.form.password_edit_mut().replace_text("marker-7");
}

fn another_user(s: &mut AppState) {
    s.form.username.replace_text("writer");
    s.form.broker_edited();
}

fn long_user(s: &mut AppState) {
    s.form.username.replace_text("u".repeat(65_536));
}

/// A user name with an issue of its own, whose password is gone too.
fn long_other_user(s: &mut AppState) {
    long_user(s);
    s.form.broker_edited();
}

const USER_TOO_LONG: &str = "The user name is longer than 65535 bytes";

#[rstest]
#[case::password_without_a_user(password_without_a_user, "A password needs a user name")]
#[case::password_gone(another_user, "Type the password again, or press No password")]
#[case::user_name(long_user, USER_TOO_LONG)]
#[case::both(long_other_user, USER_TOO_LONG)]
fn a_sign_in_with_an_issue_keeps_the_broker_and_refuses_with_the_issue_of_the_form(
    #[case] spoil: fn(&mut AppState),
    #[case] expected: &str,
) {
    let mut s = composed(home_open());
    spoil(&mut s);

    let refusal = s.publish_target().err();
    let out = press_publish(&mut s);

    let destination = s.destination();
    let broker = destination.broker().map(|target| target.host.as_str());
    assert_eq!(broker, Some("broker.example"));
    assert_eq!(refusal.as_deref(), Some(expected));
    assert!(out.effects.is_empty() && !s.publish.run.is_running());
    let issues = s.publish.shown_issues(destination.issue());
    assert_eq!(issues.broker.as_deref(), Some(expected));
    assert_eq!(
        (issues.len(), s.publish.take_focus()),
        (1, Some(PublishField::Broker))
    );
}

#[test]
fn what_only_reading_needs_does_not_stop_a_publish() {
    let mut s = composed(state());
    s.form.topics.replace_text("home/#/kitchen");

    start_publish(&mut s);

    assert!(s.publish.run.is_running());
}

// When a publish can start.

#[test]
fn a_publish_waits_for_the_sheet_the_window_and_a_profile_that_loads() {
    let mut sheet = composed(state());
    sheet.apply(Input::OpenSheet(super::super::SheetPurpose::PublishTarget));
    let mut closed = composed(state());
    prepare(&mut closed);
    closed.apply(Input::WindowClosed(at()));
    let mut loading = composed(home_open());
    loading.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(
        crate::test_harness::builders::launch_folder(),
    )));

    for s in [&mut sheet, &mut closed, &mut loading] {
        press_publish(s);

        assert!(!s.publish.run.is_running());
    }
}

#[test]
fn a_running_publish_holds_the_folder_and_the_quit() {
    let mut s = composed(state());
    let run = start_publish(&mut s).run;

    let preparing = (s.running_jobs(), s.data_folder_lock());
    s.apply(publish_at(run, publish_progress(1, 0)));
    let publishing = (s.running_jobs(), s.data_folder_lock());
    s.apply(publish_ended(run, 1, PublishEnd::Completed));

    let held = (
        vec![Job::Publish],
        Some("The data folder can change once the publish ends."),
    );
    assert_eq!((preparing, publishing), (held.clone(), held));
    assert_eq!((s.running_jobs(), s.data_folder_lock()), (vec![], None));
}

#[test]
fn a_connect_is_refused_while_a_publish_runs() {
    let mut s = composed(state());
    let run = start_publish(&mut s).run;

    let refused = s.apply(Input::ConnectPressed);
    s.apply(publish_ended(run, 1, PublishEnd::Completed));
    let accepted = s.apply(Input::ConnectPressed);

    assert!(refused.effects.is_empty() && !refused.changed);
    assert!(matches!(
        accepted.effects.as_slice(),
        [Effect::PrepareSession { .. }]
    ));
    assert!(matches!(s.connection, ConnectionState::Connecting { .. }));
}

// The clock, a cancel, and the window's close.

#[test]
fn a_tick_moves_the_counts_onto_the_screen() {
    let mut s = composed(state());
    let run = start_publish(&mut s).run;
    s.apply(publish_at(run, publish_progress(1, 0)));
    let between = s.apply(publish_at(run, publish_progress(9, 7)));

    let ticked = s.apply(Input::Tick(at() + TimeDelta::seconds(2)));

    let PublishRun::Publishing {
        shown,
        elapsed_secs,
        ..
    } = &s.publish.run
    else {
        panic!("not publishing");
    };
    assert!(!between.changed && ticked.changed);
    assert_eq!((shown.sent, shown.confirmed, *elapsed_secs), (9, 7, 2));
}

#[test]
fn cancel_reaches_the_worker_and_the_next_publish_is_a_new_run() {
    let mut s = composed(state());
    let request = start_publish(&mut s);

    s.apply(Input::Publish(PublishInput::CancelPressed));
    let cancelled = request.cancel.load(Ordering::Acquire);
    s.apply(publish_ended(request.run, 0, PublishEnd::Cancelled));
    let next = start_publish(&mut s);

    assert!(cancelled && !next.cancel.load(Ordering::Acquire));
    assert_eq!((request.run, next.run), (1, 2));
}

#[test]
fn closing_the_window_cancels_a_publish_and_quits_at_its_end() {
    let mut s = composed(state());
    let request = start_publish(&mut s);

    let closed = s.apply(Input::WindowClosed(at()));
    let ended = s.apply(publish_ended(request.run, 2, PublishEnd::Cancelled));

    assert!(request.cancel.load(Ordering::Acquire) && closed.effects.is_empty());
    assert!(matches!(ended.effects.as_slice(), [Effect::Quit]));
}

#[test]
fn a_publish_that_fails_after_the_window_closed_reopens_it() {
    let mut s = composed(state());
    let request = start_publish(&mut s);
    s.apply(Input::WindowClosed(at()));

    let out = s.apply(publish_ended(
        request.run,
        0,
        PublishEnd::Failed("refused".to_owned()),
    ));

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert!(!s.window_is_closed());
}

#[test]
fn force_quit_cancels_a_publish_that_started_after_the_window_reopened() {
    let mut s = composed(home_open());
    connect(&mut s, &runtime());
    s.apply(Input::WindowClosed(at()));
    let refused = s.apply(Input::ForceQuit);
    s.apply(Input::Tick(
        at() + STILL_FINISHING_AFTER + TimeDelta::seconds(1),
    ));
    let request = start_publish(&mut s);
    let before = request.cancel.load(Ordering::Acquire);

    let out = s.apply(Input::ForceQuit);

    assert!(refused.effects.is_empty() && !before);
    assert!(matches!(out.effects.as_slice(), [Effect::Quit]));
    assert!(request.cancel.load(Ordering::Acquire));
}

#[test]
fn a_refused_force_quit_leaves_a_publish_running() {
    let mut s = composed(state());
    let request = start_publish(&mut s);

    let out = s.apply(Input::ForceQuit);

    assert!(out.effects.is_empty() && !out.changed);
    assert!(!request.cancel.load(Ordering::Acquire));
}

// What the end shows.

#[rstest]
#[case::completed(
    PublishEnd::Completed,
    vec![(ToastKind::Info, "Published 3 messages to home/office".to_owned())]
)]
#[case::failed(
    PublishEnd::Failed("refused".to_owned()),
    vec![danger("The publish failed: refused")]
)]
#[case::cancelled(PublishEnd::Cancelled, vec![])]
fn the_other_sections_toast_an_end_and_publish_does_not(
    #[case] end: PublishEnd,
    #[case] expected: Vec<(ToastKind, String)>,
    #[values(Section::Read, Section::Export, Section::Publish)] section: Section,
) {
    let mut s = composed(state());
    let run = start_publish(&mut s).run;
    s.apply(Input::SectionPicked(section));

    s.apply(publish_ended(run, 3, end));

    let expected = match section {
        Section::Read | Section::Export => expected,
        Section::Publish => Vec::new(),
    };
    assert_eq!(toasts(&s), expected);
}

#[test]
fn the_qos_and_retain_of_the_section_reach_the_plan() {
    let mut s = composed(state());
    s.publish.composer.qos = Qos::ExactlyOnce;
    s.publish.composer.retain = true;

    let request = start_publish(&mut s);

    let plan = format!("{:?}", request.plan);
    assert!(plan.contains("qos: ExactlyOnce, retain: true"), "{plan}");
}

#[test]
fn a_loaded_profile_leaves_what_was_composed_and_searched() {
    let mut s = composed(home_open());
    s.topic_search.replace_text("home/#");
    let mut out = s.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(
        crate::test_harness::builders::launch_folder(),
    )));
    let Some(Effect::LoadProfile { request, .. }) = out.effects.pop() else {
        panic!("the pick started no load");
    };

    s.apply(Input::ProfileLoaded {
        request,
        result: Ok(ConfigLoad::Loaded(Box::new(
            mqtt_core::config::MqttConfig::defaults(),
        ))),
    });

    assert_eq!(s.publish.composer.topic.text, "home/office");
    assert_eq!(s.topic_search.text, "home/#");
}
