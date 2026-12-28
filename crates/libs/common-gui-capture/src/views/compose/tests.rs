use super::*;
use crate::views::test_support::press_labeled;
use common_gui_rune::Ds;
use common_gui_rune::keys::is_chord;
use common_gui_rune::test_harness::{
    command, deliver, focus_is_inside, has_key, has_text, press, press_key, runtime_at, settle,
};
use rstest::rstest;
use rune::{Cx, Key, Runtime};
use rune_kit::root;

const SIZE: (f32, f32) = (960.0, 600.0);

const EVENT_WORDS: ComposeWords = ComposeWords {
    one: "event",
    many: "events",
    body_over_cap: "too large",
};
const MESSAGE_WORDS: ComposeWords = ComposeWords {
    one: "message",
    many: "messages",
    body_over_cap: "too large",
};

const TEMPLATE_KEYS: TemplateKeys = TemplateKeys {
    switch: "t-switch",
    placeholders: "t-placeholders",
    list: "t-list",
    sample: "t-sample",
    regenerate: "t-regenerate",
    area: "t-area",
};
const PACING_KEYS: PacingKeys = PacingKeys {
    count: "t-count",
    pacing: "t-pacing",
    paced: "t-paced",
    interval: "t-interval",
};
/// The Pacing select's button and its open list.
const PACING_TRIGGER: &str = "t-pacing-trigger";
const PACING_LIST: &str = "t-pacing-content";

/// An app that is one composer's fields, counting the presses of its own shortcut.
struct Host {
    ds: Ds,
    words: &'static ComposeWords,
    composer: BodyComposer,
    sent: u32,
}

struct Slot;

impl ComposerSlot<Host> for Slot {
    fn composer(host: &Host) -> &BodyComposer {
        &host.composer
    }

    fn composer_mut(host: &mut Host) -> &mut BodyComposer {
        &mut host.composer
    }
}

fn send_on_mod_enter(host: &mut Host, key: &KeyEvent, tx: &mut Tx) -> bool {
    let sends = is_chord("mod+enter", key, tx);
    if sends {
        host.sent += 1;
    }
    sends
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let fields = pacing_fields::<Host, Slot>(
        host,
        k,
        &mut layer,
        &host.composer.issues(),
        &PACING_KEYS,
        host.words,
        send_on_mod_enter,
    );
    let mut form = col()
        .w(SIDEBAR_FIELD_WIDTH)
        .child(template_switch::<Host, Slot>(
            host,
            k,
            &mut layer,
            &TEMPLATE_KEYS,
        ))
        .children(fields);
    if let Some(sample) = template_sample::<Host, Slot>(host, k, &TEMPLATE_KEYS, host.words) {
        form = form.child(sample);
    }
    root(form, layer)
}

fn showing(words: &'static ComposeWords, edit: impl FnOnce(&mut BodyComposer)) -> Runtime<Host> {
    let mut composer = BodyComposer::new(words);
    edit(&mut composer);
    let host = Host {
        ds: Ds::new(),
        words,
        composer,
        sent: 0,
    };
    runtime_at(host, view, SIZE)
}

#[rstest]
#[case::count(PACING_KEYS.count)]
#[case::interval(PACING_KEYS.interval)]
fn a_shortcut_of_the_app_works_while_a_field_has_focus(#[case] field: &'static str) {
    let mut rt = showing(&MESSAGE_WORDS, |composer| {
        composer.pacing = PacingChoice::Paced;
    });
    press(&mut rt, field);
    let focused = focus_is_inside(&rt, field);

    command(&mut rt, Key::Enter);

    assert!(focused);
    assert_eq!(rt.state.sent, 1);
}

#[test]
fn a_key_the_app_does_not_take_reaches_the_field() {
    let mut rt = showing(&MESSAGE_WORDS, |_| {});
    press(&mut rt, PACING_KEYS.count);

    let before = rt.state.composer.count.text.clone();

    press_key(&mut rt, Key::End);
    press_key(&mut rt, Key::Backspace);

    assert_eq!(before, "1");
    assert_eq!(rt.state.composer.count.text, "");
    assert_eq!(rt.state.sent, 0);
}

#[rstest]
#[case::events(&EVENT_WORDS, "One event per interval, start to start")]
#[case::messages(&MESSAGE_WORDS, "One message per interval, start to start")]
fn the_interval_and_its_note_show_only_while_paced(
    #[case] words: &'static ComposeWords,
    #[case] note: &str,
) {
    let mut rt = showing(words, |_| {});
    let batched = has_key(&rt, PACING_KEYS.interval) || has_text(&rt, note);

    deliver(&mut rt, |host, _| {
        host.composer.pacing = PacingChoice::Paced;
        true
    });

    assert!(!batched);
    assert!(has_key(&rt, PACING_KEYS.paced) && has_key(&rt, PACING_KEYS.interval));
    assert!(has_text(&rt, note));
}

