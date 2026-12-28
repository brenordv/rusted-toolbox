//! The Read section in the real view: the list, the quick search, the inspector, the rules, and
//! the statistics strip.

use super::builders::{
    answered, at, broker_up, containing, delivery_with, message, publish, received, state,
    stats_of, stopped,
};
use super::scenes::{
    connected, inspecting, live_list, long_error, longest_counted_topic, longest_topic, reading,
    session, topics_open,
};
use super::services::ServiceCall;
use super::{Harness, shared};
use crate::read::{InspectorInput, RULES_SPEC, ReadInput};
use crate::state::{AppState, Input};
use crate::views::{DISCONNECT_KEY, PILL_KEY, READ_METADATA_KEY, REFUSED_KEY, TOPICS_SCROLL_KEY};
use chrono::TimeDelta;
use common_capture::filters::{CaptureFilters, TextFilter};
use common_capture_store::export::ExportFormat;
use common_gui_capture::inspector::ExportPicks;
use common_gui_capture::list::ROW_CAP;
use common_gui_capture::rules::{RulesForm, TextMode};
use common_gui_capture::views::search::SEARCH_KEY;
use common_gui_rune::tokens::{
    COLUMN_ICON, COLUMN_SIZE, COLUMN_TIME, LIST_ROW_HEIGHT, SELECTION_INSET, SPACE_SM,
    TOOLTIP_MAX_CHARS, WORKSPACE_MIN, WORKSPACE_SIZE,
};
use common_utils::string_utils::error_preview;
use mqtt_core::link::IncomingPublish;
use mqtt_core::session::SessionCommand;
use rstest::rstest;
use rune::{ElementInfo, FileDialogKind, Key, Runtime, TextEdit};
use std::path::Path;

/// The row of the message whose topic is the longest one.
fn longest_row() -> String {
    format!("s{}", i64::MAX)
}

/// The elements right inside the one at `path`.
pub(super) fn children_of(rt: &Runtime<AppState>, path: &str) -> Vec<ElementInfo> {
    let inside = format!("{path}/");
    rt.elements()
        .into_iter()
        .filter(|element| {
            !element.exiting
                && element
                    .path
                    .strip_prefix(&inside)
                    .is_some_and(|rest| !rest.contains('/'))
        })
        .collect()
}

/// The cells of the row keyed `key`, from left to right, and the box around them.
pub(super) fn row_cells(h: &Harness, key: &str) -> (ElementInfo, Vec<ElementInfo>) {
    let row = shared::element(&h.rt, key);
    let interior = children_of(&h.rt, &row.path).remove(0);
    let cells = children_of(&h.rt, &interior.path);
    (interior, cells)
}

/// The first element inside `outer` that draws text.
pub(super) fn text_in(h: &Harness, outer: &ElementInfo) -> ElementInfo {
    let inside = format!("{}/", outer.path);
    h.rt.elements()
        .into_iter()
        .find(|element| element.path.starts_with(&inside) && element.text.is_some())
        .unwrap_or_else(|| panic!("no text in {}", outer.path))
}

/// Whether `inner` lies between the left and the right edge of `outer`.
fn within_the_width(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.5 && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
}

fn texts(h: &Harness, needle: &str) -> usize {
    h.rt.elements()
        .iter()
        .filter(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.contains(needle))
        })
        .count()
}

// A session, start to finish.

#[test]
fn a_search_from_the_list_finds_a_message_and_its_body_goes_to_the_clipboard() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    let (id, _commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    let events = (1..=30)
        .map(|n| {
            let room = if n % 10 == 0 { "office" } else { "kitchen" };
            let body = format!("reading {n}");
            received(publish(&format!("home/{room}"), body.as_bytes()), n)
        })
        .collect();
    h.rows_land(id, events);
    h.focus("message-list");

    h.mod_f();
    let searching = shared::focus_is_inside(&h.rt, SEARCH_KEY);
    h.type_into(SEARCH_KEY, "office");
    h.answer_search();
    let left = h.state().read.list.len();
    h.focus("message-list");
    h.key(Key::Home);
    h.key(Key::Down);
    h.key(Key::Down);
    h.press("copy-body");

    assert!(searching);
    assert_eq!(left, 3);
    assert!(h.has_text("home/office"));
    assert!(h.has_text(" · #30"));
    assert_eq!(h.clipboard_text().as_deref(), Some("reading 30"));
}

