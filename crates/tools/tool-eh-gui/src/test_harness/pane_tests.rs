//! The content minimum in the real view: pane widths at the smallest window, back when it
//! grows, and drags that start from the width a pane shows; and what a form taller than its pane
//! keeps in view, and where an inspector opens.

use super::builders::{send_state, state};
use super::services::ServiceCall;
use super::sweep_tests::{export_selected, orders_form, read_selected, sheet, taken};
use super::{Harness, element, focus_is_inside, rect};
use crate::archive::ArchiveInput;
use crate::archive::test_support::page;
use crate::form::AuthChoice;
use crate::read::ReadInput;
use crate::read::test_support::captured;
use crate::state::{Input, ListSection};
use crate::views::{PROPERTIES_KEY, SEND_BUTTON_KEY};
use common_gui_capture::rules::{TextMode, TimeMode};
use common_gui_rune::tokens::{
    CONTENT_MIN, INSPECTOR_MAX, INSPECTOR_MIN, SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH,
    WORKSPACE_MIN, WORKSPACE_SIZE,
};
use rune::rune_a11y::Action;
use rune::{ElementInfo, Key};
use rune_kit::PaneState;

fn shows_whole(element: &ElementInfo) -> bool {
    element.visible[3] + 0.5 >= element.rect[3]
}

#[test]
fn the_tallest_capture_rules_leave_apply_and_clear_in_the_smallest_window() {
    let mut s = state();
    let rules = &mut s.read.rules;
    rules.time_mode = TimeMode::Between;
    rules.time_start.replace_text("yesterday");
    rules.time_end.replace_text("tomorrow");
    rules.text_mode = TextMode::Regex;
    rules.text.replace_text("order-(north|south");
    let h = Harness::new(s, WORKSPACE_MIN);

    for key in ["apply-rules", "clear-rules"] {
        let button = element(&h.rt, key);
        assert!(shows_whole(&button), "{button:?}");
        assert!(button.rect[1] + button.rect[3] <= WORKSPACE_MIN.1, "{key}");
    }
}

#[test]
fn a_field_of_the_send_sidebar_that_tab_reaches_shows_with_its_issue() {
    let (mut s, _) = send_state();
    s.send.composer.common.count.replace_text("0");
    s.send.composer.properties.replace_text("no equals sign");
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.press(SEND_BUTTON_KEY);

    for _ in 0..30 {
        h.key(Key::Tab);
        if focus_is_inside(&h.rt, PROPERTIES_KEY) {
            break;
        }
    }

    assert!(focus_is_inside(&h.rt, PROPERTIES_KEY));
    let block = element(&h.rt, "send-properties-group");
    assert!(shows_whole(&block), "{block:?}");
}

#[test]
fn a_field_of_the_sheet_that_tab_reaches_shows_with_its_issue() {
    let mut h = sheet(WORKSPACE_MIN, AuthChoice::Credential);
    h.press("sheet-connect");
    let issue = h.state().form.issues().client_secret.unwrap();
    let text = |h: &Harness| {
        h.rt.elements()
            .into_iter()
            .find(|element| element.text.as_deref() == Some(issue.as_str()))
            .unwrap()
    };
    let before = shows_whole(&text(&h));

    for _ in 0..30 {
        h.key(Key::Tab);
        if focus_is_inside(&h.rt, "client-secret") {
            break;
        }
    }

    assert!(focus_is_inside(&h.rt, "client-secret") && !before);
    assert!(shows_whole(&text(&h)), "{:?}", text(&h));
}

const READ_INSPECTOR: &str = "read-inspector-scroll";
const EXPORT_INSPECTOR: &str = "export-inspector-scroll";

/// How far down the inspector viewport keyed `viewport` is scrolled.
fn inspector_offset(h: &Harness, viewport: &str) -> f32 {
    rect(&h.rt, viewport)[1] - rect(&h.rt, "inspector")[1]
}

