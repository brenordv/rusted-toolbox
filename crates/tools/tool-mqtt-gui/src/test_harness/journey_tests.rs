use super::builders::{
    HOME_BROKER, HOME_HOST, answered, at, broker_lost, broker_up, containing, delivery_with, done,
    home_config, listing, message, profile, publish, publish_ended, ready, received, state,
    stats_of, stopped, test_workspace,
};
use super::scenes::{
    PICKER, connected, connecting, failed, failed_long, failed_with, first_sheet, long_error, pick,
    picker_options, retrying, retrying_long, session, session_stopped, sheet_over, still_finishing,
};
use super::services::ServiceCall;
use super::{Harness, lists, shared};
use crate::read::ReadInput;
use crate::state::{ConnectionState, Input, Section};
use crate::views::publish::{BODY_KEY, PUBLISH_KEY, TOPIC_KEY};
use crate::views::{
    CONNECT_KEY, CONNECT_TOOLBAR_KEY, DISCONNECT_KEY, HOST_KEY, PASSWORD_KEY, PILL_KEY,
    REFUSED_KEY, SAVE_PROFILE_KEY, USERNAME_KEY,
};
use common_capture::stats::StatsSnapshot;
use common_capture_store::config_file::ConfigLoad;
use common_gui_capture::views::profiles::{
    NEW_PROFILE_KEY, NEW_PROFILE_NAME_KEY, NEW_PROFILE_SAVE_KEY,
};
use common_gui_rune::tokens::WORKSPACE_SIZE;
use mqtt_core::config::MqttConfig;
use mqtt_core::publisher::PublishEnd;
use mqtt_core::session::{SessionCommand, SessionEnd, SessionEvent, SkipReason, ViewPermit};
use rstest::rstest;
use std::path::PathBuf;
use std::sync::Arc;

// Whole tasks.

#[test]
fn a_message_of_a_first_connect_is_found_opened_and_copied() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("empty-connect");
    h.type_into(HOST_KEY, "broker.example");
    h.press(CONNECT_KEY);
    let (id, _commands) = h.session_ready();
    h.session_events(id, vec![broker_up(false, 0)]);
    h.session_events(id, vec![answered(1, 1)]);
    let answered = (pill(&h), h.has_key(REFUSED_KEY));
    h.rows_land(
        id,
        vec![
            message("home/kitchen", 1),
            received(publish("home/office", b"19.8"), 2),
            message("home/kitchen", 3),
        ],
    );

    h.mod_f();
    h.rt.paste("office");
    shared::settle(&mut h.rt);
    h.answer_search();
    let listed = ["s1", "s2", "s3"].map(|row| h.has_key(row));
    h.press("s2");
    h.press("copy-body");

    assert_eq!(answered, ("Connected · 1 topic filter".to_owned(), true));
    assert_eq!(listed, [false, true, false]);
    assert_eq!(h.clipboard_text().as_deref(), Some("19.8"));
}

#[test]
fn a_broker_that_never_answers_is_given_up_with_disconnect() {
    let (mut h, id, mut commands) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_lost(&long_error())]);
    let retrying = pill(&h);
    h.press("failure-details");
    h.press(common_gui_rune::notices::DONE_KEY);
    h.session_events(id, vec![broker_lost(&long_error())]);

    h.press(DISCONNECT_KEY);
    let stop = commands.try_recv();
    let finishing = pill(&h);
    h.deliver(done(id, SessionEnd::Stopped, 0));

    assert_eq!([retrying, finishing], ["Retrying", "Finishing session"]);
    assert!(matches!(stop, Ok(SessionCommand::Stop)), "{stop:?}");
    assert_eq!(pill(&h), "Not connected");
    assert!(h.has_key("empty-connect") && !h.has_key("retrying-status"));
}

#[test]
fn rules_applied_while_reading_raise_the_count_of_filtered_messages() {
    let (mut h, id, mut commands) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.press("text-mode-trigger");
    h.press_named("text-mode-content", "Contains");
    h.press_named("read-rules", "Keywords or pattern");
    h.rt.paste("office");
    shared::settle(&mut h.rt);
    h.press("apply-rules");
    let sent = commands.try_recv();
    let before = h.name_of("stat-filtered");

    let skipped = SessionEvent::Skipped {
        topic: "home/kitchen".to_owned(),
        reason: SkipReason::Filtered,
        permit: ViewPermit::none(),
    };
    let stats = StatsSnapshot {
        filtered_out: 1,
        ..stats_of([("home/kitchen".to_owned(), 1)])
    };
    h.deliver(delivery_with(id, vec![skipped], Some(stats)));
    h.deliver(Input::Read(ReadInput::ListFlush));
    h.deliver(Input::Tick(at()));

    assert!(
        matches!(&sent, Ok(SessionCommand::UpdateFilters(filters))
            if *filters == containing(&["office"])),
        "{sent:?}"
    );
    assert_eq!(before.as_deref(), Some("Filtered out 0"));
    assert_eq!(
        h.name_of("stat-filtered").as_deref(),
        Some("Filtered out 1")
    );
    assert_eq!(h.state().read.list.len(), 0);
}

