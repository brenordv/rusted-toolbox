//! The sweeps' worst cases: the largest inputs that each surface takes, and what each must still
//! show of them.

use super::builders::{
    answered, at, broker_up, compose, delivery_with, home_open, listing, message, publish,
    publish_ended, received, state, stats_of, with_profiles,
};
use super::export_tests::widest;
use super::publish_tests::bad_interval;
use super::scenes::{
    bulk_ended, first_sheet, inspecting, long_error, longest_topic, reading, retrying_long,
    searched_inspecting, session, sheet_over,
};
use super::sweep_tests::Row;
use super::{Harness, shared};
use crate::read::ReadInput;
use crate::state::{AppState, Input, Section};
use crate::views::publish::sidebar::RETAIN_KEY;
use crate::views::publish::{BODY_KEY, PUBLISH_KEY};
use crate::views::{
    CHOOSE_CA_KEY, CONNECT_KEY, CONNECT_TOOLBAR_KEY, DISCONNECT_KEY, EXPORT_METADATA_KEY, PILL_KEY,
    PILL_SCROLL_KEY, READ_METADATA_KEY, REFUSED_KEY, TOPICS_KEY,
};
use common_capture::stats::StatsSnapshot;
use common_capture_store::export::ExportOutcome;
use common_gui_capture::compose::BODY_CAP;
use common_gui_rune::tokens::{
    INSPECTOR_MAX, LIST_ROW_HEIGHT, SIDEBAR_MAX, WORKSPACE_MIN, WORKSPACE_SIZE,
};
use mqtt_core::publisher::PublishEnd;

/// A relative path of about 300 characters.
fn deep_path(name: &str) -> String {
    format!(
        "{}/{name}",
        ["a-folder-nested-under-another-one"; 9].join("/")
    )
}

/// `lines` lines of 16 characters each.
fn long_text(lines: usize) -> String {
    "reading: 21.4 C\n".repeat(lines)
}

fn retrying_popover(size: (f32, f32)) -> Harness {
    let mut h = retrying_long(size);
    h.press(PILL_KEY);
    h
}

/// The inspector over a list whose broker refused 30 of 31 topic filters.
fn thirty_refused(size: (f32, f32)) -> Harness {
    let rows = (1..=40).map(|n| message("home/kitchen", n)).collect();
    let (mut h, id) = reading(size, rows);
    h.session_events(id, vec![answered(1, 30)]);
    h.press("s40");
    h
}

/// The connection popover of a window whose data folder is about 300 characters deep.
fn deep_folder_popover(size: (f32, f32)) -> Harness {
    let mut s = state();
    s.form.data_folder = deep_path(".mqtt-data");
    let mut h = Harness::new(s, size);
    h.press(PILL_KEY);
    h
}

fn deep_ca_file(size: (f32, f32)) -> Harness {
    let mut s = with_profiles(state());
    s.form.tls_on = true;
    s.form.ca_file = Some(deep_path("ca.crt"));
    sheet_over(s, size, Ok(listing()))
}

fn thousand_topic_filters(size: (f32, f32)) -> Harness {
    let mut s = with_profiles(state());
    let filters: Vec<String> = (0..1_000).map(|n| format!("site/line/{n}/#")).collect();
    s.form.topics.replace_text(filters.join("\n"));
    sheet_over(s, size, Ok(Vec::new()))
}

fn publish_over(s: AppState, size: (f32, f32)) -> Harness {
    let mut h = Harness::new(s, size);
    h.section_chord(Section::Publish);
    h
}

fn largest_body(size: (f32, f32)) -> Harness {
    let mut s = state();
    compose(&mut s, "home/office", &long_text(BODY_CAP / 16));
    publish_over(s, size)
}

/// A received body of the size the Publish section takes at most, in the inspector.
fn largest_body_inspected(size: (f32, f32)) -> Harness {
    let body = long_text(BODY_CAP / 16);
    let event = received(publish("home/office", body.as_bytes()), 1);
    let (mut h, _) = reading(size, vec![event]);
    h.press("s1");
    h
}

fn publish_to_the_longest_topic(size: (f32, f32)) -> Harness {
    let mut s = state();
    compose(&mut s, &longest_topic(), "21.4");
    publish_over(s, size)
}

/// The toast that says a publish to the longest topic ended.
fn longest_topic_in_a_toast(size: (f32, f32)) -> Harness {
    let mut h = publish_to_the_longest_topic(size);
    h.press(PUBLISH_KEY);
    h.section_chord(Section::Export);
    h.deliver(publish_ended(1, 1, PublishEnd::Completed));
    h
}

