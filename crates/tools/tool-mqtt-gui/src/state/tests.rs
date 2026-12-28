use super::*;
use crate::test_harness::builders::{
    HOME_BROKER, at, broker_up, connect, containing, delivery, done, home_open, prepare, profile,
    state, stopped,
};
use common_gui_capture::quit::STILL_FINISHING_AFTER;
use common_gui_rune::tokens::{INSPECTOR_MAX, INSPECTOR_MIN, WORKSPACE_MIN};
use mqtt_core::session::SessionEnd;
use rstest::rstest;
use std::path::Path;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A state whose Save profile runs.
pub(super) fn saving() -> AppState {
    let mut s = home_open();
    s.apply(Input::SavePressed);
    assert!(s.save_status.is_saving());
    s
}

fn preparing() -> AppState {
    let mut s = state();
    prepare(&mut s);
    s
}

fn connecting() -> AppState {
    let mut s = state();
    connect(&mut s, &runtime());
    s
}

fn connected() -> AppState {
    let mut s = connecting();
    s.apply(delivery(0, vec![broker_up(false, 0)]));
    s
}

fn stopping() -> AppState {
    let mut s = connected();
    s.apply(Input::DisconnectPressed);
    s
}

fn toast_texts(s: &AppState) -> Vec<&str> {
    s.notices()
        .toasts()
        .entries()
        .iter()
        .map(|entry| entry.options.text.as_str())
        .collect()
}

/// `at()` plus one second more than a close waits for running work.
fn overdue() -> DateTime<Utc> {
    at() + STILL_FINISHING_AFTER + chrono::TimeDelta::seconds(1)
}

// The sheet.

#[test]
fn a_first_launch_shows_the_defaults_with_no_profile_and_nothing_running() {
    let s = state();

    assert_eq!(s.form.host.text, "localhost");
    assert_eq!(s.profile_label(), "No profile");
    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert!(s.sheet.is_none() && !s.show_issues && s.running_jobs().is_empty());
}

#[test]
fn opening_the_sheet_lists_the_profiles() {
    let mut s = home_open();

    let out = s.apply(Input::OpenSheet(SheetPurpose::Connect));

    assert!(s.sheet.is_some());
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::ListProfiles { .. }]
    ));
}

#[test]
fn opening_the_sheet_after_a_failure_or_with_no_workspace_lists_nothing() {
    let mut s = state();
    let attempt = prepare(&mut s);
    s.apply(Input::SessionReady {
        attempt,
        result: Err("no archive".to_owned()),
    });

    let out = s.apply(Input::OpenSheet(SheetPurpose::Connect));

    assert!(s.sheet.is_some() && out.effects.is_empty());
    assert!(matches!(s.connection, ConnectionState::Failed(_)));
}

#[rstest]
#[case::preparing(preparing())]
#[case::connecting(connecting())]
#[case::connected(connected())]
#[case::stopping(stopping())]
fn the_sheet_stays_closed_while_a_session_is_active(#[case] mut s: AppState) {
    let out = s.apply(Input::OpenSheet(SheetPurpose::Connect));

    assert!(s.sheet.is_none());
    assert!(!out.changed && out.effects.is_empty());
}

#[test]
fn closing_the_sheet_keeps_the_form_and_hides_the_typed_password() {
    let mut s = state();
    s.apply(Input::OpenSheet(SheetPurpose::Connect));
    s.profile_picker_open = true;
    s.form.host.replace_text("broker.example");
    let password = s.form.password_edit_mut();
    password.replace_text("marker-7");
    password.set_revealed(true);

    s.apply(Input::CloseSheet);

    assert!(s.sheet.is_none() && !s.profile_picker_open);
    assert_eq!(s.form.host.text, "broker.example");
    assert!(s.form.password_is_typed());
    assert!(!s.form.password_edit().is_revealed());
}

#[test]
fn a_picked_ca_file_is_kept_until_it_is_cleared() {
    let mut s = state();

    s.apply(Input::CaFilePicked(PathBuf::from("certs/ca.crt")));
    let picked = s.form.ca_file.clone();
    s.apply(Input::CaFileCleared);

    assert_eq!(
        picked,
        Some(Path::new("certs/ca.crt").display().to_string())
    );
    assert_eq!(s.form.ca_file, None);
}

// Save profile.

#[test]
fn save_profile_with_no_profile_open_is_refused() {
    let mut s = state();

    let out = s.apply(Input::SavePressed);

    assert!(!out.changed && out.effects.is_empty());
    assert!(matches!(s.save_status, SaveStatus::Idle));
}

