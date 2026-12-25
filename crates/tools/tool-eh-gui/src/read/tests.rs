use super::*;
use crate::read::test_support::captured;
use chrono::TimeDelta;
use common_capture::filters::TextFilter;
use common_capture::stats::StatsSnapshot;
use common_gui_capture::bridge::test_support::detached_session;
use common_gui_capture::inspector::{ExportPhase, ExportPicks, FeedbackKind, record_json};
use common_gui_capture::rules;
use common_gui_capture::search::SearchState;
use common_gui_capture::session_log::SESSION_LOG_CAP;
use rune::TextEdit;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

struct Fixture {
    rt: tokio::runtime::Runtime,
    read: ReadState,
}

fn fixture() -> Fixture {
    let mut read = ReadState::default();
    read.start_session(1, Duration::from_secs(1));
    Fixture {
        rt: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
        read,
    }
}

fn paths() -> DataPaths {
    DataPaths::new(".eh-data")
}

impl Fixture {
    fn connected(&self) -> ConnectionState {
        let (session, _) = detached_session(1, self.rt.handle());
        ConnectionState::Connected {
            session,
            partitions: vec!["0".to_owned()],
        }
    }

    fn apply(&mut self, input: ReadInput) -> ReadOutcome {
        let connection = self.connected();
        self.read.apply(input, &connection, paths())
    }

    fn arrive(&mut self, bodies: &[&str]) {
        let start = self.read.list.rows().displayed().len() + self.read.list.rows().incoming_len();
        for (offset, body) in bodies.iter().enumerate() {
            self.read
                .message(captured("0", (start + offset) as i64, body));
        }
    }

    fn arrive_and_flush(&mut self, bodies: &[&str]) {
        self.arrive(bodies);
        self.apply(ReadInput::ListFlush);
    }

    fn search(&mut self, text: &str, regex: bool) -> ReadOutcome {
        self.read.list.search_edit = TextEdit::new(text);
        self.read.list.search_regex = regex;
        self.apply(ReadInput::SearchEdited)
    }
}

fn rebuild_request(out: ReadOutcome) -> RebuildRequest {
    match out.effects.into_iter().next() {
        Some(ReadEffect::RebuildSearch(request)) => request,
        other => panic!("expected a rebuild, got {other:?}"),
    }
}

#[test]
fn the_lists_outcome_reaches_the_app_as_a_read_outcome() {
    let mut f = fixture();
    f.arrive(&["bacon", "eggs"]);

    let flushed = f.apply(ReadInput::ListFlush);
    let request = rebuild_request(f.search("bacon", false));
    let failed = f.apply(ReadInput::SearchRebuilt(Rebuilt {
        generation: request.current,
        matcher: request.matcher.clone(),
        result: Err("boom".to_owned()),
        upto: request.upto,
        follow_up: request.follow_up,
        scanned: request.rows.len(),
        elapsed_ms: 0,
    }));

    assert!(flushed.changed && flushed.rows_landed && flushed.effects.is_empty());
    assert!(failed.changed && !failed.rows_landed);
    assert!(matches!(failed.toasts.as_slice(), [(ToastKind::Danger, _)]));
}

#[test]
fn a_selection_opens_the_inspector_until_it_is_cleared() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b"]);

    f.apply(ReadInput::Move(Step::Up));
    let moved = f.read.inspector.selected.as_ref().unwrap().key_str.clone();
    f.apply(ReadInput::Select("p0-s0".to_owned()));
    let selected = f.read.inspector.selected.as_ref().unwrap().key_str.clone();
    let opened = f.read.inspector.pane.is_open();
    let gone = f.apply(ReadInput::Select("p0-s9".to_owned()));
    f.apply(ReadInput::ClearSelection);

    assert_eq!((moved.as_str(), selected.as_str()), ("p0-s1", "p0-s0"));
    assert!(opened && !gone.changed);
    assert!(f.read.inspector.selected.is_none());
    assert!(!f.read.inspector.pane.is_open());
}

#[test]
fn apply_while_connected_sends_the_rules_to_the_engine() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    f.read.rules.text = TextEdit::new("bacon");

    let out = f.apply(ReadInput::ApplyRules);

    let expected = CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec!["bacon".to_owned()])),
    };
    assert!(matches!(
        out.effects.as_slice(),
        [ReadEffect::UpdateFilters(filters)] if *filters == expected
    ));
    assert_eq!(f.read.rules_applied, expected);
}