fn widest_search_form(size: (f32, f32)) -> Harness {
    let mut s = state();
    widest(&mut s);
    let mut h = Harness::new(s, size);
    h.section_chord(Section::Export);
    h
}

/// The Publish sidebar with every caption it can hold, beside a session.
fn tallest_publish_sidebar(size: (f32, f32)) -> Harness {
    let mut s = home_open();
    compose(&mut s, "home/office", "21.4");
    bad_interval(&mut s);
    s.publish.composer.retain = true;
    let mut h = Harness::new(s, size);
    h.start_session();
    h.section_chord(Section::Publish);
    h
}

/// A connected window whose tiles each count `n` messages.
fn counts(size: (f32, f32), n: u64) -> Harness {
    let (mut h, id, _) = session(size);
    let stats = StatsSnapshot {
        filtered_out: n,
        duplicated: n,
        unkeyable: n,
        ui_dropped: n,
        ..stats_of([("home/kitchen".to_owned(), n)])
    };
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.deliver(delivery_with(
        id,
        vec![message("home/kitchen", 98_765_432)],
        Some(stats),
    ));
    h.deliver(Input::Read(ReadInput::ListFlush));
    h.deliver(Input::Tick(at()));
    h
}

fn eight_digit_counts(size: (f32, f32)) -> Harness {
    counts(size, 98_765_432)
}

/// `h` with its sidebar and the inspectors as wide as they go.
fn widest_panes(mut h: Harness) -> Harness {
    let s = &mut h.rt.state;
    s.sidebar.set_width(SIDEBAR_MAX);
    s.read.inspector.pane.set_width(INSPECTOR_MAX);
    s.archive.inspector.pane.set_width(INSPECTOR_MAX);
    h.rt.invalidate();
    shared::settle(&mut h.rt);
    h
}

fn widest_panes_on_read(size: (f32, f32)) -> Harness {
    widest_panes(inspecting(size))
}

fn widest_panes_on_export(size: (f32, f32)) -> Harness {
    widest_panes(searched_inspecting(size))
}

fn long_export_failure(size: (f32, f32)) -> Harness {
    let outcome = ExportOutcome {
        exported: 299,
        failed: 1,
        first_error: Some(long_error()),
        ..ExportOutcome::default()
    };
    bulk_ended(size, Ok(outcome))
}