#[test]
fn save_profile_writes_the_open_profile_and_its_answer_marks_it_saved() {
    let mut s = home_open();
    s.form.qos = 2;

    let out = s.apply(Input::SavePressed);
    let [Effect::SaveConfig(request)] = out.effects.as_slice() else {
        panic!("expected SaveConfig, got {:?}", out.effects);
    };
    let saving = s.save_status.is_saving();
    s.apply(Input::ConfigSaved(Ok(())));

    assert_eq!(request.profile.name(), HOME_BROKER);
    assert_eq!(request.config.read.qos, 2);
    assert_eq!(request.paths, s.data_paths());
    assert!(saving);
    assert!(matches!(s.save_status, SaveStatus::Saved));
}

#[test]
fn save_profile_writes_the_applied_rules() {
    let mut s = home_open();
    s.read.rules_applied = containing(&["bacon"]);

    let out = s.apply(Input::SavePressed);

    let [Effect::SaveConfig(request)] = out.effects.as_slice() else {
        panic!("expected SaveConfig, got {:?}", out.effects);
    };
    assert_eq!(request.config.read.filters, containing(&["bacon"]));
}

#[test]
fn a_saved_typed_password_becomes_the_stored_one() {
    let mut s = home_open();
    s.form.password_edit_mut().replace_text("marker-7");
    let out = s.apply(Input::SavePressed);
    let typed = matches!(
        out.effects.as_slice(),
        [Effect::SaveConfig(request)] if request.given.password.is_some()
    );

    s.apply(Input::ConfigSaved(Ok(())));

    assert!(typed);
    assert!(s.form.password_is_stored() && !s.form.password_is_typed());
}

#[test]
fn save_profile_with_form_issues_shows_them_and_saves_nothing() {
    let mut s = home_open();
    s.form.topics.replace_text("a/#/b");

    let out = s.apply(Input::SavePressed);

    assert!(s.show_issues && out.effects.is_empty());
    assert!(matches!(s.save_status, SaveStatus::Idle));
}

#[test]
fn a_second_save_profile_waits_for_the_first() {
    let mut s = saving();

    let out = s.apply(Input::SavePressed);

    assert!(!out.changed && out.effects.is_empty());
}

#[test]
fn save_profile_and_connect_are_refused_while_a_profile_loads() {
    let mut s = home_open();
    s.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(
        crate::test_harness::builders::launch_folder(),
    )));

    let saved = s.apply(Input::SavePressed);
    let connected = s.apply(Input::ConnectPressed);

    assert!(!saved.changed && saved.effects.is_empty());
    assert!(!connected.changed && connected.effects.is_empty());
}

#[test]
fn a_failed_save_says_so_in_the_footer_and_in_a_toast() {
    let mut s = saving();

    let out = s.apply(Input::ConfigSaved(Err("disk full".to_owned())));

    assert!(matches!(&s.save_status, SaveStatus::Failed(text) if text == "disk full"));
    assert_eq!(toast_texts(&s), ["Could not save the profile: disk full"]);
    assert_eq!(out.motion, Motion::Animated);
}

#[test]
fn a_save_answer_nothing_waits_for_changes_nothing() {
    let mut s = home_open();

    let out = s.apply(Input::ConfigSaved(Err("late".to_owned())));

    assert!(!out.changed);
    assert!(matches!(s.save_status, SaveStatus::Idle));
    assert!(toast_texts(&s).is_empty());
}

#[test]
fn a_ca_file_inside_the_profile_folder_is_saved_relative_to_it() {
    let mut s = home_open();
    s.form.tls_on = true;
    let dir = profile(HOME_BROKER).dir().to_path_buf();
    s.apply(Input::CaFilePicked(dir.join("ca.crt")));

    let out = s.apply(Input::SavePressed);

    assert!(matches!(
        out.effects.as_slice(),
        [Effect::SaveConfig(request)]
            if matches!(&request.config.target.tls,
                mqtt_core::config::TlsConfig::CaFile { path } if path == "ca.crt")
    ));
}

// The data folder.

#[rstest]
#[case::preparing(preparing(), "session")]
#[case::connecting(connecting(), "session")]
#[case::connected(connected(), "session")]
#[case::stopping(stopping(), "session")]
#[case::saving(saving(), "save")]
fn a_data_folder_in_use_does_not_change(#[case] mut s: AppState, #[case] holder: &str) {
    let before = s.form.data_folder.clone();

    let out = s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));

    assert!(
        s.data_folder_lock()
            .is_some_and(|lock| lock.contains(holder))
    );
    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(s.form.data_folder, before);
}

