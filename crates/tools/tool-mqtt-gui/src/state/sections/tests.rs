use super::*;
use crate::state::{Effect, Input};
use crate::test_harness::builders::{
    broker_up, compose, connect, delivery, home_open, prepare, publish_at, publish_ended,
    publish_progress, start_publish, state,
};
use mqtt_core::publisher::PublishEnd;
use rstest::rstest;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

// The sections.

#[test]
fn the_switch_lists_every_section_once_in_the_order_of_its_labels() {
    let listed = Section::ALL.map(|section| (section.index(), Section::LABELS[section.index()]));

    assert_eq!(listed, [(0, "Read"), (1, "Export"), (2, "Publish")]);
}

#[test]
fn read_and_export_show_a_list_and_publish_shows_none() {
    let lists = Section::ALL.map(Section::list);

    assert_eq!(
        lists,
        [Some(ListSection::Read), Some(ListSection::Export), None]
    );
}

#[test]
fn a_pick_shows_the_section_and_the_one_in_view_changes_nothing() {
    let mut s = state();

    let picked = s.apply(Input::SectionPicked(Section::Publish));
    let again = s.apply(Input::SectionPicked(Section::Publish));

    assert_eq!(s.section, Section::Publish);
    assert!(picked.changed && !again.changed);
    assert!(picked.effects.is_empty() && again.effects.is_empty());
}

// The sheet's guards.

fn preparing() -> AppState {
    let mut s = state();
    prepare(&mut s);
    s
}

fn connected() -> AppState {
    let mut s = state();
    connect(&mut s, &runtime());
    s.apply(delivery(0, vec![broker_up(false, 0)]));
    s
}

fn stopping() -> AppState {
    let mut s = connected();
    s.apply(Input::DisconnectPressed);
    s
}

fn publish_preparing() -> AppState {
    let mut s = state();
    compose(&mut s, "home/office", "21.4");
    start_publish(&mut s);
    s
}

fn publishing() -> AppState {
    let mut s = publish_preparing();
    s.apply(publish_at(1, publish_progress(1, 0)));
    s
}

#[rstest]
#[case::session_prepares(preparing())]
#[case::connected(connected())]
#[case::session_stops(stopping())]
#[case::publish_prepares(publish_preparing())]
#[case::publishing(publishing())]
fn no_sheet_opens_while_a_session_or_a_publish_uses_the_broker(
    #[case] mut s: AppState,
    #[values(SheetPurpose::Connect, SheetPurpose::PublishTarget)] purpose: SheetPurpose,
) {
    let out = s.apply(Input::OpenSheet(purpose));

    assert_eq!(s.sheet, None);
    assert!(!out.changed && out.effects.is_empty());
}

#[rstest]
#[case::connect(SheetPurpose::Connect)]
#[case::publish_target(SheetPurpose::PublishTarget)]
fn the_sheet_opens_for_its_purpose_and_lists_the_profiles(#[case] purpose: SheetPurpose) {
    let mut s = home_open();

    let out = s.apply(Input::OpenSheet(purpose));

    assert_eq!(s.sheet, Some(purpose));
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::ListProfiles { .. }]
    ));
}

fn other_host(s: &mut AppState) {
    s.form.host.replace_text("other.example");
    s.form.broker_edited();
}

fn no_host(s: &mut AppState) {
    s.form.host.replace_text("");
}

#[rstest]
#[case::sign_in_issue(other_host, SheetPurpose::PublishTarget, true)]
#[case::sign_in_issue_to_connect(other_host, SheetPurpose::Connect, false)]
#[case::no_broker(no_host, SheetPurpose::PublishTarget, false)]
#[case::usable(|_: &mut AppState| {}, SheetPurpose::PublishTarget, false)]
fn only_a_sheet_that_publish_opens_over_a_sign_in_issue_shows_the_issues_at_once(
    #[case] prepare: fn(&mut AppState),
    #[case] purpose: SheetPurpose,
    #[case] expected: bool,
) {
    let mut s = home_open();
    prepare(&mut s);

    s.apply(Input::OpenSheet(purpose));

    assert_eq!((s.sheet, s.show_issues), (Some(purpose), expected));
}

#[test]
fn a_sheet_that_publish_opens_keeps_the_issues_a_press_showed() {
    let mut s = home_open();
    no_host(&mut s);
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.apply(Input::ConnectPressed);
    s.apply(Input::CloseSheet);

    s.apply(Input::OpenSheet(SheetPurpose::PublishTarget));

    assert!(s.show_issues);
}

#[test]
fn the_sheet_opens_again_once_the_publish_ended() {
    let mut s = publishing();
    s.apply(publish_ended(1, 1, PublishEnd::Completed));

    s.apply(Input::OpenSheet(SheetPurpose::PublishTarget));

    assert_eq!(s.sheet, Some(SheetPurpose::PublishTarget));
}

#[test]
fn connect_is_refused_while_the_sheet_chooses_where_to_publish() {
    let mut s = state();
    s.apply(Input::OpenSheet(SheetPurpose::PublishTarget));

    let out = s.apply(Input::ConnectPressed);

    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(s.sheet, Some(SheetPurpose::PublishTarget));
}

#[test]
fn save_profile_works_from_the_publish_sheet() {
    let mut s = home_open();
    s.apply(Input::OpenSheet(SheetPurpose::PublishTarget));

    let out = s.apply(Input::SavePressed);

    assert!(matches!(out.effects.as_slice(), [Effect::SaveConfig(_)]));
}

#[rstest]
#[case::connect(SheetPurpose::Connect)]
#[case::publish_target(SheetPurpose::PublishTarget)]
fn a_window_that_closes_closes_the_sheet(#[case] purpose: SheetPurpose) {
    let mut s = home_open();
    s.apply(Input::OpenSheet(purpose));
    s.form.password_edit_mut().set_revealed(true);

    s.apply(Input::WindowClosed(crate::test_harness::builders::at()));

    assert_eq!(s.sheet, None);
    assert!(!s.form.password_edit().is_revealed());
}
