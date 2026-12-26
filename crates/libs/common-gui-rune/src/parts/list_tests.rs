use super::*;
use crate::Ds;
use crate::test_harness::{a11y_node, a11y_nodes, rect, runtime_at, wheel_past_the_end};
use rstest::rstest;
use rune::{Cx, Runtime};

const LIST_KEY: &str = "items";
const LABEL: &str = "Items";
const EMPTY: &str = "Nothing here yet.";
const ROOMY: (f32, f32) = (480.0, 400.0);
/// Shorter than three rows, so a `Fill` box shows its minimum.
const SHORT: (f32, f32) = (480.0, 80.0);

#[derive(Debug, Clone, Copy)]
enum Shown {
    EmptyBuilt,
    EmptyVirtual,
    ThreeBuilt,
}

struct Form {
    ds: Ds,
    shown: Shown,
    height: ListHeight,
}

fn view(form: &Form, _: &mut Cx<Form>) -> El {
    let k = form.ds.kit(true);
    let rows = match form.shown {
        Shown::EmptyBuilt => ListRows::Built(Vec::new()),
        Shown::EmptyVirtual => ListRows::Virtual {
            count: 0,
            column: col(),
        },
        Shown::ThreeBuilt => ListRows::Built(
            (0..3)
                .map(|index| {
                    row()
                        .key(format!("row-{index}"))
                        .role("group")
                        .label(format!("Row {index}"))
                        .h(CONTROL_HEIGHT)
                        .child(text(format!("row {index}")).font(TYPE_BODY))
                })
                .collect(),
        ),
    };
    col().w_full().h_full().padding(SPACE_LG).child(list_box(
        k,
        (LIST_KEY, LABEL),
        rows,
        EMPTY,
        form.height,
    ))
}

fn runtime(shown: Shown, height: ListHeight, size: (f32, f32)) -> Runtime<Form> {
    let form = Form {
        ds: Ds::new(),
        shown,
        height,
    };
    runtime_at(form, view, size)
}

fn empty_text_rect(rt: &Runtime<Form>) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|element| element.text.as_deref() == Some(EMPTY))
        .map(|element| element.rect)
        .unwrap_or_else(|| panic!("no empty text"))
}

#[rstest]
#[case::no_built_rows(Shown::EmptyBuilt)]
#[case::no_virtual_rows(Shown::EmptyVirtual)]
fn an_empty_list_centres_its_text_and_keeps_its_rows_height(#[case] shown: Shown) {
    let rt = runtime(shown, ListHeight::Rows(3.0), ROOMY);

    let [box_x, box_y, box_w, box_h] = rect(&rt, LIST_KEY);
    let [text_x, text_y, text_w, text_h] = empty_text_rect(&rt);

    assert!(
        (box_h - list_height(3.0)).abs() < 0.5,
        "the box is {box_h} tall"
    );
    assert!(
        ((text_y + text_h / 2.0) - (box_y + box_h / 2.0)).abs() < 1.0,
        "the text at {text_y}+{text_h}, the box at {box_y}+{box_h}"
    );
    assert!(
        ((text_x + text_w / 2.0) - (box_x + box_w / 2.0)).abs() < 1.0,
        "the text at {text_x}+{text_w}, the box at {box_x}+{box_w}"
    );
}

#[rstest]
#[case::no_built_rows(Shown::EmptyBuilt)]
#[case::no_virtual_rows(Shown::EmptyVirtual)]
fn an_empty_fill_list_keeps_its_minimum_rows_in_a_short_column(#[case] shown: Shown) {
    let rt = runtime(shown, ListHeight::Fill { min_rows: 3.0 }, SHORT);

    let box_h = rect(&rt, LIST_KEY)[3];

    assert!(
        box_h >= list_height(3.0) - 0.5,
        "the box is {box_h} tall, three rows are {}",
        list_height(3.0)
    );
}

#[test]
fn a_fill_list_takes_the_height_its_column_gives_it() {
    let rt = runtime(Shown::EmptyBuilt, ListHeight::Fill { min_rows: 3.0 }, ROOMY);

    let box_h = rect(&rt, LIST_KEY)[3];

    assert!(
        (box_h - (ROOMY.1 - 2.0 * SPACE_LG)).abs() < 0.5,
        "the box is {box_h} tall"
    );
}

/// A page taller than the window that scrolls, with a two-row list of three rows at its top.
fn page_view(form: &Form, _: &mut Cx<Form>) -> El {
    let k = form.ds.kit(true);
    let rows = (0..3)
        .map(|index| el().key(format!("row-{index}")).h(CONTROL_HEIGHT))
        .collect();
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list_box(
            k,
            (LIST_KEY, LABEL),
            ListRows::Built(rows),
            EMPTY,
            form.height,
        ))
        .child(el().key("rest").w_full().h(1_000.0))
}

#[test]
fn the_wheel_at_the_end_of_a_list_leaves_the_page_where_it_is() {
    let form = Form {
        ds: Ds::new(),
        shown: Shown::ThreeBuilt,
        height: ListHeight::Rows(2.0),
    };
    let mut rt = runtime_at(form, page_view, ROOMY);
    let list_top = rect(&rt, LIST_KEY)[1];
    let row_top = rect(&rt, "row-0")[1];

    wheel_past_the_end(&mut rt, LIST_KEY);

    assert!(rect(&rt, "row-0")[1] < row_top, "the list did not scroll");
    assert_eq!(rect(&rt, LIST_KEY)[1], list_top, "the page scrolled");
}

#[test]
fn built_rows_sit_in_a_group_named_by_the_label() {
    let rt = runtime(Shown::ThreeBuilt, ListHeight::Rows(3.0), ROOMY);

    let tree = crate::test_harness::a11y_json(&rt);
    let group = a11y_node(&tree, LIST_KEY).unwrap_or_else(|| panic!("no list in {tree}"));
    let inside = a11y_nodes(group);

    assert_eq!(group["role"], "group");
    assert_eq!(group["name"], LABEL);
    for index in 0..3 {
        assert!(
            inside
                .iter()
                .any(|node| node["name"] == format!("Row {index}")),
            "row {index} is not in the list: {group}"
        );
    }
    assert!(
        !rt.elements()
            .iter()
            .any(|element| element.text.as_deref() == Some(EMPTY))
    );
}