pub(super) const WORST: &[Row] = &[
    Row {
        name: "the log of a session that keeps failing with a long error",
        build: retrying_popover,
        reachable: &["log-details-0"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "30 refused topic filters over the list and the inspector",
        build: thirty_refused,
        reachable: &["s40", "inspector-close", "export-message", DISCONNECT_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "connection popover with a deep data folder",
        build: deep_folder_popover,
        reachable: &[],
        disabled: &[],
        covered: &["empty-connect"],
    },
    Row {
        name: "sheet with a deep CA file",
        build: deep_ca_file,
        reachable: &[CHOOSE_CA_KEY, "clear-ca", CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: &["empty-connect"],
    },
    Row {
        name: "sheet with 1,000 topic filters",
        build: thousand_topic_filters,
        reachable: &["change-folder", CONNECT_KEY, "cancel"],
        disabled: &[],
        covered: &["empty-connect"],
    },
    Row {
        name: "publish, the largest body",
        build: largest_body,
        reachable: &[PUBLISH_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "the largest body in the inspector",
        build: largest_body_inspected,
        reachable: &["copy-body", "inspector-close", "export-message"],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "publish, the longest topic",
        build: publish_to_the_longest_topic,
        reachable: &[PUBLISH_KEY, RETAIN_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "the longest topic in a toast",
        build: longest_topic_in_a_toast,
        reachable: &["toast-1-close", CONNECT_TOOLBAR_KEY, PILL_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, the search form with every issue",
        build: widest_search_form,
        reachable: &["archive-clear"],
        disabled: &["archive-search-button"],
        covered: &[],
    },
    Row {
        name: "publish, the tallest sidebar",
        build: tallest_publish_sidebar,
        reachable: &[PUBLISH_KEY, RETAIN_KEY, DISCONNECT_KEY],
        disabled: &["publish-target"],
        covered: &[],
    },
    Row {
        name: "counts of eight digits",
        build: eight_digit_counts,
        reachable: &["stat-received", "s98765432", DISCONNECT_KEY],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "both panes at their widest on Read",
        build: widest_panes_on_read,
        reachable: &[
            "inspector-close",
            READ_METADATA_KEY,
            "export-message",
            DISCONNECT_KEY,
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "both panes at their widest on Export",
        build: widest_panes_on_export,
        reachable: &[
            "inspector-close",
            EXPORT_METADATA_KEY,
            "export-message",
            "bulk-export",
        ],
        disabled: &[],
        covered: &[],
    },
    Row {
        name: "export, a long failure",
        build: long_export_failure,
        reachable: &["bulk-details", "bulk-done"],
        disabled: &[],
        covered: &[],
    },
];

#[test]
fn a_deep_data_folder_wraps_inside_the_popover() {
    let h = deep_folder_popover(WORKSPACE_MIN);

    let popover = shared::rect(&h.rt, PILL_SCROLL_KEY);
    let path = h.rt.elements().into_iter().find(|element| {
        let text = element.text.as_deref().unwrap_or_default();
        text.replace('\u{200B}', "").contains("a-folder-nested")
    });
    let [x, _, width, height] = path.unwrap().rect;
    assert!(x >= popover[0] && x + width <= popover[0] + popover[2] + 0.5);
    assert!(height > 40.0, "the path takes one line: {height}");
}

#[test]
fn a_thousand_topic_filters_scroll_in_their_box_and_leave_the_sheet_as_tall_as_it_was() {
    let few = first_sheet(WORKSPACE_MIN);

    let many = thousand_topic_filters(WORKSPACE_MIN);

    let heights =
        |h: &Harness| ["connect-dialog", TOPICS_KEY].map(|key| shared::rect(&h.rt, key)[3]);
    assert_eq!(heights(&many), heights(&few));
}

#[test]
fn the_inspector_shows_the_start_of_the_largest_body_and_copies_all_of_it() {
    let mut h = largest_body_inspected(WORKSPACE_SIZE);
    let caption = h.has_text("Showing the first");

    h.press("copy-body");

    assert!(caption);
    assert_eq!(h.clipboard_text().map(|text| text.len()), Some(1_048_576));
}

#[test]
fn a_body_that_could_reverse_text_stays_in_the_body_view_and_is_copied_as_it_arrived() {
    const BODY: &str = "on\u{1b}[31m\u{7}\r\nof\u{202e}f";
    let event = received(publish("home/hall", BODY.as_bytes()), 1);
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![event]);

    h.press("s1");
    h.press("copy-body");

    let body = format!("{}/", shared::element(&h.rt, "inspector-body").path);
    let outside: Vec<String> =
        h.rt.elements()
            .into_iter()
            .filter(|element| !element.path.starts_with(&body))
            .flat_map(|element| element.text.into_iter().chain(element.label))
            .filter(|text| text.contains(['\u{1b}', '\u{7}', '\u{202e}', '\r']))
            .collect();
    assert_eq!(outside, Vec::<String>::new());
    assert_eq!(h.clipboard_text().as_deref(), Some(BODY));
}

#[test]
fn the_caption_of_30_refused_topic_filters_leaves_the_list_its_rows() {
    let h = thirty_refused(WORKSPACE_MIN);

    assert!(h.has_text("The broker refused 30 topic filters; see the session log."));
    let caption = shared::rect(&h.rt, REFUSED_KEY);
    let list = shared::rect(&h.rt, "read-list");
    assert!(caption[1] + caption[3] <= list[1] + 0.5);
    assert!(list[3] >= LIST_ROW_HEIGHT);
}

#[test]
fn the_largest_body_scrolls_in_the_editor_above_the_action_row() {
    let h = largest_body(WORKSPACE_MIN);

    let editor = shared::rect(&h.rt, BODY_KEY);
    let row = shared::rect(&h.rt, "publish-action-row");
    assert!(editor[1] + editor[3] <= row[1] + 0.5, "{editor:?} {row:?}");
    assert!(row[1] + row[3] <= WORKSPACE_MIN.1 + 0.5, "{row:?}");
}

#[test]
fn counts_below_a_million_stay_inside_their_tiles_at_the_smallest_window() {
    let h = counts(WORKSPACE_MIN, 999_999);

    let mut outside = Vec::new();
    for tile in [
        "stat-received",
        "stat-stored",
        "stat-filtered",
        "stat-ui-dropped",
    ] {
        let tile = shared::element(&h.rt, tile);
        let inside = format!("{}/", tile.path);
        for text in h.rt.elements() {
            let past = text.rect[0] + text.rect[2] - tile.rect[0] - tile.rect[2];
            if text.path.starts_with(&inside) && text.text.is_some() && past > 0.5 {
                outside.push((tile.key.clone(), text.text, past));
            }
        }
    }
    assert!(outside.is_empty(), "{outside:?}");
}