#[test]
fn the_first_row_replaces_the_waiting_state_and_the_sessions_end_the_rows() {
    let (mut h, id) = reading(WORKSPACE_SIZE, Vec::new());
    let waiting = (h.has_key("waiting"), h.has_key("message-list"));

    h.rows_land(id, vec![message("home/kitchen", 1)]);
    let listed = (h.has_key("waiting"), h.has_key("s1"));
    h.press("s1");
    let inspected = h.has_key("inspector-title");
    h.deliver(stopped(id));

    assert_eq!(waiting, (true, false));
    assert_eq!(listed, (false, true));
    assert!(inspected && !h.has_key("inspector-title"));
    assert!(!h.has_key("s1") && h.has_key("empty-connect"));
}

#[rstest]
#[case::one(1, "The broker refused 1 topic filter; see the session log.")]
#[case::two(2, "The broker refused 2 topic filters; see the session log.")]
fn a_refused_filter_stays_said_between_the_strip_and_the_list(
    #[case] refused: usize,
    #[case] caption: &str,
) {
    let (mut h, id, _commands) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0), answered(1, refused)]);

    h.rows_land(id, vec![message("home/kitchen", 1)]);

    let [_, y, _, height] = shared::rect(&h.rt, REFUSED_KEY);
    let strip = shared::bottom(&h.rt, "stats-strip");
    let list = shared::rect(&h.rt, "message-list");
    assert_eq!(texts(&h, caption), 1);
    assert!(h.has_key("s1"));
    assert!(strip <= y + 0.5 && y + height <= list[1] + 0.5);
}

#[test]
fn past_the_cap_one_caption_says_where_the_older_messages_are() {
    const CAPTION: &str = "Showing the latest 5,000. Older messages are in the archive.";
    let rows = |range: std::ops::RangeInclusive<i64>| {
        range
            .map(|n| message("home/kitchen", n))
            .collect::<Vec<_>>()
    };
    let cap = ROW_CAP as i64;
    let (mut h, id) = reading(WORKSPACE_SIZE, rows(1..=cap));
    let full = texts(&h, CAPTION);

    h.rows_land(id, rows(cap + 1..=cap + 1));
    let past = texts(&h, CAPTION);
    h.rows_land(id, rows(cap + 2..=cap + 3));

    assert_eq!((full, past, texts(&h, CAPTION)), (0, 1, 1));
}

#[test]
fn a_session_that_stops_reporting_turns_the_pill_to_a_warning() {
    let (mut h, id) = reading(WORKSPACE_SIZE, Vec::new());
    h.deliver(delivery_with(id, Vec::new(), Some(stats_of([]))));
    h.deliver(Input::Tick(at()));
    let reporting = h.name_of(PILL_KEY);

    h.deliver(Input::Tick(at() + TimeDelta::seconds(10)));

    assert_eq!(
        reporting.as_deref(),
        Some("Connection: Connected · 1 topic filter")
    );
    assert_eq!(
        h.name_of(PILL_KEY).as_deref(),
        Some("Connection: Not receiving updates")
    );
}

// The quick search.

#[test]
fn an_invalid_pattern_says_so_under_the_field_and_keeps_the_rows() {
    let (mut h, _) = reading(WORKSPACE_MIN, vec![message("home/kitchen", 1)]);
    h.press("s1");
    h.press_named("read-live", "Regular expression");
    h.take_calls();

    h.type_into(SEARCH_KEY, "kit(");

    let error = h.state().read.list.search_error.clone().unwrap();
    let shown = error_preview(&error).shown;
    let line =
        h.rt.elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(shown.as_str()))
            .unwrap();
    assert!(within_the_width(
        line.rect,
        shared::rect(&h.rt, "read-live")
    ));
    assert!(line.rect[1] >= shared::bottom(&h.rt, SEARCH_KEY));
    assert!(line.rect[1] + line.rect[3] <= shared::rect(&h.rt, "message-list")[1]);
    assert!(shared::focus_is_inside(&h.rt, SEARCH_KEY));
    assert!(h.has_key("s1"));
    assert!(h.take_calls().is_empty());
}

