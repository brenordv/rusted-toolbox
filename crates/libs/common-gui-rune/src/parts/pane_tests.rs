//! A text editor inside a pane that scrolls.

use super::*;
use crate::Ds;
use crate::test_harness::{element, focus_is_inside, press_key, rect, runtime_at, settle};
use crate::tokens::ISSUE_ROOM;
use rune::{Cx, Key, Runtime};

const SIZE: (f32, f32) = (300.0, 300.0);
const PANE: &str = "pane";
const FORM: &str = "form";
const EDITOR: &str = "notes";
const ISSUE: &str = "notes-issue";
/// Taller than the pane, so the editor starts below it.
const ABOVE: f32 = 400.0;

struct Form {
    ds: Ds,
    edit: TextEdit,
}

fn view(form: &Form, _: &mut Cx<Form>) -> El {
    let k = form.ds.kit(true);
    let spec = EditorSpec {
        key: EDITOR,
        label: "Notes",
        placeholder: "Notes",
        description: None,
        invalid: true,
        height: EditorHeight::Fixed { lines: 4.0 },
        font: TYPE_MONO,
    };
    let fields = col()
        .key(FORM)
        .w_full()
        .child(el().key("first").w(80.0).h(20.0).focusable(true))
        .child(el().w_full().h(ABOVE))
        .child(lines_editor(
            k,
            spec,
            &form.edit,
            |form: &mut Form| &mut form.edit,
            |_: &mut Form, _: &KeyEvent, _: &mut Tx| false,
        ))
        .child(issue(k, "Line 1: that is not a note").key(ISSUE))
        .child(el().w_full().h(ABOVE));
    let pane = col()
        .key(PANE)
        .w_full()
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_margin(ISSUE_ROOM)
        .child(fields);
    let mut layer = Vec::new();
    show_focused_editor::<Form>(EDITOR, &form.edit, &mut layer);
    col().w_full().h_full().child(pane).children(layer)
}

fn runtime() -> Runtime<Form> {
    let form = Form {
        ds: Ds::new(),
        edit: TextEdit::new("one\ntwo"),
    };
    runtime_at(form, view, SIZE)
}

/// Presses Tab until the editor has the focus.
fn tab_to_the_editor(rt: &mut Runtime<Form>) {
    for _ in 0..3 {
        press_key(rt, Key::Tab);
        if focus_is_inside(rt, EDITOR) {
            return;
        }
    }
    panic!("Tab did not reach the editor");
}

/// Turns the wheel by `dy` over the pane.
fn wheel(rt: &mut Runtime<Form>, dy: f32) {
    rt.wheel(SIZE.0 / 2.0, 20.0, dy);
    settle(rt);
}

fn scrolled(rt: &Runtime<Form>) -> f32 {
    rect(rt, PANE)[1] - rect(rt, FORM)[1]
}

fn shows_whole(rt: &Runtime<Form>, key: &str) -> bool {
    let part = element(rt, key);
    part.visible[3] + 0.5 >= part.rect[3]
}

#[test]
fn an_editor_below_the_pane_shows_with_its_issue_once_tab_reaches_it() {
    let mut rt = runtime();
    let before = element(&rt, EDITOR).visible[3];

    tab_to_the_editor(&mut rt);

    assert!(before <= 0.0, "{before} of the editor showed before Tab");
    assert!(shows_whole(&rt, EDITOR), "{:?}", element(&rt, EDITOR));
    assert!(shows_whole(&rt, ISSUE), "{:?}", element(&rt, ISSUE));
}

#[test]
fn a_pane_scrolled_away_from_the_editor_that_has_the_focus_stays_there() {
    let mut rt = runtime();
    tab_to_the_editor(&mut rt);
    let at_the_editor = scrolled(&rt);

    wheel(&mut rt, 1_000.0);

    assert!(at_the_editor > 0.0);
    assert!(focus_is_inside(&rt, EDITOR));
    assert_eq!(scrolled(&rt), 0.0);
}

#[test]
fn a_press_on_an_editor_that_shows_in_part_leaves_the_pane_where_it_is() {
    let mut rt = runtime();
    let [_, top, _, height] = rect(&rt, EDITOR);
    wheel(&mut rt, -(top + height / 2.0 - SIZE.1));
    let before = scrolled(&rt);
    let in_part = !shows_whole(&rt, EDITOR);
    let [x, y, width, _] = rect(&rt, EDITOR);

    rt.pointer_down(x + width / 2.0, y + 12.0);
    rt.pointer_up(x + width / 2.0, y + 12.0);
    settle(&mut rt);

    assert!(in_part && focus_is_inside(&rt, EDITOR));
    assert_eq!(scrolled(&rt), before);
}
