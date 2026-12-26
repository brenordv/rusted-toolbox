use super::*;
use crate::test_profiles::{
    BILLING, ORDERS, Password, SAVING_WORDS, SCRATCH, TestConfig, UNSAVED_WORDS, launch_folder,
    launch_home, listing, profile_home, ready, test_workspace,
};

const LOCK: &str = "The data folder can change once the session ends.";

type TestProfiles = Profiles<TestConfig, Password>;

fn launched() -> TestProfiles {
    let mut profiles = Profiles::new(PathBuf::from("elsewhere"));
    profiles.set_launch(launch_folder(), Ok(test_workspace()));
    profiles
}

/// [`launched`] with [`listing`] listed.
fn listed() -> TestProfiles {
    let mut profiles = launched();
    let (request, _) = profiles.refresh().unwrap();
    assert!(profiles.listed(request, Ok(listing())));
    profiles
}

fn names(profiles: &TestProfiles) -> Option<Vec<&str>> {
    profiles
        .list()
        .entries()
        .map(|entries| entries.iter().map(|entry| entry.profile.name()).collect())
}

/// The request id of a pick that starts a load of `to`.
fn pick(profiles: &mut TestProfiles, to: ConfigHome) -> u64 {
    match profiles.picked(to.clone(), None) {
        PickOutcome::Load { request, home } => {
            assert_eq!(home, to);
            request
        }
        other => panic!("expected a load, got {other:?}"),
    }
}

fn config() -> Result<ConfigLoad<TestConfig>, String> {
    Ok(ConfigLoad::Loaded(Box::default()))
}

fn apply(outcome: LoadOutcome<TestConfig>) -> HomeChange {
    match outcome {
        LoadOutcome::Apply { change, .. } => change,
        LoadOutcome::Stale => panic!("the load was dropped"),
        LoadOutcome::NotSwitched(reason) => panic!("not switched: {reason}"),
    }
}

#[test]
fn a_state_built_without_a_launch_has_no_workspace_to_list() {
    let mut profiles = TestProfiles::new(launch_folder());

    assert_eq!(profiles.workspace(), Err(NO_WORKSPACE));
    assert!(profiles.refresh().is_none());
    assert!(matches!(profiles.list(), ProfileList::NotLoaded));
    assert_eq!(profiles.home(), &launch_home());
}

#[test]
fn a_launch_moves_the_home_and_drops_what_was_listed() {
    let mut profiles = listed();

    profiles.set_launch(PathBuf::from("another"), Err("no home folder".to_owned()));

    assert_eq!(
        profiles.home(),
        &ConfigHome::CurrentFolder(PathBuf::from("another"))
    );
    assert_eq!(profiles.launch_folder(), Path::new("another"));
    assert_eq!(profiles.workspace(), Err("no home folder"));
    assert!(matches!(profiles.list(), ProfileList::NotLoaded));
}

#[test]
fn a_new_listing_keeps_the_previous_entries_until_it_lands() {
    let mut profiles = listed();

    let (request, workspace) = profiles.refresh().unwrap();
    let meanwhile = names(&profiles).map(|names| names.join(","));
    let taken = profiles.listed(request, Ok(vec![ready(ORDERS)]));

    assert_eq!(workspace, test_workspace());
    assert_eq!(meanwhile.as_deref(), Some("billing,orders,scratch"));
    assert!(taken);
    assert_eq!(names(&profiles), Some(vec![ORDERS]));
}

#[test]
fn a_listing_asked_again_while_one_runs_keeps_the_entries_and_drops_the_older_answer() {
    let mut profiles = listed();
    let (older, _) = profiles.refresh().unwrap();
    let (newer, _) = profiles.refresh().unwrap();

    let stale = profiles.listed(older, Ok(Vec::new()));

    assert!(!stale);
    assert_eq!(names(&profiles), Some(vec![BILLING, ORDERS, SCRATCH]));
    assert!(profiles.listed(newer, Ok(Vec::new())));
    assert_eq!(names(&profiles), Some(Vec::new()));
}

#[test]
fn a_listing_answered_twice_is_taken_once() {
    let mut profiles = launched();
    let (request, _) = profiles.refresh().unwrap();
    profiles.listed(request, Ok(listing()));

    let again = profiles.listed(request, Err("gone".to_owned()));

    assert!(!again);
    assert!(matches!(profiles.list(), ProfileList::Loaded(_)));
}

