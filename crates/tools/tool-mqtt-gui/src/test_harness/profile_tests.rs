use super::builders::{
    FACTORY_FLOOR, HOME_BROKER, HOME_HOST, cannot_load, home_config, listing, profile, state,
    stopped, test_workspace, with_profiles,
};
use super::scenes::{
    PICKER, first_sheet, home_sheet, load_failed, locked_sheet, pick, picker_open, picker_options,
    profiles_sheet, sheet_over,
};
use super::services::ServiceCall;
use super::{Harness, lists, shared};
use crate::services::CreateRequest;
use crate::state::{Input, SheetPurpose};
use crate::views::{
    HOST_KEY, PASSWORD_KEY, PILL_KEY, PILL_SCROLL_KEY, SAVE_PROFILE_KEY, TLS_KEY, TOPICS_KEY,
};
use common_capture_store::config_file::ConfigLoad;
use common_capture_store::workspace::ConfigHome;
use common_gui_capture::profiles::NO_PROFILES;
use common_gui_capture::views::profiles::{
    GROUP_KEY, NAME_ISSUE_KEY, NEW_PROFILE_KEY, NEW_PROFILE_NAME_KEY, NEW_PROFILE_ROW_KEY,
    NEW_PROFILE_SAVE_KEY, NOTE_KEY,
};
use common_gui_rune::tokens::WORKSPACE_SIZE;
use mqtt_core::config::MqttConfig;
use rstest::rstest;
use rune::Key;

const NOT_SAVED: &str = "Not saved. Save as profile… keeps these settings.";

/// The texts drawn inside the element keyed `key`.
fn texts_within(h: &Harness, key: &str) -> Vec<String> {
    let inside = format!("{}/", shared::element(&h.rt, key).path);
    h.rt.elements()
        .into_iter()
        .filter(|element| element.path.starts_with(&inside) && !element.exiting)
        .filter_map(|element| element.text)
        .collect()
}

/// The one call recorded so far, which must be a create.
fn only_create(h: &mut Harness) -> CreateRequest {
    let mut calls = h.take_calls();
    match (calls.pop(), calls.is_empty()) {
        (Some(ServiceCall::CreateProfile(request)), true) => request,
        other => panic!("expected one CreateProfile, got {other:?} after {calls:?}"),
    }
}

// A first launch.

#[test]
fn the_first_sheet_has_no_picker_and_says_that_nothing_is_saved() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    let texts = texts_within(&h, GROUP_KEY);

    h.deliver(Input::CloseSheet);
    h.press(PILL_KEY);

    assert!(!h.has_key(PICKER));
    assert!(texts.iter().any(|text| text == NOT_SAVED), "{texts:?}");
    assert!(texts.iter().any(|text| text == NO_PROFILES), "{texts:?}");
    assert!(
        texts
            .iter()
            .all(|text| !text.contains("Launch folder") && !text.contains("config.json")),
        "{texts:?}"
    );
    assert!(
        texts_within(&h, PILL_SCROLL_KEY)
            .iter()
            .any(|text| text == "No profile")
    );
}

#[test]
fn a_profile_that_cannot_load_is_counted_with_the_command_that_says_why() {
    let h = sheet_over(
        with_profiles(state()),
        WORKSPACE_SIZE,
        Ok(vec![cannot_load("old-garage")]),
    );

    assert!(h.has_text("1 profile can't load; mqtt profile list shows why."));
    assert!(!h.has_key(PICKER));
}

#[test]
fn without_a_workspace_the_sheet_says_why_and_offers_no_save() {
    let mut s = state();
    s.set_launch(
        super::builders::launch_folder(),
        Err("No home folder was found".to_owned()),
    );
    let mut h = Harness::new(s, WORKSPACE_SIZE);

    h.press("empty-connect");

    assert!(h.take_calls().is_empty());
    assert!(h.has_text("No home folder was found"));
    assert!(!h.has_key(NEW_PROFILE_KEY) && !h.has_key(SAVE_PROFILE_KEY));
}

// Picking a profile.

#[test]
fn the_picker_lists_no_profile_and_the_profiles_that_load() {
    let h = picker_open(WORKSPACE_SIZE);

    assert_eq!(
        picker_options(&h),
        ["No profile", FACTORY_FLOOR, HOME_BROKER]
    );
}

#[test]
fn a_picked_profile_fills_the_sheet_and_can_be_saved_to() {
    let mut h = profiles_sheet(WORKSPACE_SIZE);
    let before = h.has_key(SAVE_PROFILE_KEY);

    let request = pick(&mut h, HOME_BROKER);
    h.deliver(Input::ProfileLoaded {
        request,
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });

    assert!(!before && h.has_key(SAVE_PROFILE_KEY));
    assert_eq!(h.state().form.host.text, HOME_HOST);
    assert!(h.has_text("Saved in local store"));
    assert!(!h.has_text(NOT_SAVED));
}

