use super::*;
use crate::list::PREVIEW_CHARS;
use crate::test_records::{TestRecord, captured};
use crate::views::test_support::{ListApp, Section, children_of, with_role};
use common_gui_rune::icons;
use common_gui_rune::selection_fill;
use common_gui_rune::test_harness::{
    FRAME, clipboard_text, command, deliver, element, focused_key, has_key, has_text, press,
    press_key, rect, runtime_at, settle, tooltip_over, use_memory_clipboard,
};
use common_gui_rune::tokens::{COLUMN_ICON, TOOLTIP_MAX_CHARS};
use rstest::rstest;
use rune::{Cx, ElementInfo, Runtime};

const SIZE: (f32, f32) = (960.0, 600.0);
/// The list's height, which shows fewer rows than [`MANY`].
const HEIGHT: f32 = 300.0;
const MANY: i64 = 40;

fn source_cell(record: &TestRecord) -> Cell {
    Cell::Text {
        text: record.source.clone(),
        cut: Cut::Middle,
    }
}

/// An icon on even records only.
fn flag_cell(record: &TestRecord) -> Cell {
    Cell::Icon((record.sequence % 2 == 0).then_some(&icons::ARCHIVE))
}

fn row_label(row: &RowSummary<TestRecord>) -> String {
    format!("{} number {}", row.message.source, row.message.sequence)
}

/// Two growing columns between fixed ones, 264 pt fixed in all.
static WIDE: ListSpec<TestRecord> = ListSpec {
    columns: &[
        time_column("Received"),
        Column {
            header: ColumnHeader::Text("Topic"),
            width: ColumnWidth::Grow {
                weight: 2.0,
                min: 80.0,
            },
            cell: source_cell,
        },
        Column {
            header: ColumnHeader::Text("QoS"),
            width: ColumnWidth::Fixed(40.0),
            cell: |_| end_cut("1".to_owned()),
        },
        Column {
            header: ColumnHeader::Icon {
                icon: &icons::ARCHIVE,
                name: "Retained",
            },
            width: ColumnWidth::Fixed(COLUMN_ICON),
            cell: flag_cell,
        },
        size_column(),
        preview_column(3.0, 0.0),
    ],
    rows_key: "wide-rows",
    scroll_key: "wide-scroll",
    focus_key: "wide-list",
    follow_tail: true,
    row_label,
};

static NARROW_COLUMNS: [Column<TestRecord>; 2] = [
    Column {
        header: ColumnHeader::Text("Declared"),
        width: ColumnWidth::Fixed(COLUMN_SIZE),
        cell: |record| end_cut(size_text(record.sequence as usize * 1024)),
    },
    preview_column(1.0, 0.0),
];

static LIVE: ListSpec<TestRecord> = ListSpec {
    columns: &NARROW_COLUMNS,
    rows_key: "live-rows",
    scroll_key: "live-scroll",
    focus_key: "live-list",
    follow_tail: true,
    row_label,
};

static ARCHIVE: ListSpec<TestRecord> = ListSpec {
    columns: &NARROW_COLUMNS,
    rows_key: "archive-rows",
    scroll_key: "archive-scroll",
    focus_key: "archive-list",
    follow_tail: false,
    row_label,
};

/// The live list with the [`WIDE`] columns, `WIDTH` wide.
fn wide_view<const WIDTH: u32>(app: &ListApp, cx: &mut Cx<ListApp>) -> El {
    let list = message_list(app, cx, true, Section::Live, &WIDE, None);
    let pane = col().w(WIDTH as f32).h(HEIGHT).child(list);
    rune_kit::root(col().w_full().h_full().child(pane), Vec::new())
}

/// Both lists of the app, each in its own pane.
fn both_view(app: &ListApp, cx: &mut Cx<ListApp>) -> El {
    let pane = |list: El| col().w_full().h(HEIGHT).child(list);
    let footer = row().key("archive-footer").h(20.0);
    rune_kit::root(
        col()
            .w_full()
            .h_full()
            .child(pane(message_list(
                app,
                cx,
                true,
                Section::Live,
                &LIVE,
                None,
            )))
            .child(pane(message_list(
                app,
                cx,
                true,
                Section::Archive,
                &ARCHIVE,
                Some(footer),
            ))),
        Vec::new(),
    )
}