#[test]
fn apply_while_disconnected_keeps_the_rules_for_the_next_connect() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    f.read.rules.text = TextEdit::new("bacon");

    let out = f.read.apply(
        ReadInput::ApplyRules,
        &ConnectionState::Disconnected,
        paths(),
    );

    assert!(out.effects.is_empty() && out.changed);
    assert_eq!(rules::rule_count(&f.read.rules_applied), 1);
}

#[test]
fn apply_while_the_session_is_being_prepared_is_refused() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    f.read.rules.text = TextEdit::new("bacon");
    let preparing = ConnectionState::Connecting {
        attempt: 1,
        session: None,
        fatal: None,
    };

    let out = f.read.apply(ReadInput::ApplyRules, &preparing, paths());

    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(f.read.rules_applied, CaptureFilters::default());
    assert!(!rules_editable(&preparing));
}

#[test]
fn apply_while_the_session_is_connecting_sends_the_rules_ahead_of_start() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    f.read.rules.text = TextEdit::new("bacon");
    let (session, _) = detached_session(1, f.rt.handle());
    let connecting = ConnectionState::Connecting {
        attempt: 1,
        session: Some(session),
        fatal: None,
    };

    let out = f.read.apply(ReadInput::ApplyRules, &connecting, paths());

    assert!(matches!(
        out.effects.as_slice(),
        [ReadEffect::UpdateFilters(_)]
    ));
}

#[test]
fn apply_while_stopping_keeps_the_rules_for_the_next_connect() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    f.read.rules.text = TextEdit::new("bacon");
    let (session, _) = detached_session(1, f.rt.handle());

    let out = f.read.apply(
        ReadInput::ApplyRules,
        &ConnectionState::Stopping { session },
        paths(),
    );

    assert!(out.changed && out.effects.is_empty());
    assert_eq!(rules::rule_count(&f.read.rules_applied), 1);
}

#[test]
fn clear_while_the_session_is_being_prepared_keeps_the_draft() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Contains;
    let preparing = ConnectionState::Connecting {
        attempt: 1,
        session: None,
        fatal: None,
    };

    let out = f.read.apply(ReadInput::ClearRules, &preparing, paths());

    assert!(!out.changed);
    assert_eq!(f.read.rules.text_mode, rules::TextMode::Contains);
}

#[test]
fn an_invalid_draft_is_not_applied() {
    let mut f = fixture();
    f.read.rules.text_mode = rules::TextMode::Regex;
    f.read.rules.text = TextEdit::new("(");

    let out = f.apply(ReadInput::ApplyRules);

    assert!(!out.changed && out.effects.is_empty());
}

#[test]
fn clear_applies_no_rules() {
    let mut f = fixture();
    f.read.rules_applied = CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec!["x".to_owned()])),
    };

    let out = f.apply(ReadInput::ClearRules);

    assert!(matches!(
        out.effects.as_slice(),
        [ReadEffect::UpdateFilters(filters)] if *filters == CaptureFilters::default()
    ));
    assert_eq!(f.read.rules.text_mode, rules::TextMode::None);
}

fn stats_at(last_message: Option<DateTime<Utc>>) -> StatsSnapshot {
    StatsSnapshot {
        received: 5,
        last_message_at: last_message,
        started_at: Utc::now() - TimeDelta::minutes(5),
        ..StatsSnapshot::default()
    }
}

#[test]
fn copied_feedback_shows_on_its_message_and_clears_after_its_time() {
    let mut f = fixture();
    f.arrive_and_flush(&["a", "b"]);
    f.apply(ReadInput::Select("p0-s0".to_owned()));
    let now = Utc::now();
    f.apply(ReadInput::Inspector(InspectorInput::Copied {
        kind: FeedbackKind::CopiedBody,
        now,
    }));
    let feedback = f.read.inspector.feedback.clone().unwrap();
    let other = f
        .read
        .list
        .rows()
        .by_key("p0-s1")
        .unwrap()
        .message
        .key
        .clone();

    f.read
        .tick(now + common_gui_rune::notices::FEEDBACK_FOR, true);

    assert!(feedback.shows(
        &f.read.inspector.selected.as_ref().unwrap().key,
        FeedbackKind::CopiedBody
    ));
    assert!(!feedback.shows(&other, FeedbackKind::CopiedBody));
    assert!(f.read.inspector.feedback.is_none());
}

