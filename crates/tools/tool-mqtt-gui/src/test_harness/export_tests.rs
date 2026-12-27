//! The Export section: the search form with its Topic filter, the results, the inspector, and the
//! export of every match.

use super::builders::{archived, at, state};
use super::scenes::{
    SEARCHED_TOPIC, cursor, export_section, long_error, searched, wheel_to_the_end,
};
use super::services::ServiceCall;
use super::{Harness, shared};
use crate::archive::{ArchiveInput, BulkRequest};
use crate::state::{AppState, Input, ListSection, Section};
use crate::views::{
    BULK_METADATA_KEY, CONDENSE_KEY, EXPORT_METADATA_KEY, LOCAL_TIME_KEY, SKIP_EXPORTED_KEY,
    TOPIC_FILTER_KEY,
};
use chrono::TimeDelta;
use common_capture_store::export::{ExportFormat, ExportOutcome};
use common_gui_capture::list::RowSource;
use common_gui_capture::rules::{TextMode, TimeMode, stamp};
use common_gui_capture::views::inspector::CSV_CAPTION;
use common_gui_rune::tokens::{SPACE_LG, WORKSPACE_MIN, WORKSPACE_SIZE};
use mqtt_core::connection::Qos;
use mqtt_core::link::IncomingPublish;
use mqtt_core::models::ReceivedMessage;
use rstest::rstest;
use rune::{FileDialogKind, Key};
use std::path::Path;
use std::sync::atomic::Ordering;

const SEARCH_BUTTON: &str = "archive-search-button";
const CLEAR_BUTTON: &str = "archive-clear";
const SIDEBAR_SCROLL: &str = "archive-search-scroll";
const RESULTS: &str = "archive-list";
const TOPIC_ISSUE: &str = "The topic filter has a misplaced wildcard";

/// The bulk export the services were last asked for.
fn bulk_asked(h: &mut Harness) -> BulkRequest {
    let calls = h.take_calls();
    let shown = format!("{calls:?}");
    let asked = calls.into_iter().find_map(|call| match call {
        ServiceCall::BulkExport(request) => Some(request),
        _ => None,
    });
    asked.unwrap_or_else(|| panic!("nothing was exported: {shown}"))
}

fn bulk_ends(h: &mut Harness, export: u64, result: Result<ExportOutcome, String>) {
    h.deliver(Input::Archive(ArchiveInput::BulkDone {
        export,
        elapsed_ms: 1,
        result,
    }));
}

#[test]
fn a_search_by_topic_loads_page_after_page_and_exports_every_match() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/+/temperature");
    h.press(SEARCH_BUTTON);
    let searching = h.has_text("Searching the archive");
    let first = (1..=300).map(|n| archived(SEARCHED_TOPIC, n)).collect();
    let request = h.answer_archive(first, Some(cursor()));
    let asked_early = h.take_calls().len();
    let loaded = h.has_text("300 loaded");
    let at_the_top = shared::element(&h.rt, "s1").visible[3] > 0.0;

    wheel_to_the_end(&mut h, RESULTS);
    let more = (301..=320).map(|n| archived(SEARCHED_TOPIC, n)).collect();
    let next = h.answer_archive(more, None);
    let all = h.has_text("320 matches");
    let still_in_view = h.has_key("s300");
    h.press("bulk-options");
    let options = h.has_text("Export options");
    h.key(Key::Escape);
    h.press("bulk-export");
    let bulk = bulk_asked(&mut h);
    bulk_ends(
        &mut h,
        bulk.export,
        Ok(ExportOutcome {
            exported: 320,
            ..ExportOutcome::default()
        }),
    );

    assert!(searching && loaded && at_the_top && all);
    assert_eq!(asked_early, 0, "a list that follows its tail asks at once");
    assert!(request.query.after.is_none() && next.query.after.is_some());
    assert!(still_in_view, "the new page moved the list");
    assert!(options && h.state().archive.count() == 320);
    assert!(h.has_text("Exported 320 · Skipped 0 · Failed 0"));
    for request in [&request.also, &next.also, &bulk.also] {
        let also = request.as_ref().unwrap();
        assert!(also(&archived(SEARCHED_TOPIC, 1)));
        assert!(!also(&archived("home/kitchen/humidity", 1)));
    }
}

// The search form.

