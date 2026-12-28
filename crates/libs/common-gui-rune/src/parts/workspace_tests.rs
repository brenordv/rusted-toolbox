use super::*;
use crate::Ds;
use crate::test_harness::{a11y_node, a11y_nodes, has_key, is_disabled, rect, runtime_at};
use crate::tokens::TYPE_CAPTION;
use rune::{Cx, Runtime};
use rune_kit::Button;

const SIZE: (f32, f32) = (480.0, 360.0);
const REASON: &str = "A publish is running";
const STATUS: &str = "Not saved: the folder is read-only, and this line goes on for a while longer";

/// A toolbar control with the line that says why it is disabled, a body editor, and a footer.
struct Parts {
    ds: Ds,
    reason: Option<&'static str>,
    edit: TextEdit,
    footer_lines: usize,
}

fn view(parts: &Parts, _: &mut Cx<Parts>) -> El {
    let k = parts.ds.kit(true);
    let control = Button::new("Connect")
        .disabled(parts.reason.is_some())
        .on_press(|_: &mut Parts| {})
        .build(k)
        .key("connect")
        .description(parts.reason.unwrap_or_default());
    let editor = body_editor(
        k,
        ("body", "Message body"),
        &parts.edit,
        false,
        |parts: &mut Parts| &mut parts.edit,
        |_: &mut Parts, _: &KeyEvent, _: &mut Tx| false,
        |_: &mut Parts, _: &mut Tx| {},
    );
    let footer = row()
        .w(240.0)
        .child(footer_status(k, "status", STATUS, parts.footer_lines));
    col()
        .w_full()
        .h_full()
        .child(control)
        .child(toolbar_reason(k, parts.reason))
        .child(editor)
        .child(footer)
}

fn runtime(reason: Option<&'static str>, footer_lines: usize) -> Runtime<Parts> {
    let parts = Parts {
        ds: Ds::new(),
        reason,
        edit: TextEdit::new(""),
        footer_lines,
    };
    runtime_at(parts, view, SIZE)
}

#[test]
fn a_toolbar_reason_is_one_line_that_the_disabled_control_names_too() {
    let rt = runtime(Some(REASON), 1);

    let lines = rt
        .elements()
        .iter()
        .filter(|element| element.text.as_deref() == Some(REASON))
        .count();
    let height = rect(&rt, "toolbar-reason")[3];
    let tree = rt.accessibility_json();
    let control = a11y_node(&tree, "connect").unwrap();

    assert_eq!(lines, 1);
    assert_eq!(height, TYPE_CAPTION.line_px() + SPACE_XS);
    assert!(is_disabled(&rt, "connect"));
    assert_eq!(control["description"], REASON);
}

#[test]
fn no_toolbar_reason_takes_no_room() {
    let rt = runtime(None, 1);

    assert!(!has_key(&rt, "toolbar-reason"));
    let control = rect(&rt, "connect");
    assert_eq!(rect(&rt, "body")[1], control[1] + control[3]);
}

#[test]
fn a_body_editor_takes_its_name_and_placeholder_from_its_label() {
    let rt = runtime(None, 1);

    let tree = rt.accessibility_json();
    let input = a11y_nodes(&tree)
        .into_iter()
        .find(|node| node["name"] == "Message body")
        .unwrap();

    assert_eq!(input["placeholder"], "Message body");
}

#[rstest::rstest]
#[case::one_line(1)]
#[case::two_lines(2)]
fn a_footer_status_wraps_up_to_its_line_count(#[case] lines: usize) {
    let rt = runtime(None, lines);

    let shown = rect(&rt, "status")[3] / TYPE_CAPTION.line_px();
    assert_eq!(shown.round() as usize, lines);
}
