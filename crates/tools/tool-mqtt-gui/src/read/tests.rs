use super::*;
use crate::state::{AppState, Effect, Input, Job, Motion, Outcome};
use crate::test_harness::builders::{
    answered, at, broker_up, connect, containing, delivery, delivery_with, message, prepare,
    publish, rebuilt, received, state, stats_of, stopped,
};
use chrono::TimeDelta;
use common_capture::filters::TimeFilter;
use common_gui_capture::inspector::{ExportPhase, ExportPicks, FeedbackKind};
use common_gui_capture::list::ROW_CAP;
use common_gui_capture::rules::TextMode;
use common_gui_rune::notices::FEEDBACK_FOR;
use mqtt_core::session::{SessionCommand, SessionEvent};
use rstest::rstest;
use rune::TextEdit;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A connected state, its session's id, and the commands the app sends it.
struct Reading {
    s: AppState,
    id: u64,
    _commands: mpsc::Receiver<SessionCommand>,
}

fn reading() -> Reading {
    let mut s = state();
    let (id, commands) = connect(&mut s, &runtime());
    s.apply(delivery(id, vec![broker_up(false, 0), answered(1, 0)]));
    Reading {
        s,
        id,
        _commands: commands,
    }
}

/// [`reading`] with `events` on the screen.
fn showing(events: Vec<SessionEvent>) -> Reading {
    let mut r = reading();
    r.arrive(events);
    r
}

impl Reading {
    fn read(&mut self, input: ReadInput) -> Outcome {
        self.s.apply(Input::Read(input))
    }

    fn arrive(&mut self, events: Vec<SessionEvent>) {
        self.s.apply(delivery(self.id, events));
        self.read(ReadInput::ListFlush);
    }

    /// Types `text` in the quick search and returns the rebuild it asks for.
    fn typed(&mut self, text: &str, regex: bool) -> Option<RebuildRequest> {
        self.s.read.list.search_edit = TextEdit::new(text);
        self.s.read.list.search_regex = regex;
        let out = self.read(ReadInput::SearchEdited);
        out.effects.into_iter().find_map(|effect| match effect {
            Effect::Read(ReadEffect::RebuildSearch(request)) => Some(request),
            _ => None,
        })
    }

    /// Filters the list by `text` as the services do, and returns the rows left.
    fn search(&mut self, text: &str, regex: bool) -> Vec<String> {
        let request = self.typed(text, regex).expect("the search asks for rows");
        self.read(ReadInput::SearchRebuilt(rebuilt(&request)));
        self.rows()
    }

    /// The keys of the rows the list shows.
    fn rows(&self) -> Vec<String> {
        let list = &self.s.read.list;
        (0..list.len())
            .filter_map(|index| list.row(index).map(|row| row.key_str.clone()))
            .collect()
    }

    fn selected(&self) -> Option<&str> {
        let selected = self.s.read.inspector.selected.as_ref();
        selected.map(|selected| selected.key_str.as_str())
    }

    fn generation(&self) -> u64 {
        self.s.read.list.generation().load(Ordering::Acquire)
    }

    /// Selects row `key` and picks a file for its export.
    fn exporting(&mut self, key: &str) -> Outcome {
        self.read(ReadInput::Select(key.to_owned()));
        self.read(ReadInput::Inspector(InspectorInput::ExportPressed));
        self.answer_dialog(self.id)
    }

    /// The save dialog of session `owner` for `s1` answers with a file.
    fn answer_dialog(&mut self, owner: u64) -> Outcome {
        self.read(ReadInput::Inspector(InspectorInput::ExportAnswered {
            owner,
            key: ("home/kitchen".to_owned(), 1),
            answer: Ok(Some(PathBuf::from("one.txt"))),
        }))
    }

    /// The export of `s1`, started for session `owner`, ends with `result`.
    fn export_ended(&mut self, owner: u64, result: Result<(), String>) -> Outcome {
        self.read(ReadInput::Inspector(InspectorInput::ExportDone {
            owner,
            key: ("home/kitchen".to_owned(), 1),
            key_str: "s1".to_owned(),
            picks: ExportPicks::default(),
            result,
            now: at(),
        }))
    }

    fn toasts(&self) -> Vec<(ToastKind, String)> {
        self.s
            .notices()
            .toasts()
            .entries()
            .iter()
            .map(|entry| (entry.options.kind, entry.options.text.clone()))
            .collect()
    }
}

// Rows and numbers.