#[test]
fn a_search_before_the_first_message_shows_an_empty_list_and_not_the_waiting_state() {
    let (mut h, _) = reading(WORKSPACE_SIZE, Vec::new());
    let waiting = h.has_key("waiting");

    h.type_into(SEARCH_KEY, "kitchen");
    h.answer_search();

    assert!(waiting && !h.has_key("waiting"));
    assert!(h.has_key("message-list"));
}

#[rstest]
#[case::beside_the_field(WORKSPACE_SIZE, false)]
#[case::under_the_field_when_narrow(WORKSPACE_MIN, true)]
fn the_count_of_matching_rows_stays_inside_the_pane(#[case] size: (f32, f32), #[case] under: bool) {
    let rows = (1..=1_200).map(|n| message("home/kitchen", n)).collect();
    let (mut h, _) = reading(size, rows);
    h.press("s1200");
    h.type_into(SEARCH_KEY, "kitchen");
    h.answer_search();

    let count =
        h.rt.elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some("1,200 of 1,200"))
            .unwrap();
    assert!(within_the_width(
        count.rect,
        shared::rect(&h.rt, "read-live")
    ));
    assert_eq!(
        count.rect[1] >= shared::bottom(&h.rt, SEARCH_KEY),
        under,
        "{count:?}"
    );
}

#[test]
fn return_in_the_quick_search_applies_no_rules() {
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![message("home/kitchen", 1)]);
    h.rt.state.read.rules.text_mode = TextMode::Contains;
    h.rt.state.read.rules.text = TextEdit::new("bacon");
    h.rt.invalidate();
    shared::settle(&mut h.rt);
    h.type_into(SEARCH_KEY, "kitchen");
    h.answer_search();

    h.key(Key::Enter);

    let applicable = !shared::is_disabled(&h.rt, "apply-rules");
    let calls = h.take_calls();
    assert!(applicable, "Apply rules had nothing to apply");
    assert!(calls.is_empty(), "{calls:?}");
    assert_eq!(h.state().read.rules_applied, CaptureFilters::default());
}

#[test]
fn mod_f_in_the_quick_search_keeps_focus_and_its_text_there() {
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![message("home/kitchen", 1)]);
    h.type_into(SEARCH_KEY, "kitchen");

    h.mod_f();

    assert!(shared::focus_is_inside(&h.rt, SEARCH_KEY));
    assert_eq!(h.state().read.list.search_edit.text, "kitchen");
}

#[test]
fn mod_f_with_no_quick_search_on_screen_moves_no_focus_then_or_later() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.focus("connect");

    h.mod_f();
    let kept = h.focused();
    let (id, _commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0)]);

    assert_eq!(kept.as_deref(), Some("connect"));
    assert!(h.has_key(SEARCH_KEY));
    assert!(!shared::focus_is_inside(&h.rt, SEARCH_KEY));
}

// The rules.

#[test]
fn rules_typed_in_the_sidebar_reach_the_session_and_clear_takes_them_back() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    let (id, mut commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0)]);
    h.take_calls();
    h.press("text-mode-trigger");
    h.press_named("text-mode-content", "Contains");
    let field =
        h.rt.elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some("Keywords or pattern"))
            .and_then(|element| element.key)
            .unwrap();
    h.type_into(&field, " bacon , eggs");

    h.press("apply-rules");
    let applied = h.take_calls();
    let sent = commands.try_recv();
    let count = h.name_of("read-rules-count");
    h.press("clear-rules");

    let rules = CaptureFilters {
        time: None,
        text: Some(TextFilter::Contains(vec![
            "bacon".to_owned(),
            "eggs".to_owned(),
        ])),
    };
    assert!(
        matches!(applied.as_slice(), [ServiceCall::UpdateFilters { session, filters }]
            if *session == id && *filters == rules),
        "{applied:?}"
    );
    assert!(matches!(sent, Ok(SessionCommand::UpdateFilters(filters)) if filters == rules));
    assert_eq!(count.as_deref(), Some("1 rule applied"));
    assert_eq!(
        h.name_of("read-rules-count").as_deref(),
        Some("0 rules applied")
    );
}