#[test]
fn a_scrolled_read_inspector_does_not_scroll_the_export_one() {
    let tall = "line\n".repeat(200);
    let mut h = Harness::new(orders_form(), WORKSPACE_MIN);
    let (session, _) = h.start_session(4);
    h.capture(session, vec![captured("0", 1, &tall)], None);
    h.deliver(Input::Read(ReadInput::Select("p0-s1".to_owned())));
    h.press("segment1");
    h.press("archive-search-button");
    let generation = taken(&mut h, |call| match call {
        ServiceCall::SearchArchive(request) => Some(request.generation),
        _ => None,
    });
    h.deliver(Input::Archive(ArchiveInput::PageLoaded {
        generation,
        elapsed_ms: 1,
        result: Ok(page(vec![captured("0", 1, &tall)], None)),
    }));
    h.deliver(Input::Archive(ArchiveInput::Select("p0-s1".to_owned())));

    h.press("segment0");
    let [x, y, width, height] = rect(&h.rt, READ_INSPECTOR);
    h.rt.wheel(x + width / 2.0, y + height / 2.0, -60.0);
    h.settle();
    let read = inspector_offset(&h, READ_INSPECTOR);
    h.press("segment1");

    assert_eq!(read, 60.0);
    assert_eq!(inspector_offset(&h, EXPORT_INSPECTOR), 0.0);
}

/// `list`'s section with a row selected, so its inspector is open.
fn selected(list: ListSection, size: (f32, f32)) -> Harness {
    match list {
        ListSection::Read => read_selected(size),
        ListSection::Export => export_selected(size),
    }
}

fn inspector_pane(h: &mut Harness, list: ListSection) -> &mut PaneState {
    match list {
        ListSection::Read => &mut h.rt.state.read.inspector.pane,
        ListSection::Export => &mut h.rt.state.archive.inspector.pane,
    }
}

/// Stores `sidebar` and `inspector` as the widths the user set, then lets the view show them.
fn store(h: &mut Harness, list: ListSection, sidebar: f32, inspector: f32) {
    h.rt.state.sidebar.set_width(sidebar);
    inspector_pane(h, list).set_width(inspector);
    h.rt.invalidate();
    h.settle();
}

fn stored(h: &mut Harness, list: ListSection) -> (f32, f32) {
    (h.rt.state.sidebar.width(), inspector_pane(h, list).width())
}

/// The sidebar, content, and inspector widths as shown in a window `window` points wide, to the
/// whole point the fit gives (a pane spring's last hundredths of a point read as at rest).
fn shown(h: &Harness, window: f32) -> [f32; 3] {
    let [x, _, w, _] = rect(&h.rt, "content");
    [x.round(), w.round(), (window - (x + w)).round()]
}

#[rstest::rstest]
#[case::read(ListSection::Read)]
#[case::export(ListSection::Export)]
fn panes_narrow_at_the_smallest_window_and_come_back_when_it_grows(#[case] list: ListSection) {
    let mut h = selected(list, WORKSPACE_MIN);
    store(&mut h, list, SIDEBAR_MAX, INSPECTOR_MAX);

    let mut windows = vec![h.state().window_width];
    let smallest = shown(&h, WORKSPACE_MIN.0);
    h.resize(WORKSPACE_SIZE);
    windows.push(h.state().window_width);
    let grown = shown(&h, WORKSPACE_SIZE.0);
    h.resize(WORKSPACE_MIN);
    windows.push(h.state().window_width);
    let again = shown(&h, WORKSPACE_MIN.0);

    assert_eq!(
        windows,
        [
            Some(WORKSPACE_MIN.0),
            Some(WORKSPACE_SIZE.0),
            Some(WORKSPACE_MIN.0)
        ]
    );
    assert_eq!(smallest, [SIDEBAR_WIDTH, CONTENT_MIN, INSPECTOR_MIN]);
    assert_eq!(
        grown,
        [
            SIDEBAR_MAX,
            WORKSPACE_SIZE.0 - SIDEBAR_MAX - INSPECTOR_MAX,
            INSPECTOR_MAX
        ]
    );
    assert_eq!(again, smallest);
    assert_eq!(stored(&mut h, list), (SIDEBAR_MAX, INSPECTOR_MAX));
}