#[test]
fn the_section_says_what_a_search_finds_and_that_it_works_offline() {
    let h = export_section(WORKSPACE_SIZE);

    for text in [
        "Find archived messages by receive time, text, topic, or a mix.",
        "Works without a connection.",
        "Search the archive",
        "Pick a time window, text, or a topic filter and press Search.",
    ] {
        assert!(h.has_text(text), "{text} does not show");
    }
    let tree = h.a11y();
    let filter = shared::a11y_nodes(&tree)
        .into_iter()
        .find(|node| node["name"] == "Topic filter")
        .unwrap();
    assert_eq!(filter["placeholder"], "sensors/+/temperature");
}

#[test]
fn a_topic_filter_with_an_issue_disables_search_until_it_is_fixed() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/#/x");
    let issue = h.has_text(TOPIC_ISSUE);
    let disabled = shared::is_disabled(&h.rt, SEARCH_BUTTON);
    shared::press(&mut h.rt, SEARCH_BUTTON);
    h.key(Key::Enter);
    let refused = h.take_calls();

    h.type_into(TOPIC_FILTER_KEY, "home/#");
    h.press(SEARCH_BUTTON);

    assert!(issue && disabled && refused.is_empty(), "{refused:?}");
    assert!(!h.has_text(TOPIC_ISSUE));
    assert!(matches!(
        h.take_calls().as_slice(),
        [ServiceCall::SearchArchive(_)]
    ));
}

#[test]
fn return_in_the_topic_filter_starts_one_search() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/#");

    h.key(Key::Enter);
    h.key(Key::Enter);

    let calls = h.take_calls();
    let [ServiceCall::SearchArchive(request)] = calls.as_slice() else {
        panic!("expected one search, got {calls:?}");
    };
    assert!(request.also.is_some());
}

#[test]
fn return_in_a_topic_filter_with_an_issue_starts_no_search() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/#/x");

    h.key(Key::Enter);

    assert!(shared::focus_is_inside(&h.rt, TOPIC_FILTER_KEY));
    assert!(h.take_calls().is_empty());
}

#[test]
fn the_section_chords_still_work_in_the_topic_filter() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.press(TOPIC_FILTER_KEY);

    h.section_chord(Section::Read);

    assert_eq!(h.state().section, Section::Read);
}

#[test]
fn clear_empties_the_topic_filter_too() {
    let mut h = searched(WORKSPACE_SIZE);
    h.type_into(TOPIC_FILTER_KEY, "home/#");

    h.press(CLEAR_BUTTON);

    assert_eq!(h.state().topic_search.text, "");
    assert!(h.has_text("300 loaded"));
}

/// The search form at its tallest, every field with an issue.
pub(super) fn widest(s: &mut AppState) {
    let form = &mut s.archive.form;
    form.time_mode = TimeMode::Between;
    form.time_start.replace_text("yesterday");
    form.time_end.replace_text("today");
    form.text_mode = TextMode::Regex;
    form.text.replace_text("order-(north|south");
    s.topic_search.replace_text("home/#/x");
}

/// Whether the whole of the element that holds `needle` is on screen.
fn shows_whole(h: &Harness, needle: &str) -> bool {
    h.rt.elements().into_iter().any(|element| {
        element.text.is_some_and(|text| text.contains(needle))
            && element.visible[3] + 0.5 >= element.rect[3]
            && element.rect[3] > 0.0
    })
}

#[test]
fn the_tallest_search_form_scrolls_above_search_at_the_smallest_window() {
    let mut s = state();
    widest(&mut s);
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.section_chord(Section::Export);
    let actions = [SEARCH_BUTTON, CLEAR_BUTTON].map(|key| shared::rect(&h.rt, key));
    let topic_hidden = !shows_whole(&h, TOPIC_ISSUE);

    wheel_to_the_end(&mut h, SIDEBAR_SCROLL);

    assert!(topic_hidden, "the form fits and needs no scroll");
    assert!(shows_whole(&h, TOPIC_ISSUE));
    let viewport = shared::rect(&h.rt, SIDEBAR_SCROLL);
    let filter = shared::rect(&h.rt, TOPIC_FILTER_KEY);
    assert!(filter[1] >= viewport[1] && filter[1] + filter[3] <= viewport[1] + viewport[3]);
    for rect in actions {
        assert!(shared::inside_window(rect, WORKSPACE_MIN), "{rect:?}");
        assert!(rect[1] >= viewport[1] + viewport[3] - 0.5, "{rect:?}");
    }
    let past = shared::past_the_window(&h.rt, WORKSPACE_MIN);
    assert!(past.is_empty(), "{past:#?}");
}

