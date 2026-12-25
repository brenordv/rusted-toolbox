use super::*;
use crate::state::{Input, SheetPurpose};
use crate::test_harness::builders::{
    FACTORY_FLOOR, HOME_BROKER, HOME_HOST, factory_config, home_config, home_open, launch_folder,
    listing, load, prepare, profile_home, state, test_workspace, with_profiles,
};
use common_gui_rune::notices::ToastKind;
use rstest::rstest;

fn launch_home() -> ConfigHome {
    ConfigHome::CurrentFolder(launch_folder())
}

/// The request of the load `out` starts.
fn load_request(out: &Outcome) -> u64 {
    match out.effects.as_slice() {
        [Effect::LoadProfile { request, .. }] => *request,
        other => panic!("expected LoadProfile, got {other:?}"),
    }
}

fn note(s: &AppState) -> Option<String> {
    s.profiles().note().map(ProfileNote::text)
}

#[test]
fn a_pick_loads_the_profile_and_its_answer_replaces_the_form_and_moves_the_archive() {
    let mut s = with_profiles(state());

    let picked = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    let before = s.form.host.text.clone();
    let out = s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });

    assert_eq!(before, "localhost");
    assert_eq!(s.form.host.text, HOME_HOST);
    assert_eq!(s.profile_label(), HOME_BROKER);
    assert!(s.form.password_is_stored());
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::SwitchDataFolder(paths)] if *paths == s.data_paths()
    ));
    assert!(
        s.data_paths()
            .base()
            .starts_with(profile_home(HOME_BROKER).dir())
    );
}

#[test]
fn a_launch_folder_that_is_a_profiles_folder_keeps_both_homes_apart() {
    let mut s = state();
    let ConfigHome::Profile(home_broker) = profile_home(HOME_BROKER) else {
        panic!("a profile home");
    };
    let folder = home_broker.dir().to_path_buf();
    s.set_launch(folder.clone(), Ok(test_workspace()));

    let to_profile = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    s.apply(Input::ProfileLoaded {
        request: load_request(&to_profile),
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });
    let open = (s.profile_label(), s.form.host.text.clone());
    let to_launch = s.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(folder)));

    assert_eq!(open, (HOME_BROKER.to_owned(), HOME_HOST.to_owned()));
    assert!(matches!(
        to_profile.effects.as_slice(),
        [Effect::LoadProfile { home: ConfigHome::Profile(profile), .. }]
            if profile.name() == HOME_BROKER
    ));
    assert!(matches!(
        to_launch.effects.as_slice(),
        [Effect::LoadProfile {
            home: ConfigHome::CurrentFolder(_),
            ..
        }]
    ));
}

#[test]
fn going_back_to_no_profile_gives_the_defaults() {
    let mut s = home_open();

    load(&mut s, launch_home(), MqttConfig::defaults());

    assert_eq!(s.form.host.text, "localhost");
    assert_eq!(s.profile_label(), "No profile");
}

#[rstest]
#[case::gone(Ok(ConfigLoad::Missing), "its config.json is gone")]
#[case::foreign(Ok(ConfigLoad::Foreign), "its config.json belongs to another tool")]
#[case::broken(Err("not valid JSON".to_owned()), "not valid JSON")]
fn a_profile_that_cannot_open_changes_only_the_note(
    #[case] result: Result<ConfigLoad<MqttConfig>, String>,
    #[case] why: &str,
) {
    let mut s = with_profiles(state());
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.form.host.replace_text("typed.example");
    let picked = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));

    let out = s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result,
    });

    assert!(out.effects.is_empty());
    assert_eq!(s.form.host.text, "typed.example");
    assert_eq!(s.profile_label(), "No profile");
    assert_eq!(
        note(&s),
        Some(format!(
            "Couldn't open profile {HOME_BROKER}: {why}. Pick another profile or fix its \
             config.json."
        ))
    );
}

#[test]
fn an_answer_for_no_profile_that_holds_no_config_gives_the_defaults() {
    let mut s = home_open();
    let picked = s.apply(Input::ProfilePicked(launch_home()));

    s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result: Ok(ConfigLoad::Missing),
    });

    assert_eq!(s.form.host.text, "localhost");
    assert_eq!(s.profile_label(), "No profile");
}

#[test]
fn a_switch_that_drops_a_typed_password_says_so() {
    let mut s = with_profiles(state());
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.form.password_edit_mut().replace_text("marker-7");

    load(&mut s, profile_home(HOME_BROKER), home_config());

    assert!(!s.form.password_is_typed());
    assert_eq!(
        note(&s).as_deref(),
        Some("The password you typed was cleared; it wasn't saved.")
    );
}

#[test]
fn a_note_that_lands_with_the_sheet_closed_is_a_toast() {
    let mut s = with_profiles(state());
    let picked = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));

    s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result: Ok(ConfigLoad::Missing),
    });

    let toasts = s.notices().toasts().entries();
    assert_eq!(note(&s), None);
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].options.kind, ToastKind::Danger);
}

#[test]
fn a_switch_clears_a_failure_the_old_form_caused() {
    let mut s = with_profiles(state());
    let attempt = prepare(&mut s);
    s.apply(Input::SessionReady {
        attempt,
        result: Err("no archive".to_owned()),
    });
    s.show_issues = true;

    load(&mut s, profile_home(FACTORY_FLOOR), factory_config());

    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert!(!s.show_issues);
}

#[test]
fn a_pick_during_a_save_is_refused_and_an_answer_that_lands_in_one_does_not_switch() {
    let mut s = with_profiles(state());
    let picked = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    // Connect is refused while a profile loads, so only a save can take the lock here.
    s.save_status = SaveStatus::Saving(crate::state::SaveTo::Home(s.form.pending_save()));

    s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result: Ok(ConfigLoad::Loaded(Box::new(home_config()))),
    });
    let refused = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));

    assert_eq!(s.form.host.text, "localhost");
    assert!(!refused.changed && refused.effects.is_empty());
    assert!(
        s.notices().toasts().entries()[0]
            .options
            .text
            .starts_with("Not switched. "),
        "{:?}",
        s.notices().toasts().entries()
    );
}

#[test]
fn picking_the_open_home_loads_nothing_and_drops_a_pending_load() {
    let mut s = home_open();

    let same = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    let picked = s.apply(Input::ProfilePicked(profile_home(FACTORY_FLOOR)));
    let back = s.apply(Input::ProfilePicked(profile_home(HOME_BROKER)));
    let late = s.apply(Input::ProfileLoaded {
        request: load_request(&picked),
        result: Ok(ConfigLoad::Loaded(Box::new(factory_config()))),
    });

    assert!(!same.changed && same.effects.is_empty());
    assert!(back.changed && back.effects.is_empty());
    assert!(!late.changed);
    assert_eq!(s.form.host.text, HOME_HOST);
}

#[test]
fn a_stale_listing_is_dropped() {
    let mut s = with_profiles(state());
    let out = s.apply(Input::OpenSheet(SheetPurpose::Connect));
    let [Effect::ListProfiles { request, .. }] = out.effects.as_slice() else {
        panic!("expected ListProfiles, got {:?}", out.effects);
    };

    let stale = s.apply(Input::ProfilesListed {
        request: request + 1,
        result: Ok(Vec::new()),
    });
    let listed = s.apply(Input::ProfilesListed {
        request: *request,
        result: Ok(listing()),
    });

    assert!(!stale.changed && listed.changed);
    assert_eq!(s.profiles().list().entries().map(<[_]>::len), Some(3));
}
