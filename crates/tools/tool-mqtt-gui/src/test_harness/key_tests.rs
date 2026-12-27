use super::builders::state;
use super::scenes::{first_sheet, placeholders_open, searched, toasts, topics_open};
use super::services::ServiceCall;
use super::{Harness, shared};
use crate::state::{AppState, Input, SheetPurpose};
use crate::views::{HOST_KEY, PASSWORD_KEY, PILL_KEY, PORT_KEY, TLS_KEY, TOPICS_KEY, USERNAME_KEY};
use common_gui_rune::tokens::WORKSPACE_SIZE;
use rstest::rstest;
use rune::{Key, KeyPlatform};

/// The newest card's View details, its first control.
const FRONT_DETAILS: &str = "toast-3-details";
/// The newest card's Close.
const FRONT_CLOSE: &str = "toast-3-close";
const TYPED_HOST: &str = "broker.example";

fn fanned_out(h: &Harness) -> bool {
    h.state().notices().toasts().stack().expanded()
}

#[test]
fn return_in_a_sheet_field_presses_connect() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");
    h.type_into(HOST_KEY, "broker.example");

    h.key(Key::Enter);

    let calls = h.take_calls();
    assert!(
        matches!(calls.as_slice(), [ServiceCall::PrepareSession { .. }]),
        "{calls:?}"
    );
    assert!(h.state().sheet.is_none());
}

#[test]
fn return_in_the_topic_filters_adds_a_line_and_does_not_connect() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");
    h.type_into(TOPICS_KEY, "home/#");

    h.key(Key::Enter);
    h.rt.paste("garage/#");
    shared::settle(&mut h.rt);

    assert_eq!(h.state().form.topics.text, "home/#\ngarage/#");
    assert!(h.take_calls().is_empty() && h.state().sheet.is_some());
}

#[test]
fn escape_closes_the_sheet_and_focus_returns_to_the_connect_that_opened_it() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");

    h.key(Key::Escape);

    assert!(h.state().sheet.is_none());
    assert_eq!(h.focused().as_deref(), Some("connect"));
}

#[test]
fn cancel_closes_the_sheet_and_focus_returns_to_the_connect_that_opened_it() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");

    h.press("cancel");

    assert!(h.state().sheet.is_none());
    assert_eq!(h.focused().as_deref(), Some("connect"));
}

#[test]
fn escape_closes_the_connection_popover() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press(PILL_KEY);
    let open = h.state().pill_open;

    h.key(Key::Escape);

    assert!(open && !h.state().pill_open);
}

fn options_open(size: (f32, f32)) -> Harness {
    let mut h = searched(size);
    h.press("bulk-options");
    h
}

#[rstest]
#[case::topics(topics_open, |s: &AppState| s.read.topics_open)]
#[case::export_options(options_open, |s: &AppState| s.archive.options_open)]
#[case::placeholders(
    placeholders_open,
    |s: &AppState| s.publish.composer.common.placeholders_open
)]
fn escape_closes_the_popover_of_the_section_before_the_pills(
    #[case] scene: fn((f32, f32)) -> Harness,
    #[case] open: fn(&AppState) -> bool,
) {
    let shown = |h: &Harness| (open(h.state()), h.state().pill_open);
    let mut h = scene(WORKSPACE_SIZE);
    h.focus(PILL_KEY);
    h.key(Key::Text(" ".into()));
    let both = shown(&h);

    h.key(Key::Escape);
    let after_one = shown(&h);
    h.key(Key::Escape);

    assert_eq!(both, (true, true));
    assert_eq!(after_one, (false, true));
    assert_eq!(shown(&h), (false, false));
}

#[test]
fn alt_t_with_a_control_focused_fans_the_toasts_out_and_escape_folds_them() {
    let mut h = toasts(WORKSPACE_SIZE);
    h.focus("connect");
    let before = fanned_out(&h);

    h.alt_t();
    let fanned = fanned_out(&h);
    let on_a_card = h.focused();
    h.key(Key::Escape);

    assert!(!before && fanned && !fanned_out(&h));
    assert!(
        on_a_card
            .as_deref()
            .is_some_and(|key| key.starts_with("toast-3")),
        "{on_a_card:?}"
    );
}

