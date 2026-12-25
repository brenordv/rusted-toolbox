use super::*;
use crate::test_records::{TestRecord, captured};
use crate::views::test_support::{ListApp, Section, children_of};
use common_gui_rune::test_harness::{
    answer_dialog, clipboard_text, element, has_key, has_text, is_disabled, press, rect,
    runtime_at, tooltip_over, use_memory_clipboard,
};
use common_gui_rune::tokens::{INSPECTOR_MAX, INSPECTOR_MIN, TOOLTIP_MAX_CHARS};
use rune::{Cx, ElementInfo, FileDialogKind, Runtime};
use std::path::Path;

const SIZE: (f32, f32) = (960.0, 900.0);

/// The source as the lead and the sequence as the tail; a record with sequence 0 has no tail.
fn title_of(record: &TestRecord) -> TitleParts {
    TitleParts {
        lead: record.source.clone(),
        tail: match record.sequence {
            0 => String::new(),
            sequence => format!(" · #{sequence}"),
        },
    }
}

static LIVE: InspectorSpec<TestRecord> = InspectorSpec {
    title: title_of,
    time_line: |_| "10:00 UTC".to_owned(),
    badge: |record| record.body.is_empty().then_some("No body"),
    metadata: |k, selected| {
        parts::metadata_card(k, vec![parts::detail_row(k, "Key", &selected.key_str)])
    },
    file_stem: ListRecord::row_key,
    metadata_switch_key: "live-metadata",
    scroll_key: "live-inspector-scroll",
};

/// [`LIVE`] with file names of its own.
static NAMED: InspectorSpec<TestRecord> = InspectorSpec {
    file_stem: |record| format!("message-{}", record.sequence),
    ..LIVE
};

fn drawn(app: &ListApp, width: f32, spec: &'static InspectorSpec<TestRecord>) -> El {
    let pane = inspector_pane(app, app.kit(true), Section::Live, spec);
    rune_kit::root(
        col()
            .w_full()
            .h_full()
            .child(col().w(width).h_full().child(pane)),
        Vec::new(),
    )
}

fn view<const WIDTH: u32>(app: &ListApp, _: &mut Cx<ListApp>) -> El {
    drawn(app, WIDTH as f32, &LIVE)
}

fn named(app: &ListApp, _: &mut Cx<ListApp>) -> El {
    drawn(app, INSPECTOR_MAX, &NAMED)
}

const NARROWEST: fn(&ListApp, &mut Cx<ListApp>) -> El = view::<{ INSPECTOR_MIN as u32 }>;
const WIDEST: fn(&ListApp, &mut Cx<ListApp>) -> El = view::<{ INSPECTOR_MAX as u32 }>;

/// The inspector drawn by `view` on `record`.
fn showing(record: TestRecord, view: fn(&ListApp, &mut Cx<ListApp>) -> El) -> Runtime<ListApp> {
    let mut app = ListApp::showing(&[record]);
    let key = app.live.list.row(0).unwrap().key_str.clone();
    app.select(Section::Live, key);
    runtime_at(app, view, SIZE)
}

/// The title's texts: the lead, then the tail when there is one.
fn title_texts(rt: &Runtime<ListApp>) -> Vec<ElementInfo> {
    children_of(rt, &element(rt, "inspector-title").path)
}

fn right(element: &ElementInfo) -> f32 {
    element.rect[0] + element.rect[2]
}

#[test]
fn with_no_selection_the_pane_is_empty() {
    let rt = runtime_at(ListApp::with_rows(1), NARROWEST, SIZE);

    assert!(has_key(&rt, "inspector-empty"));
    assert!(!has_key(&rt, "inspector"));
}

#[test]
fn a_long_lead_gives_way_and_the_tail_keeps_its_whole_width() {
    let lead = "plant/line/".repeat(200);
    let short = showing(captured("a", 42, "body"), NARROWEST);
    let mut rt = showing(captured(&lead, 42, "body"), NARROWEST);

    let (alone, title) = (title_texts(&short), title_texts(&rt));
    let close = rect(&rt, "inspector-close");
    let tooltip = tooltip_over(&mut rt, title[0].rect).map(|(text, _)| text);

    assert_eq!(title[1].text.as_deref(), Some(" · #42"));
    assert_eq!(title[1].rect[2], alone[1].rect[2]);
    assert!(right(&title[1]) + SPACE_SM <= close[0] + 0.5);
    assert!(close[0] + close[2] <= INSPECTOR_MIN - SPACE_LG + 0.5);
    let tooltip = tooltip.unwrap().replace('\u{200B}', "");
    assert_eq!(tooltip.chars().count(), TOOLTIP_MAX_CHARS);
    assert!(tooltip.starts_with("plant/line/") && tooltip.ends_with('…'));
}