#[test]
fn no_profile_and_a_profile_in_the_launch_folder_load_their_own_settings() {
    let mut s = state();
    let launch = profile(HOME_BROKER).dir().to_path_buf();
    s.set_launch(launch.clone(), Ok(test_workspace()));
    let mut h = sheet_over(s, WORKSPACE_SIZE, Ok(listing()));

    h.press(PICKER);
    h.press_named("profile-picker-content", HOME_BROKER);
    let to_profile = h.take_calls();
    let [ServiceCall::LoadProfile { request, home }] = to_profile.as_slice() else {
        panic!("expected one LoadProfile, got {to_profile:?}");
    };
    h.deliver(Input::ProfileLoaded {
        request: *request,
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });
    h.take_calls();
    h.press(PICKER);
    h.press_named("profile-picker-content", "No profile");
    let to_launch = h.take_calls();
    let [
        ServiceCall::LoadProfile {
            request,
            home: launch_home,
        },
    ] = to_launch.as_slice()
    else {
        panic!("expected one LoadProfile, got {to_launch:?}");
    };
    h.deliver(Input::ProfileLoaded {
        request: *request,
        result: Ok(ConfigLoad::Loaded(Box::new(MqttConfig::defaults()))),
    });

    assert_eq!(home.profile_name(), Some(HOME_BROKER));
    assert_eq!(launch_home, &ConfigHome::CurrentFolder(launch));
    assert_eq!(h.state().form.host.text, "localhost");
    assert!(!h.has_key(SAVE_PROFILE_KEY));
}

#[test]
fn a_profile_that_did_not_open_leaves_its_reason_under_the_picker() {
    let mut h = load_failed(WORKSPACE_SIZE);
    let tree = h.a11y();
    let note = shared::a11y_node(&tree, NOTE_KEY).unwrap();
    let name = note["name"].as_str().unwrap_or_default().to_owned();
    let polite = lists(note, "states", "live-polite");

    h.press("profile-note-details");

    assert!(polite && name.starts_with("Couldn't open profile home-broker: "));
    let shown = h.state().notices().details().map(|details| &details.text);
    assert!(shown.is_some_and(|text| text.ends_with("fix its config.json.")));
    assert_eq!(h.state().form.host.text, "localhost");
}

#[test]
fn while_the_data_folder_is_held_the_picker_and_the_saves_say_why() {
    let h = locked_sheet(WORKSPACE_SIZE);
    let reason = "The data folder can change once the cancelled connection stops.";

    let tree = h.a11y();
    for key in [PICKER, NEW_PROFILE_KEY, "change-folder"] {
        let node = shared::a11y_node(&tree, key).unwrap();
        assert!(lists(node, "states", "disabled"), "{key}: {node}");
        assert!(!lists(node, "actions", "click"), "{key}: {node}");
    }
    assert!(h.has_text(reason));
}

// Saving.

#[test]
fn save_profile_sends_the_open_profiles_own_values() {
    let mut h = home_sheet(WORKSPACE_SIZE);

    h.press(SAVE_PROFILE_KEY);

    let calls = h.take_calls();
    let [ServiceCall::SaveConfig(request)] = calls.as_slice() else {
        panic!("expected one SaveConfig, got {calls:?}");
    };
    assert_eq!(request.profile.name(), HOME_BROKER);
    assert_eq!(request.config, home_config());
    assert!(request.given.password.is_none());
    assert!(h.has_text("Saving profile home-broker"));
}

#[test]
fn a_saved_profile_is_named_in_the_footer() {
    let mut h = home_sheet(WORKSPACE_SIZE);
    h.press(SAVE_PROFILE_KEY);

    h.deliver(Input::ConfigSaved(Ok(())));

    assert!(h.has_text("Saved profile home-broker"));
}

fn type_a_host(h: &mut Harness) {
    h.type_into(HOST_KEY, "typed.example");
}

fn turn_tls_on(h: &mut Harness) {
    h.scroll_to(TLS_KEY);
    h.press(TLS_KEY);
}

fn type_topics(h: &mut Harness) {
    h.type_into(TOPICS_KEY, "garage/#");
}

fn type_a_password(h: &mut Harness) {
    h.rt.state
        .form
        .password_edit_mut()
        .replace_text("marker-new");
    h.rt.invalidate();
    shared::settle(&mut h.rt);
}