/// The cells of the row labeled `label`.
fn row_cells(rt: &Runtime<ListApp>, label: &str) -> Vec<ElementInfo> {
    let row = with_role(rt, "listitem")
        .into_iter()
        .find(|row| row.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no row labeled {label}"));
    let inner = &children_of(rt, &row.path)[0];
    children_of(rt, &inner.path)
}

fn header_cells(rt: &Runtime<ListApp>) -> Vec<ElementInfo> {
    children_of(rt, &element(rt, "list-header").path)
}

fn spans(cells: &[ElementInfo]) -> Vec<(f32, f32)> {
    cells
        .iter()
        .map(|cell| (cell.rect[0], cell.rect[2]))
        .collect()
}

/// The first element inside `cell` that draws text.
fn text_in(rt: &Runtime<ListApp>, cell: &ElementInfo) -> ElementInfo {
    let inside = format!("{}/", cell.path);
    rt.elements()
        .into_iter()
        .find(|element| element.path.starts_with(&inside) && element.text.is_some())
        .unwrap_or_else(|| panic!("no text in {}", cell.path))
}

#[rstest]
#[case::content_minimum(wide_view::<376>, [104.0, 80.0, 40.0, 32.0, 88.0, 24.0])]
#[case::default_panes(wide_view::<636>, [104.0, 145.6, 40.0, 32.0, 88.0, 218.4])]
fn the_growing_columns_share_what_the_fixed_ones_leave(
    #[case] view: fn(&ListApp, &mut Cx<ListApp>) -> El,
    #[case] widths: [f32; 6],
) {
    let long = captured(&"plant/line/".repeat(30), 0, &"x".repeat(300));
    let rt = runtime_at(ListApp::showing(&[long, captured("a", 1, "b")]), view, SIZE);

    let header = spans(&header_cells(&rt));
    let long = spans(&row_cells(
        &rt,
        &format!("{} number 0", "plant/line/".repeat(30)),
    ));
    let short = spans(&row_cells(&rt, "a number 1"));

    assert_eq!(header.len(), widths.len());
    for (at, ((_, drawn), expected)) in header.iter().zip(widths).enumerate() {
        assert!(
            (drawn - expected).abs() < 0.05,
            "column {at} is {drawn} wide, not {expected}"
        );
    }
    assert_eq!(long, header);
    assert_eq!(short, header);
}

/// A fixed column, a growing one, and a Preview of 120 pt at least: 312 pt in all with the insets
/// of a row.
static HIDING: ListSpec<TestRecord> = ListSpec {
    columns: &[
        time_column("Received"),
        Column {
            header: ColumnHeader::Text("Topic"),
            width: ColumnWidth::Grow {
                weight: 1.0,
                min: 80.0,
            },
            cell: source_cell,
        },
        preview_column(1.0, 120.0),
    ],
    rows_key: "hiding-rows",
    scroll_key: "hiding-scroll",
    focus_key: "hiding-list",
    follow_tail: true,
    row_label,
};

/// The live list with the [`HIDING`] columns, as wide as the window.
fn hiding_view(app: &ListApp, cx: &mut Cx<ListApp>) -> El {
    let list = message_list(app, cx, true, Section::Live, &HIDING, None);
    rune_kit::root(col().w_full().h(HEIGHT).child(list), Vec::new())
}

#[rstest]
#[case::one_point_short(311.0, false)]
#[case::just_enough(312.0, true)]
fn the_preview_shows_only_where_every_column_gets_its_least_width(
    #[case] width: f32,
    #[case] shows: bool,
) {
    let rt = runtime_at(ListApp::with_rows(2), hiding_view, (width, SIZE.1));

    let header = spans(&header_cells(&rt));

    assert_eq!(header.len(), if shows { 3 } else { 2 });
    assert_eq!(spans(&row_cells(&rt, "0 number 1")), header);
    assert_eq!(has_text(&rt, "Preview"), shows);
    assert_eq!(has_text(&rt, "body 1"), shows);
}

#[test]
fn a_resize_past_the_limit_changes_the_header_and_the_mounted_rows_in_its_first_frame() {
    let mut rt = runtime_at(ListApp::with_rows(2), hiding_view, (400.0, SIZE.1));
    let columns = |rt: &Runtime<ListApp>| {
        let row = row_cells(rt, "0 number 1");
        [header_cells(rt).len(), row.len()]
    };
    let mut seen = vec![columns(&rt)];

    for width in [300.0, 400.0] {
        rt.set_viewport((width, SIZE.1), 1.0);
        rt.frame(FRAME);
        seen.push(columns(&rt));
    }

    assert_eq!(seen, [[3, 3], [2, 2], [3, 3]]);
}

/// The tooltip over the Topic cell of a row from `source`, without its zero-width spaces.
fn topic_tooltip(source: &str) -> Option<String> {
    let mut rt = runtime_at(
        ListApp::showing(&[captured(source, 0, "body")]),
        wide_view::<636>,
        SIZE,
    );
    let cells = row_cells(&rt, &format!("{source} number 0"));
    let value = text_in(&rt, &cells[1]);
    assert_eq!(value.text.as_deref(), Some(source));
    assert!(value.rect[2] <= cells[1].rect[2]);
    tooltip_over(&mut rt, value.rect).map(|(text, _)| text.replace('\u{200B}', ""))
}

#[test]
fn a_middle_cut_value_shows_whole_in_its_tooltip() {
    let topic = format!("first-{}-last", "x".repeat(289));

    assert_eq!(topic.chars().count(), 300);
    assert_eq!(topic_tooltip(&topic), Some(topic));
}

#[test]
fn a_tooltip_stops_at_its_longest_length() {
    let topic = format!("first-{}", "x".repeat(2 * TOOLTIP_MAX_CHARS));

    let tooltip = topic_tooltip(&topic).unwrap();

    assert_eq!(tooltip.chars().count(), TOOLTIP_MAX_CHARS);
    assert!(tooltip.starts_with("first-x") && tooltip.ends_with('…'));
}

#[test]
fn a_value_that_fits_has_no_tooltip() {
    assert_eq!(topic_tooltip("plant"), None);
}

#[test]
fn an_icon_cell_draws_16_pt_inside_its_cell_and_an_empty_one_keeps_its_width() {
    let records = [captured("a", 0, "x"), captured("a", 1, "x")];
    let rt = runtime_at(ListApp::showing(&records), wide_view::<636>, SIZE);

    let drawn = &row_cells(&rt, "a number 0")[3];
    let empty = &row_cells(&rt, "a number 1")[3];
    let holder = &children_of(&rt, &drawn.path)[0];
    let icon = &children_of(&rt, &holder.path)[0];

    assert_eq!((icon.rect[2], icon.rect[3]), (16.0, 16.0));
    assert!(icon.rect[0] >= drawn.rect[0]);
    assert!(icon.rect[0] + 16.0 <= drawn.rect[0] + drawn.rect[2]);
    assert_eq!(empty.rect[2], COLUMN_ICON);
    let inside = &children_of(&rt, &empty.path)[0];
    assert!(children_of(&rt, &inside.path).is_empty());
    assert_eq!((inside.rect[2], inside.rect[3]), (0.0, 0.0));
}

#[test]
fn headers_name_their_columns_and_an_icon_header_says_its_name() {
    let mut rt = runtime_at(ListApp::with_rows(1), wide_view::<636>, SIZE);
    let header = header_cells(&rt);

    let names: Vec<_> = [0, 1, 2, 4, 5]
        .map(|at| text_in(&rt, &header[at]).text.unwrap())
        .to_vec();
    let retained = &header[3];
    let holder = &children_of(&rt, &retained.path)[0];
    let icon = &children_of(&rt, &holder.path)[0];
    let tooltip = tooltip_over(&mut rt, icon.rect).map(|(text, _)| text);

    assert_eq!(names, ["Received", "Topic", "QoS", "Size", "Preview"]);
    assert_eq!(retained.role, "img");
    assert_eq!(retained.label.as_deref(), Some("Retained"));
    assert_eq!(tooltip.as_deref(), Some("Retained"));
    assert_eq!((icon.rect[2], icon.rect[3]), (16.0, 16.0));
}

#[test]
fn a_size_column_of_its_own_shows_the_size_its_record_gives() {
    let rt = runtime_at(
        ListApp::showing(&[captured("a", 3, "body")]),
        both_view,
        SIZE,
    );

    let cells = row_cells(&rt, "a number 3");

    assert_eq!(text_in(&rt, &cells[0]).text.as_deref(), Some("3.00 KB"));
    assert_eq!(text_in(&rt, &cells[1]).text.as_deref(), Some("body"));
}

#[rstest]
#[case::empty(0)]
#[case::largest_byte_count(1023)]
#[case::one_kib(1024)]
#[case::sixteen_mib(16 * 1024 * 1024)]
fn a_size_reads_as_byte_counts_do_everywhere(#[case] bytes: usize) {
    assert_eq!(size_text(bytes), format_bytes_to_string(bytes as u64));
}

#[test]
fn a_record_with_no_time_shows_dashes() {
    assert_eq!(time_text(None), "--");
    assert_eq!(
        time_text(Some(
            DateTime::UNIX_EPOCH + chrono::TimeDelta::milliseconds(3_723_004)
        )),
        "01:02:03.004"
    );
}

/// Scrolls the list keyed `key` by `dy`; a negative `dy` goes down.
fn wheel(rt: &mut Runtime<ListApp>, key: &str, dy: f32) {
    let [x, y, width, height] = rect(rt, key);
    rt.wheel(x + width / 2.0, y + height / 2.0, dy);
    settle(rt);
}

/// Whether any of `row` is inside its viewport.
fn on_screen(row: &ElementInfo) -> bool {
    row.visible[3] > 0.0
}

/// The label of the first row on screen of the list whose rows are keyed `rows_key`, and its
/// top.
fn first_row(rt: &Runtime<ListApp>, rows_key: &str) -> (String, f32) {
    let rows = element(rt, rows_key).path;
    children_of(rt, &rows)
        .into_iter()
        .find(on_screen)
        .map(|row| (row.label.unwrap(), row.rect[1]))
        .unwrap_or_else(|| panic!("no row of {rows_key} is on screen"))
}

/// `count` more records of source "0" land on `section`'s list without motion, and a second
/// passes.
fn land(rt: &mut Runtime<ListApp>, section: Section, count: i64) {
    deliver(rt, move |app, tx| {
        tx.instant();
        let list = &mut app.side_mut(section).list;
        let next = list.len() as i64;
        for sequence in next..next + count {
            list.push(captured("0", sequence, "late"), None);
        }
        list.flush();
        list.tick();
        true
    });
}

/// Both lists, each a page or more long, with the live one at its newest row.
fn following() -> Runtime<ListApp> {
    let mut rt = runtime_at(ListApp::with_rows(0), both_view, SIZE);
    for section in [Section::Live, Section::Archive] {
        land(&mut rt, section, MANY);
    }
    assert_ne!(first_row(&rt, "live-rows").0, "0 number 0");
    rt
}

#[test]
fn two_lists_keep_their_own_keys_and_scroll_positions() {
    let mut rt = following();
    let live = first_row(&rt, "live-rows");
    let archive = first_row(&rt, "archive-rows");

    wheel(&mut rt, "archive-scroll", -120.0);

    assert_eq!(archive.0, "0 number 0");
    assert_eq!(first_row(&rt, "live-rows"), live);
    assert_ne!(first_row(&rt, "archive-rows"), archive);
    for key in ["live-rows", "live-list", "archive-rows", "archive-list"] {
        assert!(has_key(&rt, key), "{key}");
    }
}

#[test]
fn a_list_that_does_not_follow_its_tail_stays_put_at_its_end() {
    let mut rt = runtime_at(ListApp::with_rows(MANY), both_view, SIZE);
    wheel(&mut rt, "archive-scroll", -10_000.0);
    let before = first_row(&rt, "archive-rows");

    land(&mut rt, Section::Archive, 5);

    assert_ne!(before.0, "0 number 0");
    assert_eq!(first_row(&rt, "archive-rows"), before);
}

#[test]
fn a_list_that_does_not_follow_its_tail_never_shows_the_pill() {
    let mut rt = runtime_at(ListApp::with_rows(MANY), both_view, SIZE);

    land(&mut rt, Section::Archive, 5);

    assert!(rt.state.archive.list.tail().pill_shows());
    assert_eq!(first_row(&rt, "archive-rows").0, "0 number 0");
    assert!(!has_key(&rt, "new-messages"));
}

#[test]
fn a_list_that_follows_its_tail_keeps_the_newest_row_in_view() {
    let mut rt = following();

    land(&mut rt, Section::Live, 5);

    let newest = element(&rt, "p0-s44");
    assert_eq!(newest.visible[3], LIST_ROW_HEIGHT);
    assert_eq!(rt.state.live.list.tail().rows_from_bottom, 0);
    assert!(!has_key(&rt, "new-messages"));
}

#[test]
fn the_pill_counts_what_arrived_out_of_view_and_a_press_goes_to_it() {
    let mut rt = following();
    wheel(&mut rt, "live-scroll", 400.0);
    let away = first_row(&rt, "live-rows");

    land(&mut rt, Section::Live, 5);
    let kept = first_row(&rt, "live-rows");
    let label = element(&rt, "new-messages").label;
    press(&mut rt, "new-messages");

    assert_eq!(kept, away);
    assert_eq!(label.as_deref(), Some("↓ 5 new"));
    assert_eq!(rt.state.live.list.tail().rows_from_bottom, 0);
    assert!(!has_key(&rt, "new-messages"));
}

#[test]
fn a_footer_follows_the_rows_of_the_list_that_has_one() {
    let mut rt = runtime_at(ListApp::with_rows(MANY), both_view, SIZE);

    wheel(&mut rt, "archive-scroll", -10_000.0);

    let [_, top, _, height] = rect(&rt, "archive-footer");
    let [_, view_top, _, view_height] = rect(&rt, "archive-scroll");
    assert!(top + height <= view_top + view_height + 0.5);
    assert!(top > view_top);
}

#[test]
fn a_press_selects_its_row_and_the_keys_move_and_clear_the_selection() {
    let selected = |rt: &Runtime<ListApp>| {
        let selected = &rt.state.archive.inspector.selected;
        selected.as_ref().map(|selected| selected.key_str.clone())
    };
    let mut rt = runtime_at(ListApp::with_rows(MANY), both_view, SIZE);
    let [x, y, width, height] = with_role(&rt, "listitem")
        .into_iter()
        .find(|row| row.path.ends_with("archive-rows/p0-s2"))
        .unwrap()
        .rect;
    rt.pointer_down(x + width / 2.0, y + height / 2.0);
    rt.pointer_up(x + width / 2.0, y + height / 2.0);
    settle(&mut rt);
    let pressed = selected(&rt);

    deliver(&mut rt, |_, tx| {
        tx.focus("archive-list", true);
        true
    });
    press_key(&mut rt, Key::Down);
    let below = selected(&rt);
    press_key(&mut rt, Key::End);
    let last = selected(&rt);
    let shown = on_screen(&element(&rt, "p0-s39"));
    press_key(&mut rt, Key::Escape);

    assert_eq!(pressed.as_deref(), Some("p0-s2"));
    assert_eq!(below.as_deref(), Some("p0-s3"));
    assert_eq!(last.as_deref(), Some("p0-s39"));
    assert!(shown, "the selected row scrolled into view");
    assert_eq!(selected(&rt), None);
    assert!(rt.state.live.inspector.selected.is_none());
    assert_eq!(focused_key(&rt).as_deref(), Some("archive-list"));
}

#[test]
fn only_the_selected_row_is_highlighted() {
    let mut rt = runtime_at(ListApp::with_rows(3), both_view, SIZE);

    deliver(&mut rt, |app, _| {
        app.select(Section::Archive, "p0-s1".to_owned());
        true
    });

    let fill = selection_fill(rt.state.kit(true));
    let highlighted: Vec<_> = children_of(&rt, &element(&rt, "archive-rows").path)
        .into_iter()
        .filter(|row| children_of(&rt, &row.path)[0].fill == fill)
        .filter_map(|row| row.label)
        .collect();
    assert_eq!(highlighted, ["0 number 1"]);
}

#[test]
fn copy_takes_the_whole_body_of_the_selection_and_nothing_without_one() {
    let body = "x".repeat(4 * PREVIEW_CHARS);
    let mut rt = runtime_at(
        ListApp::showing(&[captured("a", 1, &body)]),
        both_view,
        SIZE,
    );
    let clipboard = use_memory_clipboard(&mut rt);
    deliver(&mut rt, |_, tx| {
        tx.focus("live-list", true);
        true
    });

    command(&mut rt, Key::Command('c'));
    let nothing = clipboard_text(&clipboard);
    press_key(&mut rt, Key::Down);
    command(&mut rt, Key::Command('c'));

    assert_eq!(nothing, None);
    assert_eq!(clipboard_text(&clipboard), Some(body));
    let feedback = rt.state.live.inspector.feedback.as_ref().unwrap();
    assert_eq!(feedback.kind, FeedbackKind::CopiedBody);
}