#[test]
fn arrived_rows_wait_for_the_flush_and_land_at_once_and_the_numbers_wait_for_the_tick() {
    let mut r = reading();
    let events = (1..=3).map(|n| message("home/kitchen", n)).collect();
    let stats = stats_of([("home/kitchen".to_owned(), 3)]);

    let delivered = r.s.apply(delivery_with(r.id, events, Some(stats)));
    let before = (r.rows().len(), r.s.read.live.shown.is_some());
    let flushed = r.read(ReadInput::ListFlush);
    let numbers_after_the_flush = r.s.read.live.shown.is_some();
    r.s.apply(Input::Tick(at()));

    assert!(!delivered.changed);
    assert_eq!(before, (0, false));
    assert!(flushed.changed);
    assert_eq!(flushed.motion, Motion::Instant);
    assert_eq!(r.rows(), ["s1", "s2", "s3"]);
    assert!(!numbers_after_the_flush);
    let shown = r.s.read.live.shown.as_ref().unwrap();
    assert_eq!(shown.stats.received, 3);
}

#[test]
fn a_flush_with_nothing_new_moves_nothing() {
    let mut r = showing(vec![message("home/kitchen", 1)]);

    let out = r.read(ReadInput::ListFlush);

    assert!(!out.changed);
    assert_eq!(out.motion, Motion::Still);
}

#[test]
fn past_the_cap_the_oldest_row_leaves() {
    let last = ROW_CAP as i64 + 1;

    let r = showing((1..=last).map(|n| message("home/kitchen", n)).collect());

    let rows = r.rows();
    assert_eq!(rows.len(), ROW_CAP);
    assert_eq!(
        (rows[0].as_str(), &rows[ROW_CAP - 1]),
        ("s2", &format!("s{last}"))
    );
}

#[test]
fn a_connected_session_that_stops_reporting_is_stale_until_it_reports_again() {
    let mut r = reading();
    let late = at() + TimeDelta::seconds(10);
    r.s.apply(Input::Tick(at()));
    let reporting = r.s.read.live.feed_stale;

    let out = r.s.apply(Input::Tick(late));
    let stale = r.s.read.live.feed_stale;
    r.s.apply(delivery_with(r.id, Vec::new(), Some(stats_of([]))));
    r.s.apply(Input::Tick(at()));

    assert!(!reporting && stale && out.changed);
    assert!(!r.s.read.live.feed_stale);
}

#[test]
fn rows_that_arrive_below_the_view_are_counted_at_the_next_tick() {
    let mut r = showing((1..=5).map(|n| message("home/kitchen", n)).collect());
    r.s.read.list.visible_rows(2, 5);
    r.arrive(vec![message("home/kitchen", 6)]);

    let out = r.s.apply(Input::Tick(at()));
    let again = r.s.apply(Input::Tick(at()));

    assert!(out.changed && r.s.read.list.tail().pill_shows());
    assert!(!again.changed);
}

// The quick search.

#[rstest]
#[case::a_keyword_in_the_topic_or_the_body("kitchen", false, &["s1", "s2"])]
#[case::a_keyword_in_another_case("KITCHEN", false, &["s1", "s2"])]
#[case::a_pattern_in_another_case("temp.*2[0-9]", true, &["s3"])]
#[case::a_pattern_in_the_topic("^home/(kitchen|attic)$", true, &["s1", "s4"])]
fn a_search_matches_the_topic_or_the_body(
    #[case] text: &str,
    #[case] regex: bool,
    #[case] expected: &[&str],
) {
    let mut r = showing(vec![
        received(publish("home/kitchen", b"on"), 1),
        received(publish("home/hall", b"moved from the kitchen"), 2),
        received(publish("home/hall", b"TEMPERATURE: 21"), 3),
        received(publish("home/attic", b"temperature: 9"), 4),
    ]);

    let rows = r.search(text, regex);

    assert_eq!(rows, expected);
}

#[test]
fn an_invalid_pattern_says_so_and_keeps_the_last_good_rows() {
    let mut r = showing(vec![message("home/kitchen", 1), message("home/hall", 2)]);
    let good = r.search("kit.*", true);

    let asked = r.typed("kit(", true);

    assert!(asked.is_none());
    assert!(r.s.read.list.search_error.is_some());
    assert_eq!(good, ["s1"]);
    assert_eq!(r.rows(), good);
}