#[test]
fn a_failed_listing_shows_no_entries_and_the_next_one_starts_from_none() {
    let mut profiles = listed();
    let (request, _) = profiles.refresh().unwrap();

    let taken = profiles.listed(request, Err("access denied".to_owned()));
    let after_failure = names(&profiles).is_none();
    let text = match profiles.list() {
        ProfileList::Failed(text) => text.clone(),
        other => panic!("expected a failed listing, got {other:?}"),
    };
    profiles.refresh();

    assert!(taken && after_failure);
    assert_eq!(text, "access denied");
    assert!(names(&profiles).is_none());
}

#[test]
fn a_pick_under_the_lock_starts_nothing_and_keeps_the_pending_load() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));

    let refused = profiles.picked(profile_home(BILLING), Some(LOCK));

    assert_eq!(refused, PickOutcome::Refused(LOCK));
    assert!(matches!(
        profiles.switch(),
        ProfileSwitch::Loading { request: pending, to }
            if *pending == request && *to == profile_home(ORDERS)
    ));
}

#[test]
fn picking_the_current_home_drops_a_pending_load() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));

    let dropped = profiles.picked(launch_home(), None);
    let answer = profiles.loaded(request, config(), None);

    assert_eq!(dropped, PickOutcome::DroppedPending);
    assert!(!profiles.loading());
    assert!(matches!(answer, LoadOutcome::Stale));
    assert_eq!(profiles.home(), &launch_home());
}

#[test]
fn picking_the_current_home_with_nothing_pending_changes_nothing() {
    let mut profiles = listed();

    assert_eq!(profiles.picked(launch_home(), None), PickOutcome::NoChange);
    assert!(!profiles.loading());
}

#[test]
fn the_latest_pick_wins_and_the_older_answer_is_dropped() {
    let mut profiles = listed();
    let older = pick(&mut profiles, profile_home(ORDERS));
    let newer = pick(&mut profiles, profile_home(BILLING));

    let stale = profiles.loaded(older, config(), None);
    let still_loading = profiles.loading();
    let change = apply(profiles.loaded(newer, config(), None));

    assert!(matches!(stale, LoadOutcome::Stale));
    assert!(still_loading);
    assert_eq!(change.to(), &profile_home(BILLING));
    assert!(!profiles.loading());
}

#[test]
fn a_load_that_lands_with_none_pending_is_dropped() {
    let mut profiles = listed();

    let answer = profiles.loaded(1, config(), None);

    assert!(matches!(answer, LoadOutcome::Stale));
    assert_eq!(profiles.home(), &launch_home());
}

#[test]
fn a_load_that_lands_under_the_lock_moves_nothing_and_ends() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));

    let answer = profiles.loaded(request, config(), Some(LOCK));

    assert!(matches!(answer, LoadOutcome::NotSwitched(reason) if reason == LOCK));
    assert!(!profiles.loading());
    assert_eq!(profiles.home(), &launch_home());
}

#[test]
fn only_the_change_a_load_gives_moves_the_home() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));

    let change = apply(profiles.loaded(request, config(), None));
    let before = profiles.home().clone();
    profiles.apply_home(change);

    assert_eq!(before, launch_home());
    assert_eq!(profiles.home(), &profile_home(ORDERS));
}

#[test]
fn a_load_hands_on_a_failed_reading() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));

    let answer = profiles.loaded(request, Err("unreadable".to_owned()), None);

    assert!(matches!(
        answer,
        LoadOutcome::Apply { result: Err(text), .. } if text == "unreadable"
    ));
}

#[test]
fn listing_and_load_requests_share_ids_that_only_go_up() {
    let mut profiles = launched();

    let (listing, _) = profiles.refresh().unwrap();
    let load = pick(&mut profiles, profile_home(ORDERS));
    let again = profiles.start_load(profile_home(ORDERS)).0;
    let other = profiles.next_request();

    assert!(listing < load && load < again && again < other);
}

#[test]
fn a_load_carries_the_home_it_was_given_even_when_the_launch_folder_is_a_profiles_folder() {
    let mut profiles = launched();
    let orders = profile_home(ORDERS);
    profiles.set_launch(orders.dir().to_path_buf(), Ok(test_workspace()));
    let launch = profiles.home().clone();

    let picked = profiles.picked(orders.clone(), None);
    let (_, started) = profiles.start_load(launch.clone());

    assert_eq!(launch.dir(), orders.dir());
    assert!(
        matches!(&picked, PickOutcome::Load { home: ConfigHome::Profile(profile), .. }
            if profile.name() == ORDERS),
        "{picked:?}"
    );
    assert!(
        matches!(started, ConfigHome::CurrentFolder(_)),
        "{started:?}"
    );
}