#[test]
fn a_picked_data_folder_moves_the_archive_and_forgets_the_stored_password() {
    let mut s = home_open();
    let stored = s.form.password_is_stored();

    let out = s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));

    assert!(stored && !s.form.password_is_stored());
    assert!(matches!(
        out.effects.as_slice(),
        [Effect::SwitchDataFolder(paths)] if *paths == s.data_paths()
    ));
}

#[test]
fn a_data_folder_picked_while_a_profile_loads_is_ignored() {
    let mut s = home_open();
    s.apply(Input::ProfilePicked(ConfigHome::CurrentFolder(
        crate::test_harness::builders::launch_folder(),
    )));

    let out = s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));

    assert!(!out.changed && out.effects.is_empty());
}

#[test]
fn a_picked_data_folder_clears_a_failed_save() {
    let mut s = saving();
    s.apply(Input::ConfigSaved(Err("disk full".to_owned())));

    s.apply(Input::DataFolderPicked(PathBuf::from("elsewhere")));

    assert!(matches!(s.save_status, SaveStatus::Idle));
}

// Quitting.

#[test]
fn closing_with_nothing_running_quits_once() {
    let mut s = state();

    let closed = s.apply(Input::WindowClosed(at()));
    let again = s.apply(Input::WindowClosed(at()));

    assert!(matches!(closed.effects.as_slice(), [Effect::Quit]));
    assert!(again.effects.is_empty());
}

#[test]
fn a_session_that_outlives_the_close_bound_reopens_the_window_with_force_quit() {
    let mut s = connected();
    s.apply(Input::WindowClosed(at()));
    let early = s.apply(Input::Tick(at() + STILL_FINISHING_AFTER));

    let out = s.apply(Input::Tick(overdue()));

    assert!(early.effects.is_empty());
    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert_eq!(s.waited(), Some(&[Job::Session][..]));
    assert_eq!(s.section, Section::Read);
    let forced = s.apply(Input::ForceQuit);
    let closed = s.apply(Input::WindowClosed(at()));
    assert!(matches!(forced.effects.as_slice(), [Effect::Quit]));
    assert!(
        !closed
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::Quit)),
        "{:?}",
        closed.effects
    );
}

#[test]
fn force_quit_with_nothing_overdue_is_refused() {
    let mut s = connected();
    s.apply(Input::WindowClosed(at()));

    let out = s.apply(Input::ForceQuit);

    assert!(!out.changed && out.effects.is_empty());
}

#[test]
fn the_notice_goes_when_the_work_it_waited_for_ends() {
    let mut s = connected();
    s.apply(Input::WindowClosed(at()));
    s.apply(Input::Tick(overdue()));

    let out = s.apply(stopped(0));

    assert_eq!(s.waited(), None);
    assert!(out.changed && out.effects.is_empty(), "{:?}", out.effects);
}

#[test]
fn a_running_save_holds_the_quit_until_it_answers() {
    let mut s = saving();

    let closed = s.apply(Input::WindowClosed(at()));
    let saved = s.apply(Input::ConfigSaved(Ok(())));

    assert!(closed.effects.is_empty());
    assert!(matches!(saved.effects.as_slice(), [Effect::Quit]));
}

#[test]
fn a_save_that_fails_after_the_close_brings_the_window_back_with_the_failure() {
    let mut s = saving();
    s.apply(Input::WindowClosed(at()));

    let out = s.apply(Input::ConfigSaved(Err("disk full".to_owned())));

    assert!(matches!(out.effects.as_slice(), [Effect::ReopenWindow]));
    assert!(!s.window_is_closed());
    assert_eq!(toast_texts(&s), ["Could not save the profile: disk full"]);
}

#[test]
fn a_session_that_fails_after_force_quit_opens_no_window() {
    let mut s = connected();
    s.apply(Input::WindowClosed(at()));
    s.apply(Input::Tick(overdue()));
    s.apply(Input::ForceQuit);
    s.apply(Input::WindowClosed(overdue()));

    let waited = s.apply(Input::Tick(
        overdue() + STILL_FINISHING_AFTER + chrono::TimeDelta::seconds(1),
    ));
    let out = s.apply(done(0, SessionEnd::Failed("disk full".to_owned()), 1));

    assert!(waited.effects.is_empty(), "{:?}", waited.effects);
    assert!(matches!(s.connection, ConnectionState::Failed(_)));
    assert!(out.effects.is_empty(), "{:?}", out.effects);
}