/// An answer to `request` that names every row it asked about.
fn every_row(request: &RebuildRequest) -> Rebuilt {
    Rebuilt {
        generation: request.current,
        matcher: request.matcher.clone(),
        result: Ok(request.rows.iter().map(|(index, _)| *index).collect()),
        upto: request.upto,
        follow_up: request.follow_up,
        scanned: request.rows.len(),
        elapsed_ms: 0,
    }
}

#[test]
fn the_answer_of_an_earlier_search_is_ignored() {
    let mut r = showing(vec![message("home/kitchen", 1), message("home/hall", 2)]);
    let earlier = every_row(&r.typed("kitchen", false).unwrap());
    let hall = r.search("hall", false);

    let out = r.read(ReadInput::SearchRebuilt(earlier));

    assert!(!out.changed);
    assert_eq!(r.rows(), hall);
}

// The rules.

/// A form that asks for messages containing `text`.
fn draft(s: &mut AppState, text: &str) {
    s.read.rules.text_mode = TextMode::Contains;
    s.read.rules.text = TextEdit::new(text);
}

#[rstest]
#[case::trimmed(" bacon , eggs ", &["bacon", "eggs"])]
#[case::a_blank_item_dropped("a,", &["a"])]
fn applied_rules_reach_the_running_session_with_their_keywords_trimmed(
    #[case] text: &str,
    #[case] keywords: &[&str],
) {
    let mut r = reading();
    draft(&mut r.s, text);

    let out = r.read(ReadInput::ApplyRules);

    let [Effect::Read(ReadEffect::UpdateFilters(filters))] = out.effects.as_slice() else {
        panic!("expected UpdateFilters, got {:?}", out.effects);
    };
    assert_eq!(*filters, containing(keywords));
    assert_eq!(r.s.read.rules_applied, containing(keywords));
}

#[test]
fn rules_with_only_blank_keywords_are_an_issue_and_go_nowhere() {
    let mut r = reading();
    draft(&mut r.s, " , ");

    let out = r.read(ReadInput::ApplyRules);

    assert!(r.s.read.rules.parsed().is_err());
    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(r.s.read.rules_applied, CaptureFilters::default());
}

#[test]
fn rules_cannot_change_while_the_session_is_being_prepared() {
    let mut s = state();
    s.read.rules_applied = containing(&["bacon"]);
    prepare(&mut s);
    draft(&mut s, "eggs");

    let applied = s.apply(Input::Read(ReadInput::ApplyRules));
    let cleared = s.apply(Input::Read(ReadInput::ClearRules));

    assert!(!rules_editable(&s.connection));
    assert!(!applied.changed && applied.effects.is_empty());
    assert!(!cleared.changed && cleared.effects.is_empty());
    assert_eq!(s.read.rules_applied, containing(&["bacon"]));
    assert_eq!(s.read.rules.text.text, "eggs");
}

#[test]
fn rules_applied_while_the_session_waits_for_the_broker_go_to_it() {
    let mut s = state();
    let _session = connect(&mut s, &runtime());
    draft(&mut s, "bacon");

    let out = s.apply(Input::Read(ReadInput::ApplyRules));

    assert!(matches!(
        out.effects.as_slice(),
        [Effect::Read(ReadEffect::UpdateFilters(_))]
    ));
}

#[test]
fn rules_applied_while_the_session_stops_are_kept_and_sent_nowhere() {
    let mut r = reading();
    r.s.apply(Input::DisconnectPressed);
    draft(&mut r.s, "bacon");

    let out = r.read(ReadInput::ApplyRules);

    assert!(out.changed && out.effects.is_empty(), "{:?}", out.effects);
    assert_eq!(r.s.read.rules_applied, containing(&["bacon"]));
}

#[test]
fn rules_applied_while_disconnected_start_the_next_session() {
    let mut s = state();
    draft(&mut s, "bacon");
    let applied = s.apply(Input::Read(ReadInput::ApplyRules));

    let out = s.apply(Input::ConnectPressed);

    let [Effect::PrepareSession { request, .. }] = out.effects.as_slice() else {
        panic!("expected PrepareSession, got {:?}", out.effects);
    };
    assert!(applied.changed && applied.effects.is_empty());
    assert_eq!(request.config.read.filters, containing(&["bacon"]));
}

#[test]
fn clear_takes_the_rules_off_the_running_session_and_empties_the_form() {
    let mut r = reading();
    draft(&mut r.s, "bacon");
    r.read(ReadInput::ApplyRules);

    let out = r.read(ReadInput::ClearRules);

    assert!(matches!(
        out.effects.as_slice(),
        [Effect::Read(ReadEffect::UpdateFilters(filters))] if *filters == CaptureFilters::default()
    ));
    assert_eq!(r.s.read.rules_applied, CaptureFilters::default());
    assert_eq!(r.s.read.rules.text_mode, TextMode::None);
}