#[test]
fn a_reconnect_is_told_in_the_session_log_with_its_attempts() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.session_events(id, vec![broker_lost("connection reset")]);
    h.session_events(id, vec![broker_lost("no route to host")]);
    let lost = pill(&h);

    h.session_events(id, vec![broker_up(true, 2), answered(1, 0)]);
    let back = pill(&h);
    h.press(PILL_KEY);

    assert_eq!([lost, back], ["Reconnecting", "Connected · 1 topic filter"]);
    assert!(h.has_text("Connection lost: connection reset; retrying in 1s"));
    assert!(h.has_text("Reconnected after 2 attempts"));
}

#[test]
fn a_publish_beside_a_session_goes_to_its_broker_and_outlives_it() {
    let mut s = state();
    s.form.host.replace_text("broker.example");
    let mut h = Harness::new(s, WORKSPACE_SIZE);
    let (id, _commands) = h.start_session();
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);
    h.section_chord(Section::Publish);
    h.type_into(TOPIC_KEY, "home/office");
    h.type_into(BODY_KEY, "21.4");
    h.press(PUBLISH_KEY);
    let request = h.publish_asked();
    h.section_chord(Section::Export);
    let reading = h.has_key(DISCONNECT_KEY);

    h.press(DISCONNECT_KEY);
    h.deliver(stopped(id));
    let held = shared::is_disabled(&h.rt, CONNECT_TOOLBAR_KEY);
    let reason = h.description_of(CONNECT_TOOLBAR_KEY);
    h.deliver(publish_ended(request.run, 1, PublishEnd::Completed));

    assert_eq!(request.target.config.target.host, "broker.example");
    assert!(reading && held);
    assert_eq!(reason.as_deref(), Some("A publish is running"));
    assert!(!shared::is_disabled(&h.rt, CONNECT_TOOLBAR_KEY));
    assert!(h.has_text("Published 1 message to home/office"));
}

/// The data folder of the last switch among `calls`.
fn switched_to(calls: Vec<ServiceCall>) -> Option<PathBuf> {
    calls.into_iter().rev().find_map(|call| match call {
        ServiceCall::SwitchDataFolder(paths) => Some(paths.base().to_path_buf()),
        _ => None,
    })
}

#[test]
fn a_new_profile_joins_the_picker_and_every_pick_brings_its_own_settings() {
    let mut h = first_sheet(WORKSPACE_SIZE);
    h.type_into(HOST_KEY, "typed.example");
    h.press(NEW_PROFILE_KEY);
    h.type_into(NEW_PROFILE_NAME_KEY, "second");
    h.press(NEW_PROFILE_SAVE_KEY);
    let created = match h.take_calls().pop() {
        Some(ServiceCall::CreateProfile(request)) => request,
        other => panic!("expected a create, got {other:?}"),
    };
    h.deliver(Input::ProfileCreated {
        request: created.request,
        result: Ok(profile("second")),
    });
    let (mut load, mut list) = (None, None);
    for call in h.take_calls() {
        match call {
            ServiceCall::LoadProfile { request, .. } => load = Some(request),
            ServiceCall::ListProfiles { request, .. } => list = Some(request),
            other => panic!("neither a load nor a listing: {other:?}"),
        }
    }
    h.deliver(loaded(load.unwrap(), created.config.clone()));
    h.deliver(Input::ProfilesListed {
        request: list.unwrap(),
        result: Ok(vec![
            ready(HOME_BROKER, home_config()),
            ready("second", created.config),
        ]),
    });
    let second = switched_to(h.take_calls());
    h.press(PICKER);
    let listed = picker_options(&h);
    h.press(PICKER);

    let request = pick(&mut h, HOME_BROKER);
    h.deliver(loaded(request, home_config()));
    let home = (
        h.state().form.host.text.clone(),
        switched_to(h.take_calls()),
    );
    let request = pick(&mut h, "No profile");
    h.deliver(loaded(request, MqttConfig::defaults()));

    let folder = |name: &str| Some(profile(name).dir().join(".mqtt-data"));
    assert_eq!(listed, ["No profile", HOME_BROKER, "second"]);
    assert_eq!(second, folder("second"));
    assert_eq!(home, (HOME_HOST.to_owned(), folder(HOME_BROKER)));
    assert_eq!(h.state().form.host.text, "localhost");
    assert_eq!(
        switched_to(h.take_calls()),
        Some(PathBuf::from(".mqtt-data"))
    );
    assert!(h.has_text("Not saved. Save as profile… keeps these settings."));
    assert!(!h.has_key(SAVE_PROFILE_KEY));
}

