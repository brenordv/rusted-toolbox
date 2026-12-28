//! The Publish section while the sign-in of its broker has an issue: what it shows, what a press
//! does, and the way through the broker's sheet to a run.

use super::builders::{
    HOME_BROKER, compose, home_config, home_open, listing, load, profile_home, state, stopped,
    with_profiles,
};
use super::publish_tests::{PASSWORD_ISSUE, detail, phase, publish_section, texts_in};
use super::scenes::sheet_over;
use super::{Harness, shared};
use crate::state::{AppState, Section, SheetPurpose};
use crate::views::publish::PUBLISH_KEY;
use crate::views::publish::sidebar::{DESTINATION_KEY, TARGET_KEY};
use crate::views::{
    CONNECT_KEY, DISCONNECT_KEY, DONE_KEY, HOST_KEY, NO_PASSWORD_KEY, PASSWORD_KEY,
};
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use rstest::rstest;

/// The password field with its label and its issue.
const PASSWORD_BLOCK: &str = "password-group";
const BROKER: &str = "broker.example:1883";
const SUMMARY: &str = "1 message to home/office · QoS 1";
const NO_BROKER: &str = "Set up the broker first";

/// The Publish section after a session that signed in with a typed password ended, with a valid
/// message composed.
fn after_a_typed_password(size: (f32, f32)) -> Harness {
    let mut config = home_config();
    config.target.auth.stored = None;
    let mut s = with_profiles(state());
    load(&mut s, profile_home(HOME_BROKER), config);
    compose(&mut s, "home/office", "21.4");
    let mut h = sheet_over(s, size, Ok(listing()));
    h.type_into(PASSWORD_KEY, "marker-7");
    h.press(CONNECT_KEY);
    let (id, _commands) = h.session_ready();
    h.press(DISCONNECT_KEY);
    h.deliver(stopped(id));
    h.section_chord(Section::Publish);
    h.take_calls();
    h
}

/// Whether the element keyed `block` says `text`.
fn says(h: &Harness, block: &str, text: &str) -> bool {
    texts_in(h, block).iter().any(|shown| shown == text)
}

#[rstest]
#[case::smallest(WORKSPACE_MIN)]
#[case::default_size(WORKSPACE_SIZE)]
fn a_password_that_a_session_used_is_typed_again_in_the_sheet_and_published_with(
    #[case] size: (f32, f32),
) {
    let mut h = after_a_typed_password(size);
    let broker = [BROKER, PASSWORD_ISSUE].map(|text| says(&h, DESTINATION_KEY, text));
    let edit = h.label_of(TARGET_KEY);
    let untouched = (phase(&h), detail(&h));
    let disabled = shared::is_disabled(&h.rt, PUBLISH_KEY);

    h.press(PUBLISH_KEY);
    let refused = (h.take_calls().len(), h.focused(), detail(&h));
    h.press(TARGET_KEY);
    let marked = says(&h, PASSWORD_BLOCK, PASSWORD_ISSUE);
    let in_password = shared::focus_is_inside(&h.rt, PASSWORD_KEY);
    h.type_into(PASSWORD_KEY, "marker-8");
    h.press(DONE_KEY);
    let usable = (
        phase(&h),
        detail(&h),
        says(&h, DESTINATION_KEY, PASSWORD_ISSUE),
    );
    h.take_calls();
    h.press(PUBLISH_KEY);

    assert_eq!(broker, [true, true]);
    assert_eq!(edit.as_deref(), Some("Edit…"));
    assert_eq!(
        untouched,
        ("Not ready to publish".to_owned(), vec![SUMMARY.to_owned()])
    );
    assert!(!disabled);
    assert_eq!(
        refused,
        (
            0,
            Some(TARGET_KEY.to_owned()),
            vec!["Fix 1 field to publish".to_owned()]
        )
    );
    assert!(marked && in_password, "{:?}", h.focused());
    assert_eq!(
        usable,
        (
            "Ready to publish".to_owned(),
            vec![SUMMARY.to_owned()],
            false
        )
    );
    let request = h.publish_asked();
    let (password, _) = request.target.given.password.unwrap();
    assert_eq!(password.expose(), "marker-8");
    assert_eq!(request.target.config.target.host, "broker.example");
}