#[test]
fn the_still_finishing_notice_says_what_runs_and_what_force_quit_costs() {
    assert_eq!(
        still_finishing_text(&[Job::Session, Job::Save]),
        "Still writing the session's message files and saving the config. Force quit ends \
         mqtt-gui now and everything it is running; received messages are safe in the archive, \
         and mqtt export or the Export section can write the missing message files; the save may \
         be incomplete."
    );
}

#[rstest]
#[case::one_from_read(Job::ReadMessageExport, "exporting a message from Read")]
#[case::one_from_export(Job::ArchiveMessageExport, "exporting a message from Export")]
#[case::every_match(Job::BulkExport, "writing the export")]
#[case::publish(Job::Publish, "publishing")]
fn the_still_finishing_notice_names_the_work_of_each_section(
    #[case] job: Job,
    #[case] expected: &str,
) {
    let notice = still_finishing_text(&[job]);

    assert!(
        notice.starts_with(&format!("Still {expected}. ")),
        "{notice}"
    );
}

// The window.

#[test]
fn a_tick_with_nothing_to_move_changes_nothing() {
    let mut s = state();

    let out = s.apply(Input::Tick(at()));

    assert!(!out.changed && out.effects.is_empty());
    assert_eq!(s.log_clock(), at());
}

#[test]
fn error_details_open_over_the_popover_and_close() {
    let mut s = state();
    s.pill_open = true;

    s.apply(Input::ShowDetails {
        title: "Connection failed".to_owned(),
        text: "why".to_owned(),
        toast: None,
    });
    let open = s.notices().details().is_some() && !s.pill_open;
    let closed = s.apply(Input::CloseDetails);
    let again = s.apply(Input::CloseDetails);

    assert!(open && closed.changed && !again.changed);
    assert!(s.notices().details().is_none());
}

#[test]
fn the_system_appearance_changes_the_theme_once() {
    let mut s = state();
    let first = s.apply(Input::AppearanceChanged(false));

    let again = s.apply(Input::AppearanceChanged(false));

    assert!(first.changed && !again.changed);
    assert!(!s.theme.dark(true));
}

#[test]
fn the_sidebar_yields_in_the_smallest_window_and_a_drag_starts_from_what_shows() {
    let mut s = state();
    s.sidebar.set_width(SIDEBAR_MAX);
    s.window_width = Some(WORKSPACE_MIN.0);

    let shown = s.pane_fit(WORKSPACE_MIN.0).sidebar;
    let held = s.held_pane().width();

    assert!((SIDEBAR_MIN..=SIDEBAR_MAX).contains(&shown));
    assert_eq!(held, shown);
}

#[test]
fn the_inspector_yields_in_the_smallest_window_and_a_drag_starts_from_what_shows() {
    let mut s = state();
    s.read.inspector.pane.set_open(true);
    s.read.inspector.pane.set_width(INSPECTOR_MAX);
    s.window_width = Some(WORKSPACE_MIN.0);

    let shown = s.pane_fit(WORKSPACE_MIN.0).inspector.unwrap();
    let held = s.held_inspector().width();

    assert!((INSPECTOR_MIN..INSPECTOR_MAX).contains(&shown));
    assert_eq!(held, shown);
}

#[test]
fn a_drag_of_the_export_inspector_starts_from_what_shows_and_leaves_the_one_of_read() {
    let mut s = state();
    s.apply(Input::SectionPicked(Section::Export));
    for pane in [&mut s.archive.inspector.pane, &mut s.read.inspector.pane] {
        pane.set_open(true);
        pane.set_width(INSPECTOR_MAX);
    }
    s.window_width = Some(WORKSPACE_MIN.0);

    let shown = s.pane_fit(WORKSPACE_MIN.0).inspector.unwrap();
    let held = s.held_export_inspector().width();

    assert!((INSPECTOR_MIN..INSPECTOR_MAX).contains(&shown));
    assert_eq!(held, shown);
    assert_eq!(s.read.inspector.pane.width(), INSPECTOR_MAX);
}

#[test]
fn debug_of_the_state_shows_no_field_text() {
    let mut s = state();
    s.form.host.replace_text("marker-host");
    s.form.username.replace_text("marker-user");
    s.form.password_edit_mut().replace_text("marker-password");

    let shown = format!("{s:?}");

    assert!(!shown.contains("marker"), "{shown}");
}