#[test]
fn a_drag_on_the_inspector_starts_from_the_width_it_shows() {
    let mut h = selected(ListSection::Read, WORKSPACE_MIN);
    store(&mut h, ListSection::Read, SIDEBAR_MIN, INSPECTOR_MAX);
    let before = shown(&h, WORKSPACE_MIN.0);

    h.drag("inspector-grip", 20.0);

    assert_eq!(before[2], 364.0);
    assert_eq!(shown(&h, WORKSPACE_MIN.0)[2], 344.0);
    assert_eq!(stored(&mut h, ListSection::Read), (SIDEBAR_MIN, 344.0));
}

#[test]
fn a_drag_after_the_window_grew_starts_from_the_grown_width() {
    let mut h = selected(ListSection::Read, WORKSPACE_MIN);
    store(&mut h, ListSection::Read, SIDEBAR_MAX, INSPECTOR_MAX);
    h.resize(WORKSPACE_SIZE);

    h.drag("inspector-grip", 20.0);

    assert_eq!(shown(&h, WORKSPACE_SIZE.0)[2], INSPECTOR_MAX - 20.0);
    assert_eq!(
        stored(&mut h, ListSection::Read),
        (SIDEBAR_MAX, INSPECTOR_MAX - 20.0)
    );
}

#[rstest::rstest]
#[case::inspector_wider("inspector-grip", -60.0, (SIDEBAR_MAX, INSPECTOR_MIN))]
#[case::sidebar_wider("sidebar-grip", 60.0, (SIDEBAR_WIDTH, INSPECTOR_MAX))]
fn a_pane_edge_dragged_wider_stops_at_the_content_minimum(
    #[case] grip: &str,
    #[case] dx: f32,
    #[case] stored_after: (f32, f32),
) {
    let mut h = selected(ListSection::Read, WORKSPACE_MIN);
    store(&mut h, ListSection::Read, SIDEBAR_MAX, INSPECTOR_MAX);

    h.drag(grip, dx);

    assert_eq!(
        shown(&h, WORKSPACE_MIN.0),
        [SIDEBAR_WIDTH, CONTENT_MIN, INSPECTOR_MIN]
    );
    assert_eq!(stored(&mut h, ListSection::Read), stored_after);
}

#[test]
fn an_accessibility_step_starts_from_the_width_the_sidebar_shows() {
    let mut h = selected(ListSection::Read, WORKSPACE_MIN);
    store(&mut h, ListSection::Read, SIDEBAR_MAX, INSPECTOR_MAX);

    h.rt.accessibility_action("sidebar-grip", Action::Decrement, None);
    h.settle();

    assert_eq!(
        shown(&h, WORKSPACE_MIN.0),
        [SIDEBAR_WIDTH - 8.0, CONTENT_MIN, INSPECTOR_MIN + 8.0]
    );
    assert_eq!(
        stored(&mut h, ListSection::Read),
        (SIDEBAR_WIDTH - 8.0, INSPECTOR_MAX)
    );
}

#[test]
fn closing_the_sidebar_at_the_smallest_window_stores_the_width_it_showed() {
    let mut h = selected(ListSection::Read, WORKSPACE_MIN);
    store(&mut h, ListSection::Read, SIDEBAR_MAX, INSPECTOR_MAX);

    h.press("sidebar-toggle");
    let closed = (h.state().sidebar.is_open(), h.state().sidebar.width());
    h.press("sidebar-toggle");

    assert_eq!(closed, (false, SIDEBAR_WIDTH));
    assert!(h.state().sidebar.is_open());
    assert_eq!(
        shown(&h, WORKSPACE_MIN.0),
        [SIDEBAR_WIDTH, CONTENT_MIN, INSPECTOR_MIN]
    );
}
