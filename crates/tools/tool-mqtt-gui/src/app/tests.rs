use super::*;
use crate::state::ConnectionState;
use crate::test_harness::builders::{connect, home_open, record, state};
use crate::test_harness::services::ServiceCall;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[test]
fn an_effect_with_no_services_shows_a_toast_instead_of_getting_lost() {
    let mut s = home_open();

    dispatch(&mut s, Input::SavePressed);

    assert_eq!(
        s.notices().toasts().entries()[0].options.text,
        "Internal error: mqtt-gui could not save the profile"
    );
}

#[test]
fn a_disconnect_stops_the_session_the_state_holds() {
    let mut s = state();
    let (id, _commands) = connect(&mut s, &runtime());
    let calls = record(&mut s);

    dispatch(&mut s, Input::DisconnectPressed);

    assert!(matches!(s.connection, ConnectionState::Stopping { .. }));
    let calls = calls.take();
    assert!(
        matches!(calls.as_slice(), [ServiceCall::StopSession(stopped)] if *stopped == id),
        "{calls:?}"
    );
}

#[test]
fn a_notice_reaches_the_state_through_its_inputs() {
    let mut s = state();

    s.notice(NoticeInput::ShowDetails {
        title: "Connection failed".to_owned(),
        text: "why".to_owned(),
        toast: None,
    });
    let open = s.notices().details().is_some();
    s.notice(NoticeInput::DetailsCopied(chrono::Utc::now()));
    let copied = s
        .notices()
        .details()
        .is_some_and(|details| details.copied_until.is_some());
    s.notice(NoticeInput::CloseDetails);

    assert!(open && copied && s.notices().details().is_none());
}
