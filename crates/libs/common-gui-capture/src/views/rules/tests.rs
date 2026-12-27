use super::*;
use crate::rules::RulesSpec;
use crate::views::test_support::press_labeled;
use common_gui_rune::Ds;
use common_gui_rune::test_harness::{element, has_text, press_key, runtime_at, settle};
use rune::{Cx, Key, Runtime, col, row};
use rune_kit::root;

const SIZE: (f32, f32) = (960.0, 600.0);

/// An app with two rules forms, side by side.
struct Host {
    ds: Ds,
    capture: RulesForm,
    search: RulesForm,
    /// How often Return reached the search form.
    returns: usize,
}

struct CaptureRules;

impl RulesSlot<Host> for CaptureRules {
    fn form(host: &Host) -> &RulesForm {
        &host.capture
    }

    fn form_mut(host: &mut Host) -> &mut RulesForm {
        &mut host.capture
    }
}

struct SearchRules;

impl RulesSlot<Host> for SearchRules {
    fn form(host: &Host) -> &RulesForm {
        &host.search
    }

    fn form_mut(host: &mut Host) -> &mut RulesForm {
        &mut host.search
    }

    fn submitted(host: &mut Host) {
        host.returns += 1;
    }
}

fn view(host: &Host, _: &mut Cx<Host>) -> El {
    let k = host.ds.kit(true);
    let mut layer = Vec::new();
    let side = |key: &str| col().key(key).w(SIDEBAR_FIELD_WIDTH);
    let issues = |form: &RulesForm| form.parsed().err().unwrap_or_default();
    let capture = rules_fields::<Host, CaptureRules>(
        host,
        k,
        &mut layer,
        &issues(&host.capture),
        side("capture"),
    );
    let search = rules_fields::<Host, SearchRules>(
        host,
        k,
        &mut layer,
        &issues(&host.search),
        side("search"),
    );
    root(row().w_full().h_full().child(capture).child(search), layer)
}

/// A capture form with no time part and a search form with one.
fn host() -> Host {
    Host {
        ds: Ds::new(),
        capture: RulesForm::new(RulesSpec { time: false }),
        search: RulesForm::new(RulesSpec { time: true }),
        returns: 0,
    }
}

/// The keys of the elements inside the one keyed `key`.
fn keys_inside(rt: &Runtime<Host>, key: &str) -> Vec<String> {
    let inside = format!("{}/", element(rt, key).path);
    rt.elements()
        .into_iter()
        .filter(|element| element.path.starts_with(&inside))
        .filter_map(|element| element.key)
        .collect()
}

/// Presses the text field inside the element keyed `key` and types `text` into it.
fn type_inside(rt: &mut Runtime<Host>, key: &str, text: &str) {
    let inside = format!("{}/", element(rt, key).path);
    let [x, y, width, height] = rt
        .elements()
        .into_iter()
        .find(|element| {
            element.path.starts_with(&inside) && element.key.as_deref() == Some("input")
        })
        .unwrap_or_else(|| panic!("no text field in {key}"))
        .rect;
    rt.pointer_down(x + width / 2.0, y + height / 2.0);
    rt.pointer_up(x + width / 2.0, y + height / 2.0);
    settle(rt);
    rt.paste(text);
    settle(rt);
}

#[test]
fn a_form_with_no_time_part_offers_no_time_select() {
    let rt = runtime_at(host(), view, SIZE);

    let capture = keys_inside(&rt, "capture");
    let search = keys_inside(&rt, "search");

    let has = |keys: &[String], key: &str| keys.iter().any(|k| k.starts_with(key));
    assert!(!has(&capture, "time-mode"), "{capture:?}");
    assert!(has(&capture, "text-mode"), "{capture:?}");
    assert!(has(&search, "time-mode"), "{search:?}");
}

#[test]
fn typing_into_one_form_leaves_the_other_unchanged() {
    let mut host = host();
    host.capture.text_mode = TextMode::Contains;
    host.search.text_mode = TextMode::Contains;
    let mut rt = runtime_at(host, view, SIZE);

    type_inside(&mut rt, "capture", "bacon");
    let after_first = (
        rt.state.capture.text.text.clone(),
        rt.state.search.text.text.clone(),
    );
    type_inside(&mut rt, "search", "eggs");

    assert_eq!(after_first, ("bacon".to_owned(), String::new()));
    assert_eq!(rt.state.capture.text.text, "bacon");
    assert_eq!(rt.state.search.text.text, "eggs");
}

#[test]
fn return_reaches_only_the_form_that_takes_it() {
    let mut host = host();
    host.capture.text_mode = TextMode::Contains;
    host.search.text_mode = TextMode::Contains;
    let mut rt = runtime_at(host, view, SIZE);

    type_inside(&mut rt, "capture", "bacon");
    press_key(&mut rt, Key::Enter);
    let after_capture = rt.state.returns;
    type_inside(&mut rt, "search", "eggs");
    press_key(&mut rt, Key::Enter);

    assert_eq!((after_capture, rt.state.returns), (0, 1));
    assert_eq!(rt.state.capture.text.text, "bacon");
    assert_eq!(rt.state.search.text.text, "eggs");
}

#[test]
fn now_writes_the_time_into_the_field_of_its_form() {
    let mut host = host();
    host.search.time_mode = TimeMode::NewerThan;
    let mut rt = runtime_at(host, view, SIZE);
    let blank = has_text(&rt, "Enter a time");

    press_labeled(&mut rt, "button", "Now");

    assert!(blank);
    assert!(rt.state.search.parsed().unwrap().time.is_some());
    assert!(rt.state.capture.time_start.text.is_empty());
}
