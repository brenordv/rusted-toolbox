use super::*;
use crate::list::ROW_CAP;
use crate::test_records::{TestRecord, captured};
use crate::views::test_support::{ListApp, Section};
use common_gui_rune::test_harness::{
    deliver, focused_key, has_key, has_text, press, press_key, rect, runtime_at, type_into,
};
use rune::{Cx, Runtime, col, el};

const SIZE: (f32, f32) = (960.0, 600.0);
const LIST: &str = "the-list";

/// The live list of a [`ListApp`], whose rebuilds are not run.
struct Live;

impl LiveListSlot<ListApp, TestRecord> for Live {
    fn list(app: &ListApp) -> &LiveList<TestRecord> {
        &app.live.list
    }

    fn list_mut(app: &mut ListApp) -> &mut LiveList<TestRecord> {
        &mut app.live.list
    }

    fn edited(app: &mut ListApp) {
        app.side_mut(Section::Live).list.search_edited();
    }

    fn cleared(app: &mut ListApp) {
        app.side_mut(Section::Live).list.search_cleared();
    }
}

fn view(app: &ListApp, _: &mut Cx<ListApp>) -> El {
    use crate::views::list::ListHost;
    let k = app.kit(true);
    let mut area = col()
        .w_full()
        .h_full()
        .child(search_bar::<ListApp, TestRecord, Live>(app, k, LIST));
    if let Some(caption) = evicted_caption(k, &app.live.list) {
        area = area.child(caption);
    }
    let list = el().key(LIST).w(100.0).h(100.0).focusable(true);
    rune_kit::root(area.child(list), Vec::new())
}

fn bar() -> Runtime<ListApp> {
    runtime_at(ListApp::with_rows(3), view, SIZE)
}

/// What the live list searches for, when a search is on.
fn mode(rt: &Runtime<ListApp>) -> Option<&'static str> {
    match rt.state.live.list.search() {
        SearchState::Off => None,
        SearchState::Active { last_good, .. } => Some(last_good.mode()),
    }
}

#[test]
fn typing_searches_and_escape_clears_the_field() {
    let mut rt = bar();

    type_into(&mut rt, SEARCH_KEY, "body");
    let searching = mode(&rt);
    let counted = has_text(&rt, "3 of 3");
    press_key(&mut rt, Key::Escape);

    assert_eq!(searching, Some("contains"));
    assert!(counted);
    assert_eq!(mode(&rt), None);
    assert!(rt.state.live.list.search_edit.text.is_empty());
    assert!(!has_text(&rt, "3 of 3"));
}

#[test]
fn down_in_the_field_moves_focus_to_the_list() {
    let mut rt = bar();
    press(&mut rt, SEARCH_KEY);

    press_key(&mut rt, Key::Down);

    assert_eq!(focused_key(&rt).as_deref(), Some(LIST));
}

#[test]
fn the_regex_toggle_searches_again_as_a_pattern() {
    let mut rt = bar();
    type_into(&mut rt, SEARCH_KEY, "body");

    press(&mut rt, "search-regex");
    let on = mode(&rt);
    press(&mut rt, "search-regex");

    assert_eq!(on, Some("regex"));
    assert_eq!(mode(&rt), Some("contains"));
}

#[test]
fn an_invalid_pattern_shows_its_error_cut_short() {
    let mut rt = bar();
    press(&mut rt, "search-regex");

    type_into(&mut rt, SEARCH_KEY, &format!("({}", "x".repeat(400)));

    let error = rt.state.live.list.search_error.clone().unwrap();
    let shown = error_preview(&error);
    assert!(shown.cut);
    assert!(has_text(&rt, &shown.shown));
    assert!(!has_text(&rt, &error));
}

#[test]
fn a_bar_that_does_not_wrap_shows_the_error_beside_the_field() {
    let mut rt = bar();
    press(&mut rt, "search-regex");
    let list_top = rect(&rt, LIST)[1];

    type_into(&mut rt, SEARCH_KEY, "(");

    let toggle = rect(&rt, "search-regex");
    let error = rt
        .elements()
        .into_iter()
        .find(|element| {
            element
                .text
                .as_deref()
                .is_some_and(|text| text.starts_with("Invalid regular expression"))
        })
        .unwrap();
    assert!(error.rect[0] >= toggle[0] + toggle[2]);
    assert_eq!(rect(&rt, LIST)[1], list_top);
}

#[test]
fn the_caption_counts_the_rows_left_once_older_ones_are_gone() {
    let mut rt = bar();
    let caption = "Older messages are in the archive.";
    let before = has_text(&rt, caption);

    deliver(&mut rt, |app, _| {
        let list = &mut app.live.list;
        for sequence in 0..ROW_CAP as i64 {
            list.push(captured("1", sequence, "x"), None);
        }
        list.flush();
        true
    });

    assert!(!before);
    assert!(has_text(
        &rt,
        &format!("Showing the latest 5,000. {caption}")
    ));
    assert!(has_key(&rt, "list-toolbar"));
}