#[test]
fn a_copy_failure_is_a_danger_toast() {
    let mut f = fixture();

    let out = f.apply(ReadInput::Inspector(InspectorInput::CopyFailed(
        "no json".to_owned(),
    )));

    assert!(matches!(out.toasts.as_slice(), [(ToastKind::Danger, text)] if text == "no json"));
}

#[test]
fn copy_as_json_writes_the_message_fields() {
    let json = record_json(&captured("3", 42, "{\"a\":1}")).unwrap();

    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["key"]["partition_id"], "3");
    assert_eq!(value["key"]["sequence_number"], 42);
    assert_eq!(value["body"], "{\"a\":1}");
    assert_eq!(value["body_kind"], "Utf8");
}

fn picking(f: &mut Fixture) -> MessageKey {
    f.arrive_and_flush(&["a"]);
    f.apply(ReadInput::Select("p0-s0".to_owned()));
    f.apply(ReadInput::Inspector(InspectorInput::ExportPressed));
    f.read.inspector.selected.as_ref().unwrap().key.clone()
}

fn answer(key: &MessageKey, answer: Result<Option<PathBuf>, String>) -> ReadInput {
    ReadInput::Inspector(InspectorInput::ExportAnswered {
        owner: 1,
        key: key.clone(),
        answer,
    })
}

#[test]
fn export_pressed_opens_the_dialog_for_the_selection() {
    let mut f = fixture();

    let key = picking(&mut f);

    assert!(
        matches!(&f.read.inspector.export, ExportPhase::Picking { owner: 1, key: k, .. } if *k == key)
    );
}

#[test]
fn a_picked_destination_starts_one_export_with_single_file_options() {
    let mut f = fixture();
    f.read.inspector.format = ExportFormat::Json;
    let key = picking(&mut f);
    let destination = Path::new("out").join("one.json");

    let out = f.apply(answer(&key, Ok(Some(destination.clone()))));

    let [ReadEffect::ExportOne(request)] = out.effects.as_slice() else {
        panic!("expected an export, got {:?}", out.effects);
    };
    assert_eq!(request.destination, destination);
    assert_eq!(request.options.format, ExportFormat::Json);
    assert!(!request.options.skip_already_exported && !request.options.condense_output);
    assert!(f.read.export_running());
}

#[test]
fn a_cancelled_dialog_returns_to_idle() {
    let mut f = fixture();
    let key = picking(&mut f);

    f.apply(answer(&key, Ok(None)));

    assert!(f.read.inspector.export.is_idle());
}

#[test]
fn a_failed_dialog_returns_to_idle_with_a_toast() {
    let mut f = fixture();
    let key = picking(&mut f);

    let out = f.apply(answer(&key, Err("no portal".to_owned())));

    assert!(f.read.inspector.export.is_idle());
    assert_eq!(out.toasts.len(), 1);
}

#[test]
fn an_answer_for_another_message_is_dropped() {
    let mut f = fixture();
    let key = picking(&mut f);
    let other = MessageKey {
        sequence_number: 99,
        ..key.clone()
    };

    let out = f.apply(answer(&other, Ok(Some(PathBuf::from("x.txt")))));

    assert!(out.effects.is_empty());
    assert!(matches!(&f.read.inspector.export, ExportPhase::Picking { key: k, .. } if *k == key));
}

fn running(f: &mut Fixture) -> MessageKey {
    let key = picking(f);
    f.apply(answer(&key, Ok(Some(PathBuf::from("x.txt")))));
    key
}

fn done(owner: u64, key: &MessageKey, result: Result<(), String>) -> ReadInput {
    ReadInput::Inspector(InspectorInput::ExportDone {
        owner,
        key: key.clone(),
        key_str: String::new(),
        picks: ExportPicks::default(),
        result,
        now: Utc::now(),
    })
}

#[test]
fn a_finished_export_shows_exported_on_its_message() {
    let mut f = fixture();
    let key = running(&mut f);

    f.apply(done(1, &key, Ok(())));

    assert!(f.read.inspector.export.is_idle());
    assert!(
        f.read
            .inspector
            .feedback
            .as_ref()
            .unwrap()
            .shows(&key, FeedbackKind::Exported)
    );
}

#[test]
fn a_failed_export_toasts_even_for_another_session() {
    let mut f = fixture();
    let key = running(&mut f);

    let out = f.apply(done(7, &key, Err("disk full".to_owned())));

    assert_eq!(out.toasts.len(), 1);
    assert!(f.read.inspector.feedback.is_none());
    assert!(f.read.export_running());
}