#[test]
fn an_issue_that_typing_brings_to_the_topic_filter_shows_with_it_at_the_smallest_window() {
    let mut s = state();
    widest(&mut s);
    s.topic_search.replace_text("home/#");
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.section_chord(Section::Export);
    h.press(TOPIC_FILTER_KEY);
    let before = h.has_text(TOPIC_ISSUE);

    h.key(Key::End);
    h.rt.paste("/x");
    shared::settle(&mut h.rt);

    assert_eq!(h.state().topic_search.text, "home/#/x");
    assert!(!before && shared::focus_is_inside(&h.rt, TOPIC_FILTER_KEY));
    assert!(shows_whole(&h, TOPIC_ISSUE));
}

#[test]
fn a_time_window_and_a_text_are_picked_and_searched() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.press("time-mode-trigger");
    h.press_named("time-mode-content", "Newer or equal");
    h.press_named(SIDEBAR_SCROLL, "Time (UTC)");
    h.rt.paste(stamp(&at()));
    shared::settle(&mut h.rt);
    h.press("text-mode-trigger");
    h.press_named("text-mode-content", "Contains");
    h.press_named(SIDEBAR_SCROLL, "Keywords or pattern");
    h.rt.paste("kitchen");
    shared::settle(&mut h.rt);

    h.press(SEARCH_BUTTON);

    let request = h.answer_archive(Vec::new(), None);
    let filters = format!("{:?}", request.query.filters);
    assert!(
        filters.contains("NewerOrEqual(2026-05-04T10:00:00Z)")
            && filters.contains("Contains([\"kitchen\"])"),
        "{filters}"
    );
    assert!(h.has_text("No matches"));
    assert!(h.has_text("Nothing in the archive matches this search."));
}

// The results.

#[test]
fn an_archive_that_cannot_be_read_says_so_and_shows_the_whole_error() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.press(SEARCH_BUTTON);
    let generation = match h.take_calls().as_slice() {
        [ServiceCall::SearchArchive(request)] => request.generation,
        other => panic!("expected one search, got {other:?}"),
    };

    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 1,
        result: Err(long_error()),
    }));
    let title = h.has_text("Couldn't search the archive");
    h.press("archive-error-details");

    assert!(title);
    let details = h.state().notices().details().unwrap();
    assert!(details.text.contains(long_error().trim_end()));
}

#[test]
fn a_page_that_cannot_be_read_offers_retry_in_place() {
    let mut h = searched(WORKSPACE_SIZE);
    wheel_to_the_end(&mut h, RESULTS);
    let generation = match h.take_calls().as_slice() {
        [ServiceCall::SearchArchive(request)] => request.generation,
        other => panic!("expected one page, got {other:?}"),
    };
    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 1,
        result: Err("disk".to_owned()),
    }));
    wheel_to_the_end(&mut h, RESULTS);
    let failed = shared::text_visible(&h.rt, "Couldn't load more results");

    h.focus("retry-page");
    h.key(Key::Text(" ".into()));
    h.answer_archive(vec![archived(SEARCHED_TOPIC, 301)], None);

    assert!(failed && !h.has_text("Couldn't load more results"));
    assert!(h.has_text("301 matches"));
}

#[test]
fn a_press_on_retry_at_the_end_of_the_results_exports_nothing_at_the_smallest_window() {
    let mut h = searched(WORKSPACE_MIN);
    wheel_to_the_end(&mut h, RESULTS);
    let generation = match h.take_calls().as_slice() {
        [ServiceCall::SearchArchive(request)] => request.generation,
        other => panic!("expected one page, got {other:?}"),
    };
    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 1,
        result: Err("disk".to_owned()),
    }));
    wheel_to_the_end(&mut h, RESULTS);

    h.press("retry-page");

    let calls = h.take_calls();
    assert!(
        matches!(
            calls.as_slice(),
            [ServiceCall::SearchArchive(request)] if request.query.after.is_some()
        ),
        "{calls:?}"
    );
}

