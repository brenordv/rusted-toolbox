use super::*;
use crate::Ds;
use crate::parts::{LineFieldSpec, line_field};
use crate::tokens::TYPE_METRIC;
use rstest::rstest;
use rune::{FileDialogOptions, FileDialogResult, ScrollSpec, TextEdit, col, el, row};
use rune_kit::{Button, ButtonVariant, RollingText};
use std::path::PathBuf;

const FIELD_KEY: &str = "name";
const OPEN_KEY: &str = "open";
const COPY_KEY: &str = "copy";
const NOTE_KEY: &str = "note";
const SIZE: (f32, f32) = (360.0, 240.0);

struct Form {
    ds: Ds,
    name: TextEdit,
    picked: Vec<FileDialogResult>,
    posted: usize,
}

fn view(form: &Form, _: &mut Cx<Form>) -> El {
    let k = form.ds.kit(true);
    let open = Button::new("Open…")
        .variant(ButtonVariant::Neutral)
        .on_press(|_: &mut Form, tx: &mut Tx| {
            tx.open_file(
                FileDialogOptions {
                    title: "Open a file".to_owned(),
                    ..FileDialogOptions::default()
                },
                |form: &mut Form, answer: FileDialogResult, _: &mut Tx| form.picked.push(answer),
            );
        })
        .build(k)
        .key(OPEN_KEY);
    let copy = Button::new("Copy")
        .variant(ButtonVariant::Ghost)
        .on_press(|form: &mut Form, tx: &mut Tx| tx.copy(form.name.text.to_string()))
        .build(k)
        .key(COPY_KEY);
    col()
        .w_full()
        .h_full()
        .child(line_field(
            k,
            LineFieldSpec {
                key: FIELD_KEY,
                label: "Name",
                placeholder: "",
                issue: None,
            },
            &form.name,
            |form: &mut Form| &mut form.name,
            |_: &mut Form, _: &KeyEvent, _: &mut Tx| false,
            |_: &mut Form, _: &mut Tx| {},
        ))
        .child(open)
        .child(copy)
        .child(rune::text("Not a field").key(NOTE_KEY))
}

fn runtime() -> Runtime<Form> {
    runtime_at(
        Form {
            ds: Ds::new(),
            name: TextEdit::new("old text"),
            picked: Vec::new(),
            posted: 0,
        },
        view,
        SIZE,
    )
}

#[test]
fn type_into_replaces_what_the_field_held() {
    let mut rt = runtime();

    type_into(&mut rt, FIELD_KEY, "new");

    assert_eq!(rt.state.name.text, "new");
    assert!(focus_is_inside(&rt, FIELD_KEY));
}

#[test]
#[should_panic(expected = "note did not take focus")]
fn type_into_fails_naming_the_key_when_focus_does_not_land() {
    let mut rt = runtime();

    type_into(&mut rt, NOTE_KEY, "text");
}

#[test]
fn answer_dialog_hands_the_path_to_the_dialogs_callback() {
    let mut rt = runtime();
    press(&mut rt, OPEN_KEY);
    let path = PathBuf::from("picked.txt");

    answer_dialog(&mut rt, FileDialogKind::Open, Some(&path));

    assert_eq!(rt.state.picked, vec![Ok(Some(path))]);
}

#[test]
#[should_panic(expected = "the dialog showing is not Open")]
fn answer_dialog_fails_when_no_dialog_shows() {
    let mut rt = runtime();

    answer_dialog(&mut rt, FileDialogKind::Open, None);
}

#[test]
#[should_panic(expected = "the dialog showing is not Save")]
fn answer_dialog_fails_when_another_kind_shows() {
    let mut rt = runtime();
    press(&mut rt, OPEN_KEY);

    answer_dialog(&mut rt, FileDialogKind::Save, None);
}

#[test]
fn a_memory_clipboard_holds_what_the_app_copied() {
    let mut rt = runtime();
    let clipboard = use_memory_clipboard(&mut rt);

    press(&mut rt, COPY_KEY);

    assert_eq!(clipboard_text(&clipboard).as_deref(), Some("old text"));
}

#[test]
fn deliver_applies_the_post_and_settles() {
    let mut rt = runtime();

    deliver(&mut rt, |form: &mut Form, _| {
        form.posted += 1;
        true
    });

    assert_eq!(rt.state.posted, 1);
}

#[test]
fn bottom_is_where_the_element_ends() {
    let rt = runtime();

    let [_, y, _, height] = rect(&rt, OPEN_KEY);

    assert_eq!(bottom(&rt, OPEN_KEY), y + height);
}