#[test]
fn a_short_lead_keeps_its_tail_beside_it_and_close_at_the_rows_end() {
    let mut rt = showing(captured("plant/line", 42, "body"), WIDEST);

    let title = title_texts(&rt);
    let close = rect(&rt, "inspector-close");
    let tooltip = tooltip_over(&mut rt, title[0].rect);

    let gap = title[1].rect[0] - right(&title[0]);
    assert!((0.0..=SPACE_SM).contains(&gap), "{gap}");
    assert!((close[0] + close[2] - (INSPECTOR_MAX - SPACE_LG)).abs() < 0.5);
    assert!(close[0] - right(&title[1]) > 100.0);
    assert_eq!(tooltip, None);
}

#[test]
fn a_title_of_one_part_that_fits_the_narrowest_pane_is_not_cut() {
    let mut rt = showing(captured("Partition 31 · #1234567", 0, "body"), NARROWEST);

    let title = title_texts(&rt);
    let tooltip = tooltip_over(&mut rt, title[0].rect);

    assert_eq!(title.len(), 1);
    assert_eq!(tooltip, None);
}

#[test]
fn the_pane_shows_what_the_spec_gives_of_the_record() {
    let rt = showing(captured("a", 7, ""), WIDEST);

    for shown in ["10:00 UTC", "No body", "pa-s7"] {
        assert!(has_text(&rt, shown), "{shown}");
    }
    assert!(has_key(&rt, "live-metadata"));
}

#[test]
fn a_json_body_shows_indented_and_copies_as_it_came() {
    const BODY: &str = "{\"b\":1.0,\"a\":[]}";
    let mut rt = showing(captured("a", 7, BODY), WIDEST);
    let clipboard = use_memory_clipboard(&mut rt);

    press(&mut rt, "copy-body");

    let shown: Vec<_> = children_of(&rt, &element(&rt, "inspector-body").path)
        .into_iter()
        .filter_map(|child| child.text)
        .collect();
    assert_eq!(shown, ["{\n  \"b\": 1.0,\n  \"a\": []\n}"]);
    assert_eq!(clipboard_text(&clipboard).as_deref(), Some(BODY));
}

#[test]
fn close_clears_the_selection() {
    let mut rt = showing(captured("a", 7, "body"), WIDEST);

    press(&mut rt, "inspector-close");

    assert!(rt.state.live.inspector.selected.is_none());
}

#[test]
fn copy_as_json_takes_the_record_and_says_so_on_its_button() {
    let record = captured("a", 7, "body");
    let mut rt = showing(record.clone(), WIDEST);
    let clipboard = use_memory_clipboard(&mut rt);

    press(&mut rt, "copy-json");

    let json = clipboard_text(&clipboard).unwrap();
    assert_eq!(serde_json::from_str::<TestRecord>(&json).unwrap(), record);
    let feedback = rt.state.live.inspector.feedback.as_ref().unwrap();
    assert_eq!(feedback.kind, FeedbackKind::CopiedJson);
}

#[test]
fn export_offers_the_row_key_as_the_file_name_and_waits_for_the_write() {
    let mut rt = showing(captured("a", 7, "body"), WIDEST);

    press(&mut rt, "export-message");
    let offered = rt
        .file_dialog()
        .and_then(|(_, options)| options.file_name.clone());
    answer_dialog(
        &mut rt,
        FileDialogKind::Save,
        Some(Path::new("exports/one.txt")),
    );

    assert_eq!(offered.as_deref(), Some("pa-s7.txt"));
    assert!(rt.state.live.inspector.export.is_running());
    assert!(is_disabled(&rt, "export-message"));
}

#[test]
fn the_save_dialog_offers_the_name_the_spec_gives_the_record() {
    let mut rt = showing(captured("a", 7, "body"), named);

    press(&mut rt, "export-message");

    let offered = rt
        .file_dialog()
        .and_then(|(_, options)| options.file_name.clone());
    assert_eq!(offered.as_deref(), Some("message-7.txt"));
}

#[test]
fn the_metadata_switch_changes_the_picks_of_its_section_only() {
    let mut rt = showing(captured("a", 7, "body"), WIDEST);

    press(&mut rt, "live-metadata");

    assert!(!rt.state.live.inspector.metadata);
    assert!(rt.state.archive.inspector.metadata);
}