#[test]
fn a_second_space_on_apply_rules_keeps_the_applied_rules_and_the_focus() {
    let mut s = state();
    s.read.rules = RulesForm::from_filters(RULES_SPEC, &containing(&["eggs"]));
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    h.focus("apply-rules");

    let after_each_space = [(); 2].map(|()| {
        h.key(Key::Text(" ".to_owned()));
        (
            h.name_of("read-rules-count"),
            shared::is_disabled(&h.rt, "apply-rules"),
            h.focused(),
        )
    });

    let kept = (
        Some("1 rule applied".to_owned()),
        true,
        Some("apply-rules".to_owned()),
    );
    assert_eq!(after_each_space, [kept.clone(), kept]);
}

#[test]
fn tab_passes_apply_rules_while_no_rule_is_typed_or_applied() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);

    let stops: Vec<_> = (0..30)
        .filter_map(|_| {
            h.key(Key::Tab);
            h.focused()
        })
        .collect();

    let reached = |key: &str| stops.iter().any(|stop| stop == key);
    assert!(
        reached("text-mode-trigger") && !reached("apply-rules"),
        "{stops:?}"
    );
}

#[test]
fn the_sidebar_says_where_rules_go_and_locks_them_while_the_session_is_prepared() {
    const NEXT: &str = "Rules apply when you connect.";
    const LOCKED: &str = "Rules can change once connected.";
    let mut s = state();
    s.read.rules_applied = containing(&["bacon"]);
    s.read.rules = RulesForm::from_filters(RULES_SPEC, &containing(&["eggs"]));
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    let shown = |h: &Harness| {
        let disabled = ["apply-rules", "clear-rules"].map(|key| shared::is_disabled(&h.rt, key));
        (disabled, [NEXT, LOCKED].map(|note| h.has_text(note)))
    };

    let disconnected = shown(&h);
    h.deliver(Input::ConnectPressed);
    let preparing = shown(&h);
    let _session = h.session_ready();

    assert_eq!(disconnected, ([false, false], [true, false]));
    assert_eq!(preparing, ([true, true], [false, true]));
    assert_eq!(shown(&h), ([false, false], [false, false]));
}

// The inspector.

#[test]
fn a_payload_that_is_not_text_shows_its_received_size_and_where_its_bytes_are() {
    let (mut h, _) = reading(
        WORKSPACE_SIZE,
        vec![
            received(publish("home/kitchen", b"on"), 1),
            received(publish("home/door", b"\xff\xfeopen"), 2),
        ],
    );
    let size = text_in(&h, &row_cells(&h, "s2").1[4]).text;

    h.press("s1");
    let text_body = h.has_text("The original bytes are in");
    h.press("s2");
    h.press("copy-json");

    assert_eq!(size.as_deref(), Some("6 bytes"));
    assert!(!text_body);
    assert!(h.has_text("Not valid UTF-8; shown with replacements"));
    assert!(h.has_text(
        "The original bytes are in Copy as JSON and in json exports with metadata (base64)."
    ));
    assert!(h.clipboard_text().unwrap().contains("//5vcGVu"));
}

#[test]
fn the_inspector_shows_what_the_broker_sent_with_the_message() {
    let (mut h, _) = reading(
        WORKSPACE_SIZE,
        vec![received(
            IncomingPublish {
                qos: mqtt_core::connection::Qos::ExactlyOnce,
                retain: true,
                dup: true,
                ..publish("home/kitchen", b"on")
            },
            42,
        )],
    );

    h.press("s42");

    assert!(h.has_text("Received 2026-05-04 10:00:00.000 UTC · "));
    let row = |label: &str, value: &str| {
        let texts: Vec<String> = h.rt.elements().into_iter().filter_map(|e| e.text).collect();
        texts
            .iter()
            .position(|text| text == label)
            .is_some_and(|at| texts[at + 1] == value)
    };
    for (label, value) in [
        ("Sequence", "42"),
        ("Retained", "Yes"),
        ("Redelivered", "Yes"),
    ] {
        assert!(row(label, value), "{label} is not {value}");
    }
}

