use super::*;
use crate::state::{Input, SheetPurpose};
use crate::test_harness::builders::{
    HOME_BROKER, at, containing, home_open, launch_folder, profile, state, with_profiles,
};
use rstest::rstest;

/// The sheet open over a workspace, with the row open and `name` typed.
fn row_open(mut s: AppState, name: &str) -> AppState {
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.apply(Input::NewProfileOpened);
    s.new_profile_row_mut().name_mut().replace_text(name);
    s
}

fn created(out: Outcome) -> CreateRequest {
    match out.effects.into_iter().next() {
        Some(Effect::CreateProfile(request)) => request,
        other => panic!("expected CreateProfile, got {other:?}"),
    }
}

fn row_is_open(s: &AppState) -> bool {
    matches!(s.new_profile_row().state(), RowState::Open { .. })
}

fn name_issue(s: &AppState) -> Option<&str> {
    match s.new_profile_row().state() {
        RowState::Open { name_issue, .. } => name_issue.as_deref(),
        RowState::Closed => None,
    }
}

#[test]
fn save_as_profile_saves_exactly_what_was_typed() {
    let mut s = with_profiles(state());
    s.form.host.replace_text("typed.example");
    s.form.username.replace_text("reader");
    s.form.password_edit_mut().replace_text("marker-7");
    let mut s = row_open(s, "new-broker");

    let request = created(s.apply(Input::CreateProfilePressed));

    assert_eq!(request.name.as_str(), "new-broker");
    assert_eq!(request.config.target.host, "typed.example");
    assert_eq!(request.config.storage.base_data_folder, DEFAULT_DATA_FOLDER);
    assert!(request.given.password.is_some());
    assert_eq!(request.stored_from, None);
    assert_eq!(
        s.save_status.creating().map(ProfileName::as_str),
        Some("new-broker")
    );
}

#[test]
fn save_as_profile_writes_the_applied_rules() {
    let mut s = row_open(with_profiles(state()), "second");
    s.read.rules_applied = containing(&["bacon"]);

    let request = created(s.apply(Input::CreateProfilePressed));

    assert_eq!(request.config.read.filters, containing(&["bacon"]));
}

#[test]
fn a_stored_password_is_copied_from_the_data_folder_in_use() {
    let mut s = row_open(home_open(), "second");
    let source = s.data_paths();

    let request = created(s.apply(Input::NewProfileNameSubmitted));

    assert_eq!(request.stored_from, Some(source));
    assert!(request.given.password.is_none());
}

#[test]
fn a_data_folder_outside_the_profile_is_replaced_by_the_default() {
    let mut s = with_profiles(state());
    s.form.data_folder = "../elsewhere".to_owned();
    let mut s = row_open(s, "second");

    let request = created(s.apply(Input::CreateProfilePressed));

    assert_eq!(s.new_profile_data_folder(), DEFAULT_DATA_FOLDER);
    assert_eq!(request.config.storage.base_data_folder, DEFAULT_DATA_FOLDER);
}

#[test]
fn a_bad_name_shows_its_issue_until_it_is_edited() {
    let mut s = row_open(with_profiles(state()), "a/b");

    let out = s.apply(Input::CreateProfilePressed);
    let shown = name_issue(&s).is_some();
    let edited = s.apply(Input::NewProfileNameEdited);

    assert!(out.effects.is_empty() && shown);
    assert!(edited.changed);
    assert_eq!(name_issue(&s), None);
}

#[test]
fn form_issues_refuse_the_save_until_they_are_fixed() {
    let mut s = row_open(with_profiles(state()), "second");
    s.form.host.replace_text("");

    let out = s.apply(Input::CreateProfilePressed);
    let refused = s.new_profile_line();
    s.form.host.replace_text("broker.example");

    assert!(out.effects.is_empty() && s.show_issues);
    assert_eq!(
        refused,
        Some(RowLine::Issue(
            "Not saved: fix the fields marked below.".to_owned()
        ))
    );
    assert_eq!(s.new_profile_line(), None);
}

fn with_closed_sheet() -> AppState {
    with_profiles(state())
}

fn without_workspace() -> AppState {
    let mut s = state();
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s
}

fn while_a_profile_loads() -> AppState {
    let mut s = home_open();
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(
        launch_folder(),
    )));
    s
}

fn while_saving() -> AppState {
    let mut s = home_open();
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.apply(Input::SavePressed);
    s
}

#[rstest]
#[case::closed_sheet(with_closed_sheet())]
#[case::no_workspace(without_workspace())]
#[case::loading(while_a_profile_loads())]
#[case::saving(while_saving())]
fn the_row_does_not_open_when_no_save_could_start(#[case] mut s: AppState) {
    let out = s.apply(Input::NewProfileOpened);

    assert!(!out.changed && !row_is_open(&s));
}