#[test]
fn no_password_in_the_sheet_makes_the_broker_usable() {
    let mut h = after_a_typed_password(WORKSPACE_SIZE);
    h.press(TARGET_KEY);

    h.press(NO_PASSWORD_KEY);
    let still_asked = says(&h, PASSWORD_BLOCK, PASSWORD_ISSUE);
    h.press(DONE_KEY);
    let usable = (phase(&h), says(&h, DESTINATION_KEY, PASSWORD_ISSUE));
    h.take_calls();
    h.press(PUBLISH_KEY);

    assert!(!still_asked);
    assert_eq!(usable, ("Ready to publish".to_owned(), false));
    let request = h.publish_asked();
    assert!(request.target.given.password.is_none());
    assert!(request.target.config.target.auth.stored.is_none());
}

#[test]
fn a_new_host_that_drops_the_stored_password_refuses_a_publish_until_it_is_typed() {
    let mut s = home_open();
    compose(&mut s, "home/office", "21.4");
    let mut h = publish_section(s, WORKSPACE_SIZE);
    let before = phase(&h);
    h.press(TARGET_KEY);
    h.type_into(HOST_KEY, "other.example");
    h.press(DONE_KEY);
    let dropped = (
        phase(&h),
        says(&h, DESTINATION_KEY, "other.example:1883"),
        says(&h, DESTINATION_KEY, PASSWORD_ISSUE),
    );
    h.take_calls();

    h.press(PUBLISH_KEY);
    let refused = h.take_calls().len();
    h.press(TARGET_KEY);
    h.type_into(PASSWORD_KEY, "marker-8");
    h.press(DONE_KEY);
    h.take_calls();
    h.press(PUBLISH_KEY);

    assert_eq!(before, "Ready to publish");
    assert_eq!(dropped, ("Not ready to publish".to_owned(), true, true));
    assert_eq!(refused, 0);
    let request = h.publish_asked();
    let (password, _) = request.target.given.password.unwrap();
    assert_eq!(password.expose(), "marker-8");
    assert_eq!(request.target.config.target.host, "other.example");
}

fn no_host(s: &mut AppState) {
    s.form.host.replace_text("");
}

#[rstest]
#[case::smallest(WORKSPACE_MIN)]
#[case::default_size(WORKSPACE_SIZE)]
fn a_refused_press_with_no_broker_says_under_the_broker_to_set_one_up(#[case] size: (f32, f32)) {
    let mut s = state();
    no_host(&mut s);
    compose(&mut s, "home/office", "21.4");
    let mut h = publish_section(s, size);
    let before = texts_in(&h, DESTINATION_KEY);

    h.press(PUBLISH_KEY);

    let after = texts_in(&h, DESTINATION_KEY);
    assert!(!before.iter().any(|text| text == NO_BROKER), "{before:?}");
    assert!(after.iter().any(|text| text == NO_BROKER), "{after:?}");
    assert!(shared::text_visible(&h.rt, NO_BROKER));
    assert!(h.take_calls().is_empty());
}

#[rstest]
#[case::no_broker(no_host)]
#[case::usable(|_: &mut AppState| {})]
fn a_broker_with_no_sign_in_issue_opens_its_sheet_with_nothing_marked(
    #[case] prepare: fn(&mut AppState),
) {
    let mut s = home_open();
    prepare(&mut s);
    let mut h = publish_section(s, WORKSPACE_SIZE);

    h.press(TARGET_KEY);

    assert_eq!(h.state().sheet, Some(SheetPurpose::PublishTarget));
    assert!(!h.state().show_issues);
    for field in [HOST_KEY, PASSWORD_KEY] {
        assert!(!shared::focus_is_inside(&h.rt, field), "{field}");
    }
}