#[test]
fn a_row_says_its_topic_its_qos_and_that_it_is_retained_and_the_arrows_move_on() {
    let mut h = export_section(WORKSPACE_SIZE);
    h.press(SEARCH_BUTTON);
    let retained = IncomingPublish {
        qos: Qos::ExactlyOnce,
        retain: true,
        ..super::builders::publish(SEARCHED_TOPIC, b"on")
    };
    let items = vec![
        ReceivedMessage::from_publish(retained, at()).with_sequence(1),
        archived("home/hall", 2),
    ];
    h.answer_archive(items, None);
    let name = h.name_of("s1");

    h.press("s1");
    let first = h.state().archive.inspector.selected.clone();
    h.key(Key::Down);
    let second = h.state().archive.inspector.selected.clone();

    assert_eq!(
        name.as_deref(),
        Some("Topic home/kitchen/temperature, sequence 1, received 10:00:00.000, QoS 2, retained")
    );
    assert_eq!(first.unwrap().message.sequence, 1);
    assert_eq!(second.unwrap().message.topic, "home/hall");
}

// One message.

#[test]
fn one_message_is_saved_under_a_name_that_holds_no_topic() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("s1");
    h.press("export-message");
    let suggested =
        h.rt.file_dialog()
            .and_then(|(_, options)| options.file_name.clone());

    h.answer_dialog(FileDialogKind::Save, Some(Path::new("one.json")));

    assert_eq!(suggested.as_deref(), Some("2026-05-04T10-00-01-000Z-1.txt"));
    let calls = h.take_calls();
    let [ServiceCall::ExportOne(request)] = calls.as_slice() else {
        panic!("expected one export, got {calls:?}");
    };
    assert_eq!(request.section, ListSection::Export);
    assert_eq!(request.destination, Path::new("one.json"));
}

#[test]
fn the_inspectors_of_read_and_export_have_their_own_metadata_switch() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("s1");
    let before = (
        h.state().archive.inspector.metadata,
        h.state().read.inspector.metadata,
    );

    h.press(EXPORT_METADATA_KEY);

    let after = (
        h.state().archive.inspector.metadata,
        h.state().read.inspector.metadata,
    );
    assert_eq!(after, (!before.0, before.1));
}

#[test]
fn the_inspector_copies_the_body_and_closes() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("s1");

    h.press("copy-body");
    let copied = h.clipboard_text();
    h.press("inspector-close");

    assert_eq!(copied.as_deref(), Some("21.4"));
    assert!(h.state().archive.inspector.selected.is_none());
}

#[test]
fn a_copy_from_the_results_is_confirmed_beside_them_and_not_in_read() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("s1");
    let before = h.label_of("copy-body");

    shared::command(&mut h.rt, Key::Command('c'));

    assert_eq!(h.clipboard_text().as_deref(), Some("21.4"));
    assert_eq!(before.as_deref(), Some("Copy body"));
    assert_eq!(h.label_of("copy-body").as_deref(), Some("Copied"));
    assert!(h.state().read.inspector.feedback.is_none());
}

// Every match.

#[test]
fn the_options_reach_the_export() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("bulk-options");
    let before = h.has_text(CSV_CAPTION);
    h.press_named("bulk-options-panel", "csv");
    let shown = h.has_text(CSV_CAPTION);
    for key in [
        BULK_METADATA_KEY,
        CONDENSE_KEY,
        LOCAL_TIME_KEY,
        SKIP_EXPORTED_KEY,
    ] {
        h.press(key);
    }
    let options = h.state().archive.options.clone();
    h.press("bulk-destination");
    h.answer_dialog(FileDialogKind::Folder, Some(Path::new("elsewhere")));
    h.key(Key::Escape);

    h.press("bulk-export");

    let request = bulk_asked(&mut h);
    let defaults = state().archive.options;
    assert!(!before && shown);
    assert_eq!(options.format, ExportFormat::Csv);
    assert_eq!(
        [
            options.metadata,
            options.condense,
            options.local_time,
            options.skip_exported
        ],
        [
            !defaults.metadata,
            !defaults.condense,
            !defaults.local_time,
            !defaults.skip_exported
        ]
    );
    assert!(!h.state().archive.options_open);
    let sent = &request.options;
    assert!(sent.export_folder.starts_with("elsewhere"));
    assert_eq!(sent.format, ExportFormat::Csv);
    assert_eq!(
        [
            sent.include_metadata,
            sent.condense_output,
            sent.use_local_time,
            sent.skip_already_exported
        ],
        [
            options.metadata,
            options.condense,
            options.local_time,
            options.skip_exported
        ]
    );
}