#[rstest]
#[case::host(type_a_host)]
#[case::tls(turn_tls_on)]
#[case::topics(type_topics)]
#[case::password(type_a_password)]
fn the_footer_calls_a_profile_saved_only_while_the_sheet_holds_what_was_saved(
    #[case] edit: fn(&mut Harness),
    #[values(false, true)] while_saving: bool,
) {
    let mut h = home_sheet(WORKSPACE_SIZE);
    h.press(SAVE_PROFILE_KEY);

    if while_saving {
        edit(&mut h);
        h.deliver(Input::ConfigSaved(Ok(())));
    } else {
        h.deliver(Input::ConfigSaved(Ok(())));
        edit(&mut h);
    }

    assert!(!h.has_text("Saved profile home-broker"));
}

#[test]
fn the_footer_calls_no_profile_saved_while_the_form_lacks_the_password_its_session_took() {
    let mut h = home_sheet(WORKSPACE_SIZE);
    h.rt.state.form.use_no_password();
    h.press(SAVE_PROFILE_KEY);
    h.deliver(Input::ConfigSaved(Ok(())));
    let saved = h.has_text("Saved profile home-broker");
    type_a_password(&mut h);
    let (session, _commands) = h.start_session();
    h.deliver(stopped(session));

    h.deliver(Input::OpenSheet(SheetPurpose::Connect));

    assert!(saved && h.state().sheet.is_some());
    assert!(h.state().form.password_is_missing());
    assert!(!h.has_text("Saved profile home-broker"));
}

#[test]
fn save_profile_keeps_the_focus_while_it_saves_and_after_it() {
    let mut h = home_sheet(WORKSPACE_SIZE);

    h.press(SAVE_PROFILE_KEY);
    let saving = (shared::is_disabled(&h.rt, SAVE_PROFILE_KEY), h.focused());
    h.deliver(Input::ConfigSaved(Ok(())));
    let saved = (shared::is_disabled(&h.rt, SAVE_PROFILE_KEY), h.focused());

    let save = Some(SAVE_PROFILE_KEY.to_owned());
    assert_eq!((saving, saved), ((true, save.clone()), (false, save)));
}

#[test]
fn save_as_profile_by_keyboard_saves_the_typed_broker_and_opens_the_profile() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.type_into(HOST_KEY, "typed.example");
    h.press(NEW_PROFILE_KEY);
    let field_focused = h.state().new_profile_row().name().focused;
    let names_the_broker = texts_within(&h, NEW_PROFILE_ROW_KEY)
        .iter()
        .any(|text| text == "typed.example:1883");
    h.rt.paste("second");
    shared::settle(&mut h.rt);

    h.key(Key::Enter);
    let request = only_create(&mut h);
    h.deliver(Input::ProfileCreated {
        request: request.request,
        result: Ok(profile("second")),
    });
    let focus = h.focused();
    let load = h.take_calls().into_iter().find_map(|call| match call {
        ServiceCall::LoadProfile { request, home } => Some((request, home)),
        _ => None,
    });
    let Some((load, home)) = load else {
        panic!("the saved profile was not opened");
    };
    h.deliver(Input::ProfileLoaded {
        request: load,
        result: Ok(ConfigLoad::Loaded(Box::new(request.config.clone()))),
    });

    assert!(field_focused && names_the_broker);
    assert_eq!(request.name.as_str(), "second");
    assert_eq!(request.config.target.host, "typed.example");
    assert_eq!(request.config.target.auth.stored, None);
    assert_eq!(home, ConfigHome::Profile(profile("second")));
    assert_eq!(focus.as_deref(), Some(NEW_PROFILE_KEY));
    assert_eq!(h.state().profile_label(), "second");
    assert!(h.has_key(SAVE_PROFILE_KEY));
}

#[test]
fn save_as_profile_says_when_it_copies_the_stored_password() {
    let mut h = home_sheet(WORKSPACE_SIZE);

    h.press(NEW_PROFILE_KEY);
    let copied = h.has_text("Copied from local store");
    h.scroll_to(PASSWORD_KEY);
    h.press_named(PASSWORD_KEY, "Replace");

    assert!(copied && !h.has_text("Copied from local store"));
}

#[test]
fn a_refused_name_focuses_the_field_again_and_saves_nothing() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press(NEW_PROFILE_KEY);

    h.press(NEW_PROFILE_SAVE_KEY);

    assert!(h.state().new_profile_row().name().focused);
    assert!(h.has_key(NAME_ISSUE_KEY));
    assert!(h.take_calls().is_empty());
}

#[test]
fn escape_in_the_name_field_closes_the_row_and_keeps_the_sheet() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.press(NEW_PROFILE_KEY);
    h.type_into(NEW_PROFILE_NAME_KEY, "second");

    h.key(Key::Escape);

    assert!(!h.has_key(NEW_PROFILE_ROW_KEY));
    assert!(h.state().sheet.is_some());
    assert_eq!(h.focused().as_deref(), Some(NEW_PROFILE_KEY));
}