#[test]
fn alt_t_over_the_sheet_puts_the_focus_on_the_front_notification() {
    let mut sheet = toasts(WORKSPACE_SIZE);
    sheet.deliver(Input::OpenSheet(SheetPurpose::Connect));
    sheet.focus(TLS_KEY);
    let on_the_switch = shared::focus_is_inside(&sheet.rt, TLS_KEY);

    sheet.alt_t();

    assert!(on_the_switch, "the focus did not start on the TLS switch");
    assert!(fanned_out(&sheet));
    assert_eq!(sheet.focused().as_deref(), Some(FRONT_DETAILS));
    assert!(sheet.state().sheet.is_some());
}

/// The sheet over three toasts with the keyboard rules of `platform`. The focus is in the Host
/// field, after the last character of [`TYPED_HOST`].
fn host_field_under_toasts(platform: KeyPlatform) -> Harness {
    let mut sheet = toasts(WORKSPACE_SIZE);
    sheet.deliver(Input::OpenSheet(SheetPurpose::Connect));
    sheet.type_into(HOST_KEY, TYPED_HOST);
    sheet.rt.set_key_platform(platform);
    assert!(
        shared::focus_is_inside(&sheet.rt, HOST_KEY),
        "the focus did not start in the Host field"
    );
    sheet
}

#[rstest]
#[case::windows(KeyPlatform::Windows)]
#[case::linux(KeyPlatform::Linux)]
fn alt_t_in_a_sheet_field_puts_the_focus_on_the_front_notification_off_macos(
    #[case] platform: KeyPlatform,
) {
    let mut sheet = host_field_under_toasts(platform);

    sheet.alt_t();

    assert!(fanned_out(&sheet));
    assert_eq!(sheet.focused().as_deref(), Some(FRONT_DETAILS));
    assert_eq!(sheet.state().form.host.text, TYPED_HOST);
    assert!(sheet.state().sheet.is_some());
}

#[test]
fn option_t_in_a_sheet_field_types_on_macos_and_leaves_the_toasts_folded() {
    let mut sheet = host_field_under_toasts(KeyPlatform::Mac);

    sheet.alt_t();

    assert_eq!(sheet.state().form.host.text, format!("{TYPED_HOST}t"));
    assert!(!fanned_out(&sheet));
    assert!(shared::focus_is_inside(&sheet.rt, HOST_KEY));
    assert!(sheet.state().sheet.is_some());
}

#[test]
fn alt_t_does_nothing_while_the_details_are_open() {
    let mut details = toasts(WORKSPACE_SIZE);
    details.deliver(Input::ShowDetails {
        title: "Connection failed".to_owned(),
        text: "why".to_owned(),
        toast: None,
    });

    details.alt_t();

    assert!(details.state().notices().details().is_some());
    assert!(!fanned_out(&details));
}

#[test]
fn closing_a_toast_with_the_keyboard_moves_focus_to_the_next_card() {
    let mut h = toasts(WORKSPACE_SIZE);
    h.alt_t();
    h.focus(FRONT_CLOSE);

    h.key(Key::Text(" ".into()));

    let landed = h.focused();
    assert_eq!(h.state().notices().toasts().entries().len(), 2);
    assert!(
        landed
            .as_deref()
            .is_some_and(|key| key.starts_with("toast-2")),
        "{landed:?}"
    );
}

#[test]
fn tab_reaches_the_sheets_fields_in_reading_order() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press(HOST_KEY);
    let mut reached = Vec::new();

    for key in [PORT_KEY, TLS_KEY, USERNAME_KEY, PASSWORD_KEY] {
        h.key(Key::Tab);
        reached.push(shared::focus_is_inside(&h.rt, key));
    }

    assert_eq!(reached, [true; 4]);
}
