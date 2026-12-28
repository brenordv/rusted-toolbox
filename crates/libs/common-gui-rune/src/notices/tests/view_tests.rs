use super::*;
use crate::Ds;
use crate::keys::is_chord;
use crate::test_harness::{
    bottom, clipboard_text, focus_is_inside, focused_key, has_key, inside_window, label_of, press,
    press_key, rect, runtime_at, runtime_with_keys, settle, use_memory_clipboard,
};
use crate::toast::{TOAST_INSET_BOTTOM, card_key, close_key, details_key};
use crate::tokens::SPACE_SM;
use rune::{Cx, El, Key, KeyEvent, Mods, Runtime, ScrollSpec, Tx, col};

const SIZE: (f32, f32) = (960.0, 600.0);
const OPEN_KEY: &str = "open-details";

/// An app that is nothing but its notices.
struct Host {
    ds: Ds,
    notices: Notices,
}

impl NoticeHost for Host {
    fn notices(&self) -> &Notices {
        &self.notices
    }

    fn notice(&mut self, input: NoticeInput) {
        let before = self.notices.mark();
        match input {
            NoticeInput::Toast(input) => {
                self.notices.toast_input(input, false);
            }
            NoticeInput::ShowDetails { title, text, toast } => {
                self.notices.show_details(title, &text, toast);
            }
            NoticeInput::CloseDetails => {
                self.notices.close_details();
            }
            NoticeInput::DetailsCopied(at) => {
                self.notices.details_copied(at);
            }
        }
        self.notices.settle(before);
    }
}

fn view(host: &Host, cx: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    toast_stack(host, cx, k, None, &mut layer);
    details_sheet(host, k, &mut layer);
    let body = col().w_full().h_full().child(details_button(
        k,
        OPEN_KEY,
        |host: &mut Host, _: &mut Tx| {
            host.notice(NoticeInput::ShowDetails {
                title: "Couldn't connect".to_owned(),
                text: "refused".to_owned(),
                toast: None,
            });
        },
    ));
    rune_kit::root(body, layer)
}

fn keys(host: &mut Host, key: &KeyEvent, tx: &mut Tx) -> bool {
    if is_chord("alt+t", key, tx) {
        return fan_out_toasts(host, tx);
    }
    fold_toasts_on_escape(host, key, tx)
}

fn host(notices: Notices) -> Host {
    Host {
        ds: Ds::new(),
        notices,
    }
}

fn long(name: &str) -> String {
    format!("{name}: {}", "word ".repeat(60))
}

/// Three danger cards too long for a card, oldest first: a, b, c.
fn long_three() -> Notices {
    let mut n = Notices::default();
    for name in ["a", "b", "c"] {
        n.toast(ToastKind::Danger, long(name));
    }
    n
}

fn front(rt: &Runtime<Host>) -> u64 {
    rt.state.notices.toasts().front().unwrap().id
}

fn hotkey(rt: &mut Runtime<Host>) {
    rt.key(KeyEvent {
        key: Key::Text("t".into()),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
    });
    settle(rt);
}

#[rstest]
#[case::info(ToastKind::Info, None, "Done")]
#[case::danger(ToastKind::Danger, None, "Something failed")]
#[case::its_own_title(ToastKind::Info, Some("Profile saved"), "Profile saved")]
fn a_card_is_named_by_its_title_or_its_kind(
    #[case] kind: ToastKind,
    #[case] title: Option<&'static str>,
    #[case] expected: &str,
) {
    let mut n = Notices::default();
    n.toast_titled(kind, title, "text".to_owned());

    let rt = runtime_at(host(n), view, SIZE);

    assert_eq!(
        label_of(&rt, &card_key(front(&rt))).as_deref(),
        Some(expected)
    );
}

#[test]
fn close_removes_the_card() {
    let mut n = Notices::default();
    danger(&mut n, "broken");
    let mut rt = runtime_at(host(n), view, SIZE);

    let id = front(&rt);
    press(&mut rt, &close_key(id));

    assert!(rt.state.notices.toasts().entries().is_empty());
    assert!(!has_key(&rt, "toast-stack"));
}