#[test]
fn a_bulk_export_counts_cancels_and_says_how_it_ended() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("bulk-export");
    let request = bulk_asked(&mut h);
    h.deliver(Input::Archive(ArchiveInput::BulkProgress {
        export: request.export,
        counts: ExportOutcome {
            exported: 1_200,
            skipped: 3,
            ..ExportOutcome::default()
        },
    }));
    let counted = h.has_text("Exported 1,200 · Skipped 3 · Failed 0");

    h.press("bulk-cancel");
    let cancelled = request.cancel.load(Ordering::Acquire);
    let canceling = shared::is_disabled(&h.rt, "bulk-cancel") && h.has_text("Canceling");
    bulk_ends(
        &mut h,
        request.export,
        Ok(ExportOutcome {
            exported: 1_300,
            cancelled: true,
            ..ExportOutcome::default()
        }),
    );
    let ended = h.has_text("Canceled · Exported 1,300 · Skipped 0 · Failed 0");
    h.press("bulk-done");

    assert!(counted && cancelled && canceling && ended);
    assert!(h.has_key("bulk-export") && !h.has_key("bulk-done"));
}

#[rstest]
#[case::logged(true)]
#[case::not_logged(false)]
fn failures_point_to_the_log_file_only_when_there_is_one(#[case] logged: bool) {
    let mut h = searched(WORKSPACE_SIZE);
    if logged {
        h.rt.state.file_logging =
            common_cli::app_logger::FileLogging::Writing("mqtt-gui.log".into());
    }
    h.press("bulk-export");
    let export = bulk_asked(&mut h).export;

    bulk_ends(
        &mut h,
        export,
        Ok(ExportOutcome {
            failed: 2,
            first_error: Some("disk full".to_owned()),
            ..ExportOutcome::default()
        }),
    );

    assert!(h.has_text("Exported 0 · Skipped 0 · Failed 2") && h.has_text("disk full"));
    assert_eq!(h.has_text("Every failure is in the log file."), logged);
}

#[test]
fn escape_closes_the_export_options() {
    let mut h = searched(WORKSPACE_SIZE);
    h.press("bulk-options");
    let open = h.state().archive.options_open;

    h.key(Key::Escape);

    assert!(open && !h.state().archive.options_open);
}

#[test]
fn the_export_bar_stays_inside_the_smallest_window_beside_the_inspector() {
    let mut h = searched(WORKSPACE_MIN);
    h.press("s1");
    let mut bars = vec![shared::rect(&h.rt, "bulk-bar")];
    h.press("bulk-export");
    let export = bulk_asked(&mut h).export;
    bars.push(shared::rect(&h.rt, "bulk-bar"));
    bulk_ends(
        &mut h,
        export,
        Ok(ExportOutcome {
            exported: 1_234_567,
            skipped: 1_234_567,
            failed: 1_234_567,
            cancelled: true,
            first_error: Some(long_error()),
        }),
    );
    bars.push(shared::rect(&h.rt, "bulk-bar"));

    assert!(h.has_key("inspector-close") && h.has_key("bulk-done"));
    let [x, _, width, _] = shared::rect(&h.rt, "export-content");
    let edges = (x + SPACE_LG - 0.5, x + width - SPACE_LG + 0.5);
    for bar in bars {
        assert!(shared::inside_window(bar, WORKSPACE_MIN), "{bar:?}");
        let inside = bar[0] >= edges.0 && bar[0] + bar[2] <= edges.1;
        assert!(inside, "{bar:?} leaves {edges:?}");
    }
    for key in ["bulk-details", "bulk-done"] {
        let button = shared::rect(&h.rt, key);
        assert!(
            shared::inside_window(button, WORKSPACE_MIN),
            "{key} {button:?}"
        );
    }
}

#[test]
fn a_search_window_that_ends_before_it_starts_is_refused() {
    let mut s = state();
    s.archive.form.time_mode = TimeMode::Between;
    s.archive.form.time_start.replace_text(stamp(&at()));
    s.archive
        .form
        .time_end
        .replace_text(stamp(&(at() - TimeDelta::hours(1))));
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    h.section_chord(Section::Export);

    assert!(shared::is_disabled(&h.rt, SEARCH_BUTTON));
    shared::press(&mut h.rt, SEARCH_BUTTON);
    assert!(h.take_calls().is_empty());
}