#[rstest]
#[case::a_shared_corner([120.0, 110.0, 30.0, 20.0], true)]
#[case::one_inside_the_other([110.0, 105.0, 5.0, 5.0], true)]
#[case::touching_on_the_left([80.0, 100.0, 20.0, 20.0], false)]
#[case::touching_on_the_right([130.0, 100.0, 20.0, 20.0], false)]
#[case::touching_at_the_top([100.0, 90.0, 30.0, 10.0], false)]
#[case::touching_at_the_bottom([100.0, 120.0, 30.0, 10.0], false)]
fn boxes_overlap_only_where_they_share_area(#[case] other: [f32; 4], #[case] expected: bool) {
    let card = [100.0, 100.0, 30.0, 20.0];

    assert_eq!(
        [overlap(card, other), overlap(other, card)],
        [expected, expected]
    );
}

/// A card 100 wide, away from the window's edge, that holds three texts: one that ends inside it,
/// one that ends half a point past its right edge, and one that ends a point past it.
fn card_view(_: &(), _: &mut Cx<()>) -> El {
    let line = |text: &'static str, width: f32| rune::text(text).w(width);
    let card = col()
        .key("card")
        .w(100.0)
        .child(line("shorter", 60.0))
        .child(line("half a point over", 100.5))
        .child(line("a point over", 101.0));
    row().child(el().w(40.0)).child(card)
}

#[test]
fn texts_past_the_right_edge_names_those_that_end_more_than_half_a_point_over() {
    let rt = runtime_at((), card_view, SIZE);

    assert_eq!(texts_past_the_right_edge(&rt, "card"), ["a point over"]);
}

/// A block `loose` tall, a block taller than the window inside a viewport `viewport` tall, and a
/// pane at the right edge, `pane` wide, that holds a wider block.
struct Tall {
    loose: f32,
    viewport: f32,
    pane: f32,
}

fn tall_view(tall: &Tall, _: &mut Cx<Tall>) -> El {
    let scroller = col()
        .key("scroller")
        .grow(1.0)
        .min_w(0.0)
        .h(tall.viewport)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(el().key("scrolled").w_full().h(1_000.0));
    row()
        .w_full()
        .h_full()
        .child(el().key("loose").w(10.0).h(tall.loose))
        .child(scroller)
        .child(
            col()
                .key("pane")
                .w(tall.pane)
                .h_full()
                .child(el().key("held").w(50.0).h(20.0)),
        )
}

#[rstest]
#[case::all_inside(SIZE.1, SIZE.1, 0.0, &[])]
#[case::a_loose_block(SIZE.1 + 10.0, SIZE.1, 0.0, &["loose"])]
#[case::a_viewport(SIZE.1, SIZE.1 + 10.0, 0.0, &["scroller"])]
#[case::a_part_of_an_open_pane(SIZE.1, SIZE.1, 20.0, &["held"])]
fn past_the_window_names_what_no_scroll_can_bring_into_view(
    #[case] loose: f32,
    #[case] viewport: f32,
    #[case] pane: f32,
    #[case] expected: &[&str],
) {
    let state = Tall {
        loose,
        viewport,
        pane,
    };
    let rt = runtime_at(state, tall_view, SIZE);

    let past = past_the_window(&rt, SIZE);

    let named: Vec<&str> = past
        .iter()
        .filter_map(|line| line.split_once(": ")?.0.rsplit('/').next())
        .collect();
    assert_eq!(named, expected, "{past:?}");
}

/// A rolling number whose box starts at `at`.
struct Rolling {
    ds: Ds,
    at: (f32, f32),
}

fn rolling_view(rolling: &Rolling, _: &mut Cx<Rolling>) -> El {
    let (x, y) = rolling.at;
    let number = RollingText::new("number", "1,234")
        .value(1_234.0)
        .font(TYPE_METRIC)
        .build(rolling.ds.kit(true));
    col()
        .child(el().w(1.0).h(y))
        .child(row().child(el().w(x).h(1.0)).child(number))
}

#[rstest]
#[case::inside((20.0, 0.0), (false, false))]
#[case::past_the_bottom((20.0, SIZE.1 - 4.0), (true, false))]
#[case::past_the_right((SIZE.0 - 4.0, 0.0), (true, true))]
fn past_the_window_judges_a_rolling_number_by_its_box_and_its_parts_by_their_width(
    #[case] at: (f32, f32),
    #[case] expected: (bool, bool),
) {
    let rt = runtime_at(Rolling { ds: Ds::new(), at }, rolling_view, SIZE);

    let past = past_the_window(&rt, SIZE);

    let number = element(&rt, "number").path;
    let of_number = past
        .iter()
        .any(|line| line.starts_with(&format!("{number}: ")));
    let of_a_part = past
        .iter()
        .any(|line| line.starts_with(&format!("{number}/")));
    assert_eq!((of_number, of_a_part), expected, "{past:?}");
}

#[test]
fn an_enabled_button_does_not_read_as_disabled() {
    let rt = runtime();

    assert!(!is_disabled(&rt, OPEN_KEY));
}