#[test]
fn a_profile_whose_folder_is_the_launch_folder_saves_itself_and_keeps_its_password() {
    let mut s = state();
    s.set_launch(
        profile(HOME_BROKER).dir().to_path_buf(),
        Ok(test_workspace()),
    );
    let mut h = sheet_over(s, WORKSPACE_SIZE, Ok(listing()));
    let first = (
        h.state().form.host.text.clone(),
        h.has_key(SAVE_PROFILE_KEY),
    );
    let request = pick(&mut h, HOME_BROKER);
    h.deliver(loaded(request, home_config()));
    h.take_calls();

    h.press(SAVE_PROFILE_KEY);
    let calls = h.take_calls();
    h.deliver(Input::ConfigSaved(Ok(())));

    let [ServiceCall::SaveConfig(request)] = calls.as_slice() else {
        panic!("expected one SaveConfig, got {calls:?}");
    };
    assert_eq!(first, ("localhost".to_owned(), false));
    assert_eq!(request.config, home_config());
    assert!(request.given.password.is_none());
    assert!(h.has_text("Saved profile home-broker"));
    assert!(h.has_text("Saved in local store"));
}

/// The answer to load `request`: `config`.
fn loaded(request: u64, config: MqttConfig) -> Input {
    Input::ProfileLoaded {
        request,
        result: Ok(ConfigLoad::Loaded(Box::new(config))),
    }
}

// The steps of a connection.

/// The pill's words after "Connection: ".
fn pill(h: &Harness) -> String {
    let name = h.name_of(PILL_KEY).unwrap_or_default();
    name.strip_prefix("Connection: ")
        .unwrap_or_else(|| panic!("the pill is named {name:?}"))
        .to_owned()
}

#[test]
fn a_first_connect_runs_from_the_empty_state_to_messages_and_back() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("empty-connect");
    h.type_into(HOST_KEY, "broker.example");
    h.press(CONNECT_KEY);
    let focus = h.focused();
    let prepared = match h.take_calls().as_slice() {
        [ServiceCall::PrepareSession { attempt, request }] => {
            (*attempt, Arc::clone(&request.config))
        }
        other => panic!("expected one PrepareSession, got {other:?}"),
    };
    let preparing = pill(&h);
    let (session, mut commands) = {
        let (session, commands) = common_gui_capture::bridge::test_support::detached_session(
            prepared.0,
            h.tokio.handle(),
        );
        h.deliver(Input::SessionReady {
            attempt: prepared.0,
            result: Ok(session),
        });
        (prepared.0, commands)
    };
    let connecting = pill(&h);
    h.session_events(session, vec![broker_up(false, 0)]);
    let subscribing = pill(&h);
    h.session_events(session, vec![answered(1, 0), message("home/kitchen", 1)]);
    let subscribed = pill(&h);
    h.press(DISCONNECT_KEY);
    let finishing = pill(&h);
    let stop = commands.try_recv();
    h.deliver(stopped(session));

    assert_eq!(prepared.1.target.host, "broker.example");
    assert!(h.state().sheet.is_none());
    assert_eq!(focus.as_deref(), Some(DISCONNECT_KEY));
    assert_eq!(
        [preparing, connecting, subscribing, subscribed, finishing],
        [
            "Preparing",
            "Connecting",
            "Connected · subscribing",
            "Connected · 1 topic filter",
            "Finishing session"
        ]
    );
    assert!(matches!(stop, Ok(SessionCommand::Stop)), "{stop:?}");
    assert_eq!(pill(&h), "Not connected");
    assert!(h.has_key("empty-connect") && h.has_key("connect"));
}