#[test]
fn a_loaded_config_gives_its_text_rule_and_no_time_rule() {
    let mut read = ReadState::default();
    let config = CaptureFilters {
        time: Some(TimeFilter::NewerThan(at())),
        ..containing(&["bacon"])
    };

    read.reseed(&config, ExportFormat::Csv, false);

    assert_eq!(read.rules_applied, containing(&["bacon"]));
    assert_eq!(read.rules.parsed().unwrap(), containing(&["bacon"]));
    assert_eq!(read.inspector.format, ExportFormat::Csv);
    assert!(!read.inspector.metadata);
}

// The inspector.

#[test]
fn a_selection_opens_the_inspector_and_a_row_that_left_opens_nothing() {
    let mut r = showing(vec![message("home/kitchen", 1), message("home/hall", 2)]);

    r.read(ReadInput::Move(Step::Up));
    let moved = r.selected().map(str::to_owned);
    r.read(ReadInput::Select("s1".to_owned()));
    let gone = r.read(ReadInput::Select("s9".to_owned()));
    let opened = (
        r.selected().map(str::to_owned),
        r.s.read.inspector.pane.is_open(),
    );
    r.read(ReadInput::ClearSelection);

    assert_eq!(moved.as_deref(), Some("s2"));
    assert!(!gone.changed);
    assert_eq!(opened, (Some("s1".to_owned()), true));
    assert!(r.selected().is_none() && !r.s.read.inspector.pane.is_open());
}

#[test]
fn the_label_of_a_copy_goes_at_the_tick_after_its_time() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));
    r.read(ReadInput::Inspector(InspectorInput::Copied {
        kind: FeedbackKind::CopiedBody,
        now: at(),
    }));

    let early = r.s.apply(Input::Tick(at()));
    let labeled = r.s.read.inspector.feedback.is_some();
    let out = r.s.apply(Input::Tick(at() + FEEDBACK_FOR));

    assert!(!early.changed && labeled);
    assert!(out.changed && r.s.read.inspector.feedback.is_none());
}

#[test]
fn an_export_picks_a_file_then_writes_it_while_the_data_folder_and_the_quit_wait() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));
    r.read(ReadInput::Inspector(InspectorInput::ExportPressed));
    let picking = matches!(r.s.read.inspector.export, ExportPhase::Picking { .. });

    let out = r.answer_dialog(r.id);
    r.s.apply(Input::DisconnectPressed);
    r.s.apply(stopped(r.id));
    let locked = r.s.data_folder_lock();
    let refused =
        r.s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));
    let closed = r.s.apply(Input::WindowClosed(at()));
    let jobs = r.s.running_jobs();
    let ended = r.export_ended(r.id, Ok(()));

    assert!(picking);
    let [Effect::Read(ReadEffect::ExportOne(request))] = out.effects.as_slice() else {
        panic!("expected ExportOne, got {:?}", out.effects);
    };
    assert_eq!(request.destination, PathBuf::from("one.txt"));
    assert_eq!(request.paths, r.s.data_paths());
    assert_eq!(jobs, [Job::ReadMessageExport]);
    assert_eq!(
        locked,
        Some("The data folder can change once the message export ends.")
    );
    assert!(!refused.changed && refused.effects.is_empty());
    assert!(closed.effects.is_empty(), "{:?}", closed.effects);
    assert!(matches!(ended.effects.as_slice(), [Effect::Quit]));
    assert_eq!(r.s.data_folder_lock(), None);
}

#[test]
fn a_file_picked_after_the_session_ended_is_not_written_and_says_so() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));
    r.read(ReadInput::Inspector(InspectorInput::ExportPressed));
    r.s.apply(stopped(r.id));

    let out = r.answer_dialog(r.id);

    assert!(out.effects.is_empty());
    assert!(!r.s.read.export_running());
    assert_eq!(
        r.toasts(),
        [(
            ToastKind::Info,
            "The session ended before the export started; nothing was written".to_owned()
        )]
    );
}

#[test]
fn a_file_picked_for_another_session_is_dropped_and_the_open_dialog_waits_on() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));
    r.read(ReadInput::Inspector(InspectorInput::ExportPressed));

    let out = r.answer_dialog(r.id + 1);

    assert!(out.effects.is_empty() && !r.s.read.export_running());
    assert!(matches!(
        r.s.read.inspector.export,
        ExportPhase::Picking { .. }
    ));
}