#[test]
fn a_picked_pacing_shows_its_field_and_closes_the_list() {
    let mut rt = showing(&MESSAGE_WORDS, |_| {});
    press(&mut rt, PACING_TRIGGER);
    let open = has_key(&rt, PACING_LIST);

    press_labeled(&mut rt, "option", PacingChoice::Paced.label());

    assert!(open);
    assert!(has_key(&rt, PACING_KEYS.interval));
    assert!(!has_key(&rt, PACING_LIST));
}

fn press_escape(rt: &mut Runtime<Host>) {
    press_key(rt, Key::Escape);
}

fn press_the_far_corner(rt: &mut Runtime<Host>) {
    rt.pointer_down(SIZE.0 - 1.0, SIZE.1 - 1.0);
    rt.pointer_up(SIZE.0 - 1.0, SIZE.1 - 1.0);
    settle(rt);
}

fn press_close(rt: &mut Runtime<Host>) {
    press_labeled(rt, "button", "Close");
}

#[rstest]
#[case::the_pacing_list_by_escape(PACING_TRIGGER, PACING_LIST, press_escape)]
#[case::the_pacing_list_by_a_press_outside(PACING_TRIGGER, PACING_LIST, press_the_far_corner)]
#[case::the_placeholders_by_their_button(
    TEMPLATE_KEYS.placeholders,
    TEMPLATE_KEYS.list,
    press_close
)]
#[case::the_placeholders_by_a_press_outside(
    TEMPLATE_KEYS.placeholders,
    TEMPLATE_KEYS.list,
    press_the_far_corner
)]
fn an_open_list_closes_and_changes_nothing(
    #[case] trigger: &str,
    #[case] list: &str,
    #[case] close: fn(&mut Runtime<Host>),
) {
    let mut rt = showing(&MESSAGE_WORDS, |composer| {
        composer.set_template(true);
    });
    press(&mut rt, trigger);
    let open = has_key(&rt, list);

    close(&mut rt);

    assert!(open);
    assert!(!has_key(&rt, list));
    assert!(has_key(&rt, TEMPLATE_KEYS.area) && !has_key(&rt, PACING_KEYS.interval));
}

/// Whether `text` is in the element keyed `key`.
fn holds_text(rt: &Runtime<Host>, key: &str, text: &str) -> bool {
    rt.elements().iter().any(|element| {
        element.text.as_deref() == Some(text) && element.path.split('/').any(|part| part == key)
    })
}

#[test]
fn each_issue_shows_in_the_group_of_its_field() {
    let count = "Enter a number from 1 to 1,000,000";
    let interval = "Enter an interval from 1 to 3,600,000 ms (one hour)";

    let rt = showing(&MESSAGE_WORDS, |composer| {
        composer.count.replace_text("0");
        composer.pacing = PacingChoice::Paced;
        composer.interval.replace_text("0");
    });

    let shown = ["t-count-group", "t-interval-group"]
        .map(|group| [count, interval].map(|issue| holds_text(&rt, group, issue)));
    assert_eq!(shown, [[true, false], [false, true]]);
}

#[rstest]
#[case::events(
    &EVENT_WORDS,
    "The template has no placeholders; every event is the same"
)]
#[case::messages(
    &MESSAGE_WORDS,
    "The template has no placeholders; every message is the same"
)]
fn a_template_with_no_placeholders_says_so_in_the_forms_own_words(
    #[case] words: &'static ComposeWords,
    #[case] note: &str,
) {
    let mut rt = showing(words, |composer| {
        composer.body.replace_text("plain");
    });
    let off = has_key(&rt, TEMPLATE_KEYS.area);

    press(&mut rt, TEMPLATE_KEYS.switch);

    assert!(!off);
    assert!(has_key(&rt, TEMPLATE_KEYS.area) && has_key(&rt, TEMPLATE_KEYS.sample));
    assert!(has_text(&rt, note));
}

#[test]
fn the_placeholder_button_opens_the_list_and_regenerate_renders_again() {
    let mut rt = showing(&MESSAGE_WORDS, |composer| {
        composer.body.replace_text("{{person.email}}");
        composer.set_template(true);
    });

    press(&mut rt, TEMPLATE_KEYS.regenerate);
    press(&mut rt, TEMPLATE_KEYS.placeholders);

    assert!(has_key(&rt, TEMPLATE_KEYS.list));
    assert!(matches!(
        rt.state.composer.template(),
        TemplateState::Ready { generation: 1, .. }
    ));
}
