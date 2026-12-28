use super::builders::{answered, broker_lost, broker_up, message, state, stopped};
use super::scenes::{
    connected, connecting, failed, failed_long, failed_with, retrying, retrying_long, session,
    session_stopped, still_finishing,
};
use super::services::ServiceCall;
use super::{Harness, lists, shared};
use crate::state::{ConnectionState, Input};
use crate::views::{
    CONNECT_KEY, DISCONNECT_KEY, HOST_KEY, PASSWORD_KEY, PILL_KEY, REFUSED_KEY, USERNAME_KEY,
};
use common_gui_rune::tokens::WORKSPACE_SIZE;
use mqtt_core::session::{SessionCommand, SessionEnd};
use rstest::rstest;
use std::sync::Arc;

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