#[test]
fn an_export_that_failed_is_toasted_with_its_reason() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.exporting("s1");

    let out = r.export_ended(r.id, Err("disk full".to_owned()));

    assert!(!r.s.read.export_running());
    assert_eq!(out.motion, Motion::Animated);
    assert_eq!(
        r.toasts(),
        [(
            ToastKind::Danger,
            "Could not export the message: disk full".to_owned()
        )]
    );
}

#[test]
fn an_export_that_fails_after_the_close_brings_the_window_back_with_the_failure() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.exporting("s1");
    r.s.apply(Input::WindowClosed(at()));
    r.s.apply(stopped(r.id));

    let out = r.export_ended(r.id, Err("disk full".to_owned()));

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert_eq!(
        r.toasts(),
        [(
            ToastKind::Danger,
            "Could not export the message: disk full".to_owned()
        )]
    );
}

#[test]
fn the_still_finishing_notice_names_a_message_export() {
    assert_eq!(
        crate::state::still_finishing_text(&[Job::ReadMessageExport]),
        "Still exporting a message from Read. Force quit ends mqtt-gui now and everything it is \
         running; the file may be incomplete."
    );
}

// Where a session starts and ends.

#[test]
fn the_end_of_the_session_empties_the_list_and_closes_the_inspector() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.s.apply(delivery_with(r.id, Vec::new(), Some(stats_of([]))));
    r.s.apply(Input::Tick(at()));
    r.read(ReadInput::Select("s1".to_owned()));
    r.read(ReadInput::TopicsToggled);

    r.s.apply(stopped(r.id));
    let export = r.exporting("s1");

    assert!(r.rows().is_empty() && r.selected().is_none());
    assert!(!r.s.read.inspector.pane.is_open() && !r.s.read.topics_open);
    assert!(r.s.read.live.shown.is_none());
    assert!(export.effects.is_empty(), "{:?}", export.effects);
    assert!(r.s.read.inspector.export.is_idle());
}

#[test]
fn a_new_session_starts_an_empty_list_that_ignores_the_last_ones_search() {
    let mut r = showing(vec![message("home/kitchen", 1), message("home/hall", 2)]);
    let old = every_row(&r.typed("nothing", false).unwrap());
    let before = r.generation();
    r.s.apply(stopped(r.id));
    (r.id, r._commands) = connect(&mut r.s, &runtime());
    r.s.apply(delivery(r.id, vec![broker_up(false, 0)]));
    r.arrive(vec![message("home/kitchen", 7), message("home/hall", 8)]);
    let hall = r.search("hall", false);

    let out = r.read(ReadInput::SearchRebuilt(old));

    assert!(r.generation() > before);
    assert!(!out.changed);
    assert_eq!(
        (hall, r.rows()),
        (vec!["s8".to_owned()], vec!["s8".to_owned()])
    );
}

#[test]
fn a_connect_refused_while_connected_keeps_the_rows_the_selection_and_the_search() {
    let mut r = showing(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));
    let before = r.generation();

    r.s.apply(Input::ConnectPressed);

    assert_eq!(r.rows(), ["s1"]);
    assert_eq!((r.selected(), r.generation()), (Some("s1"), before));
}

#[test]
fn the_end_of_an_abandoned_attempts_session_keeps_the_current_rows() {
    let mut s = state();
    let orphan = prepare(&mut s);
    s.apply(Input::DisconnectPressed);
    let (id, commands) = connect(&mut s, &runtime());
    s.apply(delivery(id, vec![broker_up(false, 0)]));
    let mut r = Reading {
        s,
        id,
        _commands: commands,
    };
    r.arrive(vec![message("home/kitchen", 1)]);
    r.read(ReadInput::Select("s1".to_owned()));

    let out = r.s.apply(stopped(orphan));

    assert_ne!(orphan, r.id);
    assert!(!out.changed);
    assert_eq!((r.rows().len(), r.selected()), (1, Some("s1")));
}

#[test]
fn debug_of_the_state_shows_no_message() {
    let r = showing(vec![received(publish("marker/topic", b"marker"), 1)]);

    let shown = format!("{:?}", r.s.read);

    assert!(shown.contains("rows: 1"), "{shown}");
    assert!(!shown.contains("marker"), "{shown}");
}