#[test]
fn a_connect_with_issues_keeps_the_sheet_and_shows_them() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");
    h.type_into(PASSWORD_KEY, "marker-7");
    let before = h.has_text("A password needs a user name");

    h.press(CONNECT_KEY);

    assert!(!before, "an untouched form shows no issue");
    assert!(h.has_text("A password needs a user name"));
    assert!(h.state().sheet.is_some() && h.take_calls().is_empty());
}

#[test]
fn a_started_session_forgets_the_typed_password() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.press("connect");
    h.type_into(USERNAME_KEY, "reader");
    h.type_into(PASSWORD_KEY, "marker-7");
    h.press(CONNECT_KEY);
    let kept_while_preparing = h.state().form.password_is_typed();

    h.session_ready();

    assert!(kept_while_preparing && !h.state().form.password_is_typed());
}

// A broker that does not answer.

#[test]
fn an_unreachable_broker_shows_why_and_that_the_session_keeps_trying() {
    let h = retrying(WORKSPACE_SIZE);

    assert_eq!(pill(&h), "Retrying");
    assert!(h.has_text("Can't reach the broker yet"));
    assert!(h.has_text("connection refused. Still trying; Disconnect to stop."));
    assert!(!h.has_key("failure-details"));
}

#[test]
fn a_repeated_error_is_the_same_announcement_and_a_new_one_replaces_it() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_lost("connection refused")]);
    let first = status(&h);

    h.session_events(id, vec![broker_lost("connection refused")]);
    let repeated = status(&h);
    h.session_events(id, vec![broker_lost("no route to host")]);

    assert_eq!(first, repeated);
    assert_eq!(
        status(&h),
        "no route to host. Still trying; Disconnect to stop."
    );
}

/// The name of the retrying status, which must be a polite live region.
fn status(h: &Harness) -> String {
    let tree = h.a11y();
    let node = shared::a11y_node(&tree, "retrying-status").unwrap();
    assert_eq!(node["role"], "status");
    assert!(lists(node, "states", "live-polite"), "{node}");
    node["name"].as_str().unwrap().to_owned()
}

#[rstest]
#[case::retrying(retrying_long)]
#[case::failed(failed_long)]
fn a_long_error_is_cut_in_place_and_whole_in_its_details(#[case] build: fn((f32, f32)) -> Harness) {
    let mut h = build(WORKSPACE_SIZE);
    let whole = super::scenes::long_error();
    let shown_whole = h.has_text(&whole);

    h.press("failure-details");

    let details = h.state().notices().details().unwrap();
    assert!(!shown_whole);
    assert!(details.text.contains(whole.trim_end()));
}

#[test]
fn an_error_from_the_broker_shows_on_one_line_without_control_characters() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);

    h.session_events(
        id,
        vec![broker_lost("refused\u{1b}[31m\nby \u{202e}policy")],
    );

    let texts: Vec<String> =
        h.rt.elements()
            .into_iter()
            .flat_map(|element| element.text.into_iter().chain(element.label))
            .filter(|text| text.contains("policy"))
            .collect();
    assert!(!texts.is_empty());
    assert!(
        texts
            .iter()
            .all(|text| !text.contains(['\u{1b}', '\u{202e}', '\n'])),
        "{texts:?}"
    );
}

// A connected session.

#[test]
fn a_refused_topic_filter_is_counted_in_a_caption_and_not_in_the_pill() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0)]);
    let subscribing = h.has_text("Subscribing to 1 topic filter.");

    h.session_events(id, vec![answered(1, 1)]);

    assert!(subscribing);
    assert_eq!(pill(&h), "Connected · 1 topic filter");
    assert!(h.has_text("Subscribed to 1 topic filter. New messages appear here as they arrive."));
    assert!(h.has_text("The broker refused 1 topic filter; see the session log."));
    assert!(h.has_key(REFUSED_KEY));
}

#[test]
fn a_lost_connection_reconnects_and_subscribes_again() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);
    h.session_events(id, vec![broker_up(false, 0), answered(1, 0)]);

    h.session_events(id, vec![broker_lost("connection reset")]);
    let lost = pill(&h);
    h.session_events(id, vec![broker_up(true, 1)]);

    assert_eq!(lost, "Reconnecting");
    assert_eq!(pill(&h), "Connected · subscribing");
}

#[test]
fn the_popover_names_the_broker_the_session_uses_and_lists_its_log() {
    let mut h = connected(WORKSPACE_SIZE);

    h.press(PILL_KEY);

    assert!(h.has_text("localhost:1883"));
    assert!(h.has_text("No profile"));
    assert!(h.has_text("Connected to localhost:1883"));
    assert!(h.has_text(env!("CARGO_PKG_VERSION")));
}