#[test]
fn a_running_export_survives_the_session_ending_and_a_new_one() {
    let mut f = fixture();
    running(&mut f);

    f.read.end_session();
    f.read.start_session(2, Duration::from_secs(1));

    assert!(f.read.export_running());
}

#[test]
fn an_open_dialog_is_dropped_when_the_session_ends() {
    let mut f = fixture();
    picking(&mut f);

    f.read.end_session();

    assert!(f.read.inspector.export.is_idle());
}

#[test]
fn a_file_picked_after_the_session_ended_is_not_written_and_says_so() {
    let mut f = fixture();
    let key = picking(&mut f);
    f.read.end_session();

    let out = f.apply(answer(&key, Ok(Some(PathBuf::from("x.txt")))));

    assert!(out.effects.is_empty());
    assert!(matches!(out.toasts.as_slice(), [(ToastKind::Info, _)]));
}

#[test]
fn an_ended_session_clears_its_live_numbers() {
    let mut f = fixture();
    let now = Utc::now();
    f.read.live.delivered(now, Some(stats_at(Some(now))));
    f.read.tick(now, true);
    f.read.live.feed_stale = true;

    f.read.end_session();

    assert!(f.read.live.stats.is_none() && f.read.live.shown.is_none());
    assert!(!f.read.live.feed_stale && f.read.live.last_delivery_at.is_none());
}

fn log_error(read: &mut ReadState, text: &str, popover_open: bool) {
    read.log.log(
        Utc::now(),
        LogKind::Error,
        Some("2".to_owned()),
        text.to_owned(),
        popover_open,
    );
}

#[test]
fn the_session_log_caps_and_counts_unseen_lines_while_its_popover_is_closed() {
    let mut f = fixture();
    for index in 0..SESSION_LOG_CAP + 5 {
        log_error(&mut f.read, &index.to_string(), false);
    }
    log_error(&mut f.read, "seen", true);

    assert_eq!(f.read.log.lines().len(), SESSION_LOG_CAP);
    assert_eq!(f.read.log.lines().next().unwrap().text, "6");
    assert_eq!(f.read.log.unseen(), SESSION_LOG_CAP + 5);
    f.read.log.seen();
    assert_eq!(f.read.log.unseen(), 0);
}

#[test]
fn log_ids_increase_past_the_cap_and_across_a_new_session() {
    let mut f = fixture();
    for index in 0..SESSION_LOG_CAP + 2 {
        log_error(&mut f.read, &index.to_string(), false);
    }
    let before: Vec<u64> = f.read.log.lines().map(|line| line.id).collect();
    f.read.start_session(2, Duration::from_secs(1));
    log_error(&mut f.read, "next session", false);

    assert!(before.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(before.last(), Some(&((SESSION_LOG_CAP + 1) as u64)));
    let after = f.read.log.lines().next_back().unwrap().id;
    assert!(
        before.iter().all(|id| *id < after),
        "{after} after {before:?}"
    );
}

#[test]
fn a_new_session_clears_the_list_and_keeps_the_rules_and_generation() {
    let mut f = fixture();
    f.arrive_and_flush(&["bacon"]);
    f.search("bacon", false);
    log_error(&mut f.read, "x", false);
    f.read.rules_applied = CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec!["bacon".to_owned()])),
    };
    let generation = f.read.list.generation().load(Ordering::Acquire);

    f.read.start_session(2, Duration::from_secs(3));

    assert!(f.read.list.rows().displayed().is_empty());
    assert!(matches!(f.read.list.search(), SearchState::Off));
    assert_eq!(f.read.log.lines().len(), 0);
    assert_eq!(rules::rule_count(&f.read.rules_applied), 1);
    assert!(f.read.list.generation().load(Ordering::Acquire) > generation);
    assert_eq!(f.read.live.feedback_interval, Duration::from_secs(3));
}

#[test]
fn an_ended_session_drops_its_rows_and_keeps_its_log() {
    let mut f = fixture();
    f.arrive_and_flush(&["a"]);
    f.apply(ReadInput::Select("p0-s0".to_owned()));
    f.read.list.search_edit = TextEdit::new("a");
    log_error(&mut f.read, "x", false);

    f.read.end_session();

    assert!(f.read.list.rows().displayed().is_empty());
    assert!(f.read.inspector.selected.is_none());
    assert!(f.read.list.search_edit.text.is_empty());
    assert_eq!(f.read.log.lines().len(), 1);
}