#[test]
fn a_press_with_the_row_closed_or_a_save_running_is_ignored() {
    let mut closed = with_profiles(state());
    let mut running = row_open(with_profiles(state()), "second");
    running.apply(Input::CreateProfilePressed);

    let on_closed = closed.apply(Input::CreateProfilePressed);
    let on_running = running.apply(Input::CreateProfilePressed);

    assert!(!on_closed.changed && on_closed.effects.is_empty());
    assert!(!on_running.changed && on_running.effects.is_empty());
}

#[test]
fn cancel_closes_the_row_but_not_while_its_profile_saves() {
    let mut idle = row_open(with_profiles(state()), "second");
    let mut running = row_open(with_profiles(state()), "second");
    running.apply(Input::CreateProfilePressed);

    let cancelled = idle.apply(Input::NewProfileCancelled);
    let refused = running.apply(Input::NewProfileCancelled);

    assert!(cancelled.changed && !row_is_open(&idle));
    assert!(!refused.changed && row_is_open(&running));
}

#[test]
fn a_saved_profile_opens_through_a_load_and_forgets_the_typed_password() {
    let mut s = with_profiles(state());
    s.form.username.replace_text("reader");
    s.form.password_edit_mut().replace_text("marker-7");
    let mut s = row_open(s, "second");
    let request = created(s.apply(Input::CreateProfilePressed));

    let out = s.apply(Input::ProfileCreated {
        request: request.request,
        result: Ok(profile("second")),
    });

    assert!(matches!(
        out.effects.as_slice(),
        [
            Effect::ListProfiles { .. },
            Effect::LoadProfile { home: ConfigHome::Profile(opened), .. }
        ] if opened.name() == "second"
    ));
    assert!(!s.form.password_is_typed() && !row_is_open(&s));
    assert_eq!(
        s.profiles().note(),
        Some(&ProfileNote::Created("second".to_owned()))
    );
}

#[test]
fn a_profile_saved_while_a_session_starts_does_not_switch() {
    let mut s = row_open(with_profiles(state()), "second");
    let request = created(s.apply(Input::CreateProfilePressed));
    s.apply(Input::ConnectPressed);

    let out = s.apply(Input::ProfileCreated {
        request: request.request,
        result: Ok(profile("second")),
    });

    assert!(out.effects.is_empty(), "{:?}", out.effects);
    assert_eq!(s.profile_label(), "No profile");
    assert!(
        s.notices().toasts().entries()[0]
            .options
            .text
            .starts_with("Saved profile second, with what you typed. Not switched."),
        "{:?}",
        s.notices().toasts().entries()
    );
}

#[test]
fn a_failed_create_keeps_the_row_and_says_so() {
    let mut s = row_open(with_profiles(state()), "second");
    let request = created(s.apply(Input::CreateProfilePressed));

    s.apply(Input::ProfileCreated {
        request: request.request,
        result: Err("disk full".to_owned()),
    });

    assert!(row_is_open(&s));
    assert!(matches!(&s.save_status, SaveStatus::Failed(text) if text == "disk full"));
    assert_eq!(
        s.notices().toasts().entries()[0].options.text,
        "Could not save the profile: disk full"
    );
}

#[test]
fn a_create_that_fails_after_the_close_brings_the_window_back_with_the_failure() {
    let mut s = row_open(with_profiles(state()), "second");
    let request = created(s.apply(Input::CreateProfilePressed));
    s.apply(Input::WindowClosed(at()));

    let out = s.apply(Input::ProfileCreated {
        request: request.request,
        result: Err("disk full".to_owned()),
    });

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert_eq!(
        s.notices().toasts().entries()[0].options.text,
        "Could not save the profile: disk full"
    );
}

#[test]
fn an_answer_to_another_create_or_to_a_plain_save_changes_nothing() {
    let mut creating = row_open(with_profiles(state()), "second");
    let request = created(creating.apply(Input::CreateProfilePressed));
    let mut saving = home_open();
    saving.apply(Input::SavePressed);

    let stale = creating.apply(Input::ProfileCreated {
        request: request.request + 1,
        result: Ok(profile("second")),
    });
    let crossed = saving.apply(Input::ProfileCreated {
        request: 1,
        result: Ok(profile(HOME_BROKER)),
    });
    let crossed_save = creating.apply(Input::ConfigSaved(Ok(())));

    assert!(!stale.changed && !crossed.changed && !crossed_save.changed);
    assert!(creating.save_status.creating().is_some());
    assert!(saving.save_status.is_saving());
}