#[test]
fn opening_the_popover_clears_the_pills_count_of_new_log_lines() {
    let mut h = retrying(WORKSPACE_SIZE);
    let unseen = h.state().session_log.unseen();

    h.press(PILL_KEY);

    assert!(unseen > 0);
    assert_eq!(h.state().session_log.unseen(), 0);
}

// How a session ends.

#[test]
fn a_connect_the_broker_refused_says_so_and_offers_connect_again() {
    let (mut h, id, _) = session(WORKSPACE_SIZE);

    h.deliver(super::builders::done(
        id,
        SessionEnd::Failed("the broker refused the user name or password".to_owned()),
        0,
    ));
    let text = "Could not connect to localhost:1883: the broker refused the user name or password";
    let shown = h.has_text("Connection failed") && h.has_text(text);
    h.press("empty-connect");

    assert!(shown);
    assert!(h.state().sheet.is_some());
}

#[test]
fn a_session_that_failed_after_it_connected_says_the_messages_are_safe() {
    let h = session_stopped(WORKSPACE_SIZE);

    assert_eq!(pill(&h), "Failed");
    assert!(h.has_text("The session stopped"));
    assert!(h.has_text(
        "the archive is full. Received messages are safe in the archive; mqtt export or the \
         Export section can write what is missing."
    ));
}

#[test]
fn the_popover_of_a_failed_connect_shows_its_error() {
    let mut h = failed_with(WORKSPACE_SIZE, "no archive");

    h.press(PILL_KEY);

    assert!(h.has_text("Error"));
    assert!(!h.has_key("pill-error-details"));
}

#[test]
fn the_popovers_details_replace_it_and_done_goes_back_to_the_pill() {
    let mut h = failed_long(WORKSPACE_SIZE);
    h.press(PILL_KEY);

    h.press("pill-error-details");
    let open = h.state().notices().details().is_some() && !h.state().pill_open;
    h.press(common_gui_rune::notices::DONE_KEY);

    assert!(open);
    assert!(h.state().notices().details().is_none());
    assert_eq!(h.focused().as_deref(), Some(PILL_KEY));
}

#[test]
fn the_details_copy_the_whole_error() {
    let mut h = failed_long(WORKSPACE_SIZE);
    h.press("failure-details");

    h.press(common_gui_rune::notices::COPY_KEY);

    let whole = h.state().notices().details().map(|d| d.text.clone());
    assert!(whole.is_some());
    assert_eq!(h.clipboard_text(), whole);
}

#[test]
fn a_cancelled_connect_stops_the_session_that_arrives_later() {
    let mut h = Harness::new(state(), WORKSPACE_SIZE);
    h.deliver(Input::ConnectPressed);
    let prepared = h.take_calls();
    h.press(DISCONNECT_KEY);
    let idle = pill(&h);
    let (session, mut commands) =
        common_gui_capture::bridge::test_support::detached_session(0, h.tokio.handle());

    h.deliver(Input::SessionReady {
        attempt: 0,
        result: Ok(session),
    });

    assert_eq!(prepared.len(), 1);
    assert_eq!(idle, "Not connected");
    assert!(matches!(commands.try_recv(), Ok(SessionCommand::Stop)));
    assert!(matches!(
        h.state().connection,
        ConnectionState::Disconnected
    ));
}

#[test]
fn a_reopened_window_says_what_still_runs_and_force_quit_ends_the_app() {
    let mut h = still_finishing(WORKSPACE_SIZE);
    let reopened = h
        .take_calls()
        .iter()
        .any(|call| matches!(call, ServiceCall::ReopenWindow));
    let shown = h.has_text("Still finishing") && h.has_key("still-finishing");

    h.press("force-quit");

    assert!(reopened && shown);
    let calls = h.take_calls();
    assert!(matches!(calls.as_slice(), [ServiceCall::Quit]), "{calls:?}");
}

#[rstest]
#[case::connecting(connecting, "connecting")]
#[case::retrying(retrying, "retrying")]
#[case::waiting(connected, "waiting")]
#[case::failed(failed, "failed")]
fn each_connection_state_has_its_empty_state(
    #[case] build: fn((f32, f32)) -> Harness,
    #[case] key: &str,
) {
    let h = build(WORKSPACE_SIZE);

    assert!(h.has_key(key), "no {key}");
    assert!(h.has_key("read-rules"));
}
