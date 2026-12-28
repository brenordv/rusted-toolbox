use super::*;
use crate::Ds;
use crate::test_harness::{
    a11y_json, a11y_node, deliver, focused_key, is_disabled, press, press_key, runtime_at,
};
use rstest::rstest;
use rune::{Cx, Key, Runtime};
use rune_kit::{Button, ButtonVariant};

const SIZE: (f32, f32) = (320.0, 120.0);
const SAVE_KEY: &str = "save";
const CLOSE_KEY: &str = "close";

/// How a button shows that its work goes on.
#[derive(Clone, Copy, Debug)]
enum Look {
    Disabled,
    Loading,
}

/// A button that works from its press until `busy` is false again, before another button.
struct Host {
    ds: Ds,
    look: Look,
    keeps_focus: bool,
    busy: bool,
    presses: usize,
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let save = Button::new("Save").on_press(|host: &mut Host| {
        host.presses += 1;
        host.busy = true;
    });
    let save = match host.look {
        Look::Disabled => save.disabled(host.busy),
        Look::Loading if host.busy => save.variant(ButtonVariant::Loading),
        Look::Loading => save,
    };
    let save = save
        .build(k)
        .key(SAVE_KEY)
        .keep_focus_while(host.busy && host.keeps_focus);
    let close = Button::new("Close")
        .on_press(|_: &mut Host| {})
        .build(k)
        .key(CLOSE_KEY);
    row().gap(SPACE_SM).child(save).child(close)
}

fn window(look: Look, keeps_focus: bool) -> Runtime<Host> {
    let host = Host {
        ds: Ds::new(),
        look,
        keeps_focus,
        busy: false,
        presses: 0,
    };
    runtime_at(host, view, SIZE)
}

fn set_busy(rt: &mut Runtime<Host>, busy: bool) {
    deliver(rt, move |host, _| {
        host.busy = busy;
        true
    });
}

/// Where and how each instance of the window draws.
fn painted(rt: &Runtime<Host>) -> Vec<String> {
    rt.instances
        .iter()
        .map(|instance| format!("{:?}", (instance.rect, instance.fill, instance.clip)))
        .collect()
}

#[rstest]
fn a_busy_button_keeps_the_focus_and_ignores_every_press(
    #[values(Look::Disabled, Look::Loading)] look: Look,
) {
    let mut rt = window(look, true);
    let space = Key::Text(" ".to_owned());

    press(&mut rt, SAVE_KEY);
    let focus_while_busy = focused_key(&rt);
    press(&mut rt, SAVE_KEY);
    press_key(&mut rt, space.clone());
    let presses_while_busy = rt.state.presses;
    set_busy(&mut rt, false);
    let focus_after = focused_key(&rt);
    press_key(&mut rt, space);

    assert_eq!(focus_while_busy.as_deref(), Some(SAVE_KEY));
    assert_eq!(presses_while_busy, 1);
    assert_eq!(focus_after.as_deref(), Some(SAVE_KEY));
    assert_eq!(rt.state.presses, 2);
}

#[rstest]
fn a_busy_button_reads_as_disabled_and_offers_no_click(
    #[values(Look::Disabled, Look::Loading)] look: Look,
) {
    let mut rt = window(look, true);
    set_busy(&mut rt, true);

    let tree = a11y_json(&rt);
    let node = a11y_node(&tree, SAVE_KEY).unwrap();

    assert!(is_disabled(&rt, SAVE_KEY));
    assert!(
        !node["actions"]
            .as_array()
            .is_some_and(|actions| actions.iter().any(|action| action == "click")),
        "{node}"
    );
}

#[test]
fn a_busy_button_that_keeps_the_focus_looks_like_a_disabled_one() {
    let mut keeps = window(Look::Disabled, true);
    let mut plain = window(Look::Disabled, false);
    let at_rest = painted(&keeps);
    set_busy(&mut keeps, true);
    set_busy(&mut plain, true);

    assert_eq!(painted(&keeps), painted(&plain));
    assert_ne!(painted(&keeps), at_rest);
}

#[test]
fn a_busy_button_takes_no_focus_from_the_control_that_has_it() {
    let mut rt = window(Look::Disabled, true);
    press(&mut rt, CLOSE_KEY);

    set_busy(&mut rt, true);

    assert_eq!(focused_key(&rt).as_deref(), Some(CLOSE_KEY));
}