#[test]
fn an_export_is_offered_a_name_without_the_topic_and_writes_what_was_picked() {
    let (mut h, id) = reading(WORKSPACE_SIZE, vec![message("home/kitchen", 42)]);
    h.press("s42");
    h.rt.state.read.inspector.format = ExportFormat::Json;
    h.press(READ_METADATA_KEY);

    h.press("export-message");
    let offered =
        h.rt.file_dialog()
            .and_then(|(_, options)| options.file_name.clone());
    h.answer_dialog(FileDialogKind::Save, Some(Path::new("exports/one.json")));
    let calls = h.take_calls();
    let exporting = h.state().read.export_running();
    h.deliver(Input::Read(ReadInput::Inspector(
        InspectorInput::ExportDone {
            owner: id,
            key: ("home/kitchen".to_owned(), 42),
            key_str: "s42".to_owned(),
            picks: ExportPicks::default(),
            result: Err(long_error()),
            now: at(),
        },
    )));

    assert_eq!(offered.as_deref(), Some("2026-05-04T10-00-00-000Z-42.json"));
    let [ServiceCall::ExportOne(request)] = calls.as_slice() else {
        panic!("expected one ExportOne, got {calls:?}");
    };
    assert_eq!(request.destination, Path::new("exports/one.json"));
    assert_eq!(request.options.format, ExportFormat::Json);
    assert!(!request.options.include_metadata);
    assert!(exporting);
    assert!(h.has_text("Could not export the message: the broker sent an answer"));
    assert!(!h.has_text(long_error().trim_end()));
}

// The longest topic.

#[test]
fn the_longest_topic_stays_inside_its_cell_the_title_and_the_popover() {
    let mut h = inspecting(WORKSPACE_MIN);
    let (_, cells) = row_cells(&h, &longest_row());
    let in_the_list = text_in(&h, &cells[1]).rect;
    let title = shared::element(&h.rt, "inspector-title");
    let parts: Vec<ElementInfo> = {
        let inside = format!("{}/", title.path);
        h.rt.elements()
            .into_iter()
            .filter(|element| element.path.starts_with(&inside) && element.text.is_some())
            .collect()
    };
    let content = shared::rect(&h.rt, "content");
    let close = shared::rect(&h.rt, "inspector-close");

    h.press("stat-received");
    let popover = shared::rect(&h.rt, TOPICS_SCROLL_KEY);
    let row = shared::element(&h.rt, "topic-0");

    assert!(within_the_width(in_the_list, cells[1].rect));
    let tail = parts.last().unwrap();
    assert_eq!(tail.text, Some(format!(" · #{}", i64::MAX)));
    assert!(tail.rect[2] > 0.0 && tail.rect[0] + tail.rect[2] <= close[0] + 0.5);
    assert!(
        parts
            .iter()
            .all(|part| part.rect[0] >= content[0] + content[2]),
        "{parts:?}"
    );
    assert!(within_the_width(row.rect, popover));
    let columns = children_of(&h.rt, &row.path);
    assert_eq!(columns.len(), 2);
    assert!(columns.iter().all(|c| within_the_width(c.rect, row.rect)));
    assert!(columns[0].rect[0] + columns[0].rect[2] <= columns[1].rect[0]);
    assert_eq!(columns[1].text.as_deref(), Some("987,654,321"));
    assert_eq!(columns[0].text, Some(longest_counted_topic()));
}

#[test]
fn only_a_cut_topic_has_a_tooltip_and_it_stops_at_500_characters() {
    let (mut h, _) = reading(
        WORKSPACE_MIN,
        vec![message("home/a", 1), message(&longest_topic(), 2)],
    );
    let topic = |h: &Harness, key: &str| text_in(h, &row_cells(h, key).1[1]).rect;
    let (short, long) = (topic(&h, "s1"), topic(&h, "s2"));

    let short = shared::tooltip_over(&mut h.rt, short);
    let long = shared::tooltip_over(&mut h.rt, long).map(|(text, _)| text);

    assert!(short.is_none(), "{short:?}");
    let shown = long.unwrap().replace('\u{200B}', "");
    assert_eq!(shown.chars().count(), TOOLTIP_MAX_CHARS);
    assert!(shown.starts_with("site/hall/line/"));
}

// Layout.