#[test]
fn a_load_of_the_current_home_starts_and_drops_the_note() {
    let mut profiles = launched();
    profiles.set_note(Some(ProfileNote::NotSwitched(LOCK)));

    let (request, home) = profiles.start_load(launch_home());

    assert!(profiles.note().is_none());
    assert_eq!(home, launch_home());
    assert!(matches!(
        profiles.switch(),
        ProfileSwitch::Loading { request: pending, .. } if *pending == request
    ));
}

#[rstest::rstest]
#[case::launch("Launch folder", Some(launch_home()))]
#[case::ready(ORDERS, Some(profile_home(ORDERS)))]
#[case::cannot_load(SCRATCH, None)]
#[case::not_listed("payments", None)]
fn a_picker_label_names_the_launch_folder_or_a_profile_that_loads(
    #[case] label: &str,
    #[case] home: Option<ConfigHome>,
) {
    assert_eq!(listed().home_for_label(label, &SAVING_WORDS), home);
}

#[test]
fn a_current_home_the_listing_dropped_keeps_its_label() {
    let mut profiles = listed();
    let request = pick(&mut profiles, profile_home(ORDERS));
    let change = apply(profiles.loaded(request, config(), None));
    profiles.apply_home(change);
    let (request, _) = profiles.refresh().unwrap();
    profiles.listed(request, Ok(Vec::new()));

    assert_eq!(
        profiles.home_for_label(ORDERS, &UNSAVED_WORDS),
        Some(profile_home(ORDERS))
    );
    assert_eq!(
        profiles.home_for_label("No profile", &UNSAVED_WORDS),
        Some(launch_home())
    );
    assert_eq!(
        profiles.home_for_label("Launch folder", &UNSAVED_WORDS),
        None
    );
}

#[test]
fn a_home_reads_as_the_words_launch_entry_or_the_profiles_name() {
    assert_eq!(home_label(&launch_home(), &SAVING_WORDS), "Launch folder");
    assert_eq!(home_label(&launch_home(), &UNSAVED_WORDS), "No profile");
    assert_eq!(home_label(&profile_home(ORDERS), &SAVING_WORDS), ORDERS);
    assert_eq!(log_label(&launch_home()), "launch folder");
    assert_eq!(log_label(&profile_home(ORDERS)), ORDERS);
}

#[test]
fn under_the_launch_folder_a_picked_folder_inside_it_reads_as_the_remainder() {
    let inside = launch_folder().join("captures");
    let outside = PathBuf::from("other").join("captures");
    let launch = launch_home();
    let orders = profile_home(ORDERS);

    assert_eq!(data_folder_text(&launch, &inside), "captures");
    assert_eq!(
        data_folder_text(&launch, &launch_folder()),
        launch_folder().display().to_string()
    );
    assert_eq!(
        data_folder_text(&launch, &outside),
        outside.display().to_string()
    );
    assert_eq!(
        data_folder_text(&orders, &inside),
        inside.display().to_string()
    );
}

#[rstest::rstest]
#[case::secret_cleared(
    ProfileNote::SecretCleared(Password),
    "The password you typed was cleared; it wasn't saved.",
    (ToastKind::Info, Some("Profile switched"))
)]
#[case::load_failed(
    ProfileNote::LoadFailed { name: "orders".to_owned(), text: "it is gone.".to_owned() },
    "Couldn't open profile orders: it is gone. Pick another profile or fix its config.json.",
    (ToastKind::Danger, None)
)]
#[case::not_switched(
    ProfileNote::NotSwitched(LOCK),
    "Not switched. The data folder can change once the session ends.",
    (ToastKind::Info, Some("Profile not switched"))
)]
#[case::created(
    ProfileNote::Created("orders".to_owned()),
    "Saved profile orders.",
    (ToastKind::Info, Some("Profile saved"))
)]
#[case::created_not_switched(
    ProfileNote::CreatedNotSwitched { name: "orders".to_owned(), reason: LOCK },
    "Saved profile orders, with what you typed. Not switched. The data folder can change once \
     the session ends. Pick it under Profile in the connection sheet to use it.",
    (ToastKind::Info, Some("Profile not switched"))
)]
fn each_note_has_its_sentence_and_its_toast(
    #[case] note: ProfileNote<Password>,
    #[case] text: &str,
    #[case] toast: (ToastKind, Option<&'static str>),
) {
    assert_eq!(note.text(), text);
    assert_eq!(note.toast(), toast);
    assert_eq!(note.is_failure(), toast.0 == ToastKind::Danger);
}