#[test]
fn view_details_opens_the_whole_text_and_copy_error_copies_it() {
    let mut rt = runtime_at(host(long_three()), view, SIZE);
    let clipboard = use_memory_clipboard(&mut rt);
    let id = front(&rt);

    press(&mut rt, &details_key(id));
    let opened = rt.state.notices.details().cloned().unwrap();
    press(&mut rt, COPY_KEY);

    assert_eq!(opened.title, "Error details");
    assert_eq!(opened.toast, Some(id));
    assert_eq!(clipboard_text(&clipboard), Some(opened.text));
    assert_eq!(label_of(&rt, COPY_KEY).as_deref(), Some("Copied"));
}

#[test]
fn a_details_button_opens_the_sheet_and_done_closes_it() {
    let mut rt = runtime_at(host(Notices::default()), view, SIZE);

    press(&mut rt, OPEN_KEY);
    let open = has_key(&rt, DONE_KEY);
    press(&mut rt, DONE_KEY);

    assert!(open);
    assert_eq!(rt.state.notices.details(), None);
}

#[test]
fn the_hotkey_fans_out_onto_the_front_card_and_escape_folds() {
    let mut rt = runtime_with_keys(host(long_three()), view, keys, SIZE);
    let id = front(&rt);

    hotkey(&mut rt);
    let fanned = rt.state.notices.toasts().stack();
    let on_front = focus_is_inside(&rt, &card_key(id));
    press_key(&mut rt, Key::Escape);

    assert_eq!(fanned, ToastStackState::Expanded);
    assert!(on_front);
    assert_eq!(
        rt.state.notices.toasts().stack(),
        ToastStackState::Collapsed
    );
}

/// [`view`]'s toasts over an open sheet of one line, which ends far over the window's foot.
fn view_under_a_sheet(host: &Host, cx: &mut Cx<Host>) -> El {
    under_a_sheet(host, cx, col().child(rune::text("body")))
}

/// [`view`]'s toasts over a sheet whose form is taller than the window, so its footer is at the
/// window's foot.
fn view_under_a_tall_sheet(host: &Host, cx: &mut Cx<Host>) -> El {
    let form = col()
        .key("form-scroll")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(col().w_full().h(2_000.0));
    under_a_sheet(host, cx, form)
}

fn under_a_sheet(host: &Host, cx: &mut Cx<Host>, body: El) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    crate::parts::sheet(
        k,
        crate::parts::SheetFrame {
            key: "form",
            title: "Form",
            width: 400.0,
        },
        |_: &mut Host, _: &mut Tx| {},
        body,
        rune::row().child(details_button(k, OPEN_KEY, |_: &mut Host, _: &mut Tx| {})),
        &mut layer,
    );
    toast_stack(host, cx, k, Some("form"), &mut layer);
    rune_kit::root(col(), layer)
}

#[test]
fn over_a_tall_sheet_the_stack_stands_on_its_footer_folded_and_fanned_out() {
    let mut rt = runtime_with_keys(host(long_three()), view_under_a_tall_sheet, keys, SIZE);
    let footer = rect(&rt, "footer");
    let folded = rect(&rt, "toast-stack");

    hotkey(&mut rt);

    let fanned = rect(&rt, "toast-stack");
    assert!(inside_window(footer, SIZE), "{footer:?}");
    assert!(fanned[3] > folded[3], "{folded:?} {fanned:?}");
    for stack in [folded, fanned] {
        let gap = footer[1] - (stack[1] + stack[3]);
        assert!((gap - SPACE_SM).abs() < 0.05, "{stack:?} {footer:?}");
    }
}

#[test]
fn a_stack_that_meets_a_footer_only_when_fanned_out_does_not_move_off_it() {
    let mut rt = runtime_with_keys(host(long_three()), view_under_a_sheet, keys, SIZE);
    let folded = rect(&rt, "toast-stack");

    hotkey(&mut rt);

    let fanned = rect(&rt, "toast-stack");
    let foot = |[_, y, _, height]: [f32; 4]| y + height;
    assert!(fanned[3] > folded[3], "{folded:?} {fanned:?}");
    assert!(
        (foot(folded) - foot(fanned)).abs() < 0.05,
        "{folded:?} {fanned:?}"
    );
}