#[rstest]
#[case::smallest(WORKSPACE_MIN, &[COLUMN_TIME, 104.0, 40.0, COLUMN_ICON, COLUMN_SIZE])]
#[case::default_size(WORKSPACE_SIZE, &[COLUMN_TIME, 145.6, 40.0, COLUMN_ICON, COLUMN_SIZE, 218.4])]
fn with_the_inspector_open_every_column_keeps_its_width_inside_the_row(
    #[case] size: (f32, f32),
    #[case] widths: &[f32],
) {
    let h = inspecting(size);

    let (interior, cells) = row_cells(&h, &longest_row());

    let content = shared::rect(&h.rt, "content");
    assert!((interior.rect[2] - (content[2] - 2.0 * SELECTION_INSET)).abs() < 0.5);
    assert_eq!(cells.len(), widths.len());
    for (at, (cell, expected)) in cells.iter().zip(widths).enumerate() {
        assert!(
            (cell.rect[2] - expected).abs() < 0.05,
            "column {at} is {} wide, not {expected}",
            cell.rect[2]
        );
        assert!(within_the_width(cell.rect, interior.rect), "column {at}");
    }
}

#[test]
fn at_the_smallest_window_the_list_keeps_a_row_and_nothing_around_it_scrolls() {
    let h = inspecting(WORKSPACE_MIN);

    let past = shared::past_the_window(&h.rt, WORKSPACE_MIN);
    let list = shared::rect(&h.rt, "read-list");

    assert!(past.is_empty(), "{past:#?}");
    assert!(list[3] >= LIST_ROW_HEIGHT, "the list is {} high", list[3]);
    assert!(shared::bottom(&h.rt, "read-list") <= WORKSPACE_MIN.1 + 0.5);
}

#[test]
fn the_tallest_read_rules_leave_apply_and_clear_in_the_smallest_window() {
    let mut s = state();
    s.read.rules.text_mode = TextMode::Regex;
    s.read.rules.text.replace_text("order-(north|south");
    let h = Harness::new(s, WORKSPACE_MIN);

    for key in ["apply-rules", "clear-rules"] {
        let button = shared::element(&h.rt, key);
        assert!(button.visible[3] + 0.5 >= button.rect[3], "{button:?}");
        assert!(shared::bottom(&h.rt, key) <= WORKSPACE_MIN.1, "{key}");
    }
}

#[test]
fn at_the_smallest_window_every_caption_over_the_list_leaves_it_a_row() {
    let last = ROW_CAP as i64 + 1;
    let rows = (1..=last).map(|n| message("home/kitchen", n)).collect();
    let (mut h, id) = reading(WORKSPACE_MIN, rows);
    h.session_events(id, vec![answered(1, 2)]);
    h.press(&format!("s{last}"));
    h.type_into(SEARCH_KEY, "kitchen");
    h.answer_search();
    h.press_named("read-live", "Regular expression");

    h.type_into(SEARCH_KEY, &"(".repeat(200));

    let list = shared::rect(&h.rt, "read-list");
    assert!(h.has_key(REFUSED_KEY));
    assert!(h.has_text("5,000 of 5,000"));
    assert!(h.has_text("Older messages are in the archive."));
    assert!(h.has_text("Invalid regular expression"));
    assert!(list[3] >= LIST_ROW_HEIGHT, "the list is {} high", list[3]);
    assert!(shared::bottom(&h.rt, "read-list") <= WORKSPACE_MIN.1 + 0.5);
}

#[rstest]
#[case::smallest(WORKSPACE_MIN)]
#[case::default_size(WORKSPACE_SIZE)]
fn the_first_tiles_stand_a_small_space_apart(#[case] size: (f32, f32)) {
    let h = connected(size);

    let tiles = ["stat-received", "stat-rate", "stat-stored"].map(|key| shared::rect(&h.rt, key));

    for pair in tiles.windows(2) {
        let gap = pair[1][0] - (pair[0][0] + pair[0][2]);
        assert!((gap - SPACE_SM).abs() < 0.5, "{gap} between {pair:?}");
    }
}

// The topics popover and the statistics.

#[test]
fn the_popover_lists_the_largest_topics_and_folds_the_rest() {
    let h = topics_open(WORKSPACE_SIZE);
    let tree = h.a11y();

    let rows = shared::a11y_nodes(&tree)
        .into_iter()
        .filter_map(|node| node["key"].as_str())
        .filter(|key| {
            key.strip_prefix("topic-")
                .is_some_and(|n| n.parse::<usize>().is_ok())
        })
        .count();
    let others = h.name_of("other-topics").unwrap();

    let stats = h.state().read.live.shown.as_ref().unwrap();
    let named = 987_654_321 + (581..600).map(|n| 123_456 + n).sum::<u64>();
    let rest = common_utils::string_utils::format_thousands(stats.stats.received - named);
    assert_eq!(rows, 20);
    assert_eq!(others, format!("Other topics: {rest}"));
    assert!(h.has_text("Received per topic"));
    assert_eq!(
        h.name_of("topic-1").as_deref(),
        Some("site/line/599: 124,055")
    );
}