#[rstest]
#[case::no_sheet(view)]
#[case::a_sheet_it_does_not_meet(view_under_a_sheet)]
fn a_stack_that_meets_no_footer_stands_at_its_usual_place(
    #[case] view: fn(&Host, &mut Cx<Host>) -> El,
) {
    let mut notices = Notices::default();
    danger(&mut notices, "broken");

    let rt = runtime_at(host(notices), view, SIZE);

    assert_eq!(bottom(&rt, "toast-stack"), SIZE.1 - TOAST_INSET_BOTTOM);
}

fn shift_tab(rt: &mut Runtime<Host>) {
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    settle(rt);
}

/// The controls of [`long_three`]'s cards from the front card up, each card's View details
/// before its Close.
fn controls_from_the_front(rt: &Runtime<Host>) -> Vec<String> {
    let entries = rt.state.notices.toasts().entries();
    entries
        .iter()
        .rev()
        .flat_map(|entry| [details_key(entry.id), close_key(entry.id)])
        .collect()
}

#[rstest]
#[case::alone(view)]
#[case::over_a_sheet(view_under_a_sheet)]
fn tab_goes_from_the_front_card_up_the_deck_and_shift_tab_back(
    #[case] view: fn(&Host, &mut Cx<Host>) -> El,
) {
    let mut rt = runtime_with_keys(host(long_three()), view, keys, SIZE);
    let controls = controls_from_the_front(&rt);

    hotkey(&mut rt);
    let mut forward = vec![focused_key(&rt).unwrap()];
    for _ in 1..controls.len() {
        press_key(&mut rt, Key::Tab);
        forward.push(focused_key(&rt).unwrap());
    }
    let mut back = vec![focused_key(&rt).unwrap()];
    for _ in 1..controls.len() {
        shift_tab(&mut rt);
        back.push(focused_key(&rt).unwrap());
    }

    assert_eq!(forward, controls);
    back.reverse();
    assert_eq!(back, controls);
}

#[test]
fn tab_past_the_last_card_goes_back_into_the_sheet() {
    let mut rt = runtime_with_keys(host(long_three()), view_under_a_sheet, keys, SIZE);

    hotkey(&mut rt);
    for _ in 0..controls_from_the_front(&rt).len() {
        press_key(&mut rt, Key::Tab);
    }

    assert!(focus_is_inside(&rt, "form-dialog"));
}

#[test]
fn shift_tab_on_the_first_control_goes_back_into_the_sheet() {
    let mut rt = runtime_with_keys(host(long_three()), view_under_a_sheet, keys, SIZE);

    hotkey(&mut rt);
    let started_on = focused_key(&rt);
    shift_tab(&mut rt);

    assert_eq!(started_on.as_ref(), controls_from_the_front(&rt).first());
    assert!(
        focus_is_inside(&rt, "form-dialog"),
        "focus: {:?}",
        focused_key(&rt)
    );
}

#[test]
fn the_hotkey_with_no_toast_leaves_focus_alone() {
    let mut rt = runtime_with_keys(host(Notices::default()), view, keys, SIZE);

    hotkey(&mut rt);

    assert_eq!(focused_key(&rt), None);
}

#[test]
fn closing_details_whose_card_was_pushed_out_moves_focus_to_the_front_card() {
    let mut rt = runtime_with_keys(host(long_three()), view, keys, SIZE);
    hotkey(&mut rt);
    let opener = rt.state.notices.toasts().entries()[0].id;
    press(&mut rt, &details_key(opener));
    let held = rt.state.notices.toast_hold();
    danger(&mut rt.state.notices, "d");

    press(&mut rt, DONE_KEY);

    assert_eq!(held, Some(opener));
    let front = front(&rt);
    assert_eq!(rt.state.notices.toasts().front().unwrap().options.text, "d");
    assert!(focus_is_inside(&rt, &card_key(front)));
}