#[test]
fn the_popover_of_a_session_with_no_message_says_so() {
    let mut h = connected(WORKSPACE_SIZE);

    h.press("stat-received");

    assert!(h.has_text("No messages yet."));
}

#[test]
fn a_press_outside_the_popover_closes_it() {
    let mut h = topics_open(WORKSPACE_SIZE);

    h.press(DISCONNECT_KEY);

    assert!(!h.state().read.topics_open);
}

#[test]
fn the_popover_opens_and_closes_from_the_keyboard() {
    let mut h = live_list(WORKSPACE_SIZE);
    h.focus("stat-received");

    h.key(Key::Text(" ".into()));
    let open = h.state().read.topics_open;
    let focused = h.focused();
    h.key(Key::Escape);

    assert!(open);
    assert!(!h.state().read.topics_open, "focus was on {focused:?}");
    assert_eq!(h.focused().as_deref(), Some("stat-received"));
}

#[test]
fn a_window_that_fell_behind_says_how_many_rows_it_skipped() {
    let up_to_date = connected(WORKSPACE_SIZE);

    let behind = live_list(WORKSPACE_SIZE);

    assert!(!up_to_date.has_key("stat-ui-dropped"));
    assert_eq!(
        behind.name_of("stat-ui-dropped").as_deref(),
        Some("UI dropped 12,345")
    );
}

#[test]
fn the_count_of_skipped_rows_has_the_warning_color() {
    let behind = live_list(WORKSPACE_SIZE);

    let color = shared::number_color(&behind.rt, "stat-ui-dropped-value");

    assert_eq!(color, behind.state().theme.kit(true).c.warning.fg);
}

// Assistive technology.

#[test]
fn rows_columns_tiles_and_the_rule_count_say_what_they_are() {
    let (mut h, id) = reading(
        WORKSPACE_SIZE,
        vec![
            message("home/kitchen", 1),
            received(
                IncomingPublish {
                    retain: true,
                    ..publish("home/hall", b"on")
                },
                2,
            ),
        ],
    );
    h.deliver(delivery_with(
        id,
        Vec::new(),
        Some(stats_of([("home/kitchen".to_owned(), 1_234)])),
    ));
    h.deliver(Input::Tick(at()));
    let pin =
        h.rt.elements()
            .into_iter()
            .find(|element| element.label.as_deref() == Some("Retained"))
            .unwrap();

    let tooltip = shared::tooltip_over(&mut h.rt, pin.rect).map(|(text, _)| text);

    let names = [
        "s1",
        "s2",
        "stat-received",
        "stat-rate",
        "stat-stored",
        "stat-filtered",
        "stat-peak",
        "stat-last",
        "stat-elapsed",
        "stat-topics",
        "read-rules-count",
    ]
    .map(|key| h.name_of(key).unwrap_or_default());
    assert_eq!(
        names,
        [
            "Topic home/kitchen, sequence 1, received 10:00:00.000, QoS 0",
            "Topic home/hall, sequence 2, received 10:00:00.000, QoS 0, retained",
            "Received 1,234",
            "Rate 0.0/s",
            "Stored 1,234",
            "Filtered out 0",
            "Peak rate 0.0/s",
            "Last message None yet",
            "Elapsed 0s",
            "Topics 1",
            "0 rules applied",
        ]
    );
    assert_eq!(tooltip.as_deref(), Some("Retained"));
}

#[test]
fn a_rows_name_stops_early_in_a_long_topic() {
    let h = live_list(WORKSPACE_SIZE);

    let name = h.name_of(&longest_row()).unwrap();

    let topic: String = longest_topic().chars().take(200).collect();
    assert!(
        name.starts_with(&format!("Topic {topic}, sequence")),
        "{} characters",
        name.chars().count()
    );
}
