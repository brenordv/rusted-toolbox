use super::*;
use crate::read::{InspectorInput, ReadInput};
use crate::state::ConnectionState;
use crate::test_harness::builders::{
    broker_up, connect, delivery, home_open, message, record, state,
};
use crate::test_harness::services::ServiceCall;
use common_capture::filters::CaptureFilters;
use rune::TextEdit;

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
fn the_read_section_with_no_services_says_what_it_could_not_do() {
    let mut s = state();
    let (id, _commands) = connect(&mut s, &runtime());
    s.apply(delivery(
        id,
        vec![broker_up(false, 0), message("home/kitchen", 1)],
    ));
    s.apply(Input::Read(ReadInput::ListFlush));
    s.apply(Input::Read(ReadInput::Select("s1".to_owned())));
    s.apply(Input::Read(ReadInput::Inspector(
        InspectorInput::ExportPressed,
    )));
    s.read.list.search_edit = TextEdit::new("kitchen");
    let picked = InspectorInput::ExportAnswered {
        owner: id,
        key: ("home/kitchen".to_owned(), 1),
        answer: Ok(Some("one.txt".into())),
    };

    for input in [
        ReadInput::ApplyRules,
        ReadInput::SearchEdited,
        ReadInput::Inspector(picked),
    ] {
        dispatch(&mut s, Input::Read(input));
    }

    let toasts: Vec<&str> = s
        .notices()
        .toasts()
        .entries()
        .iter()
        .map(|entry| entry.options.text.as_str())
        .collect();
    assert_eq!(
        toasts,
        [
            "Internal error: mqtt-gui could not change the read rules",
            "Internal error: mqtt-gui could not filter the list",
            "Internal error: mqtt-gui could not export the message",
        ]
    );
}

#[test]
fn rules_for_a_session_that_ended_reach_no_service() {
    let mut s = state();
    let calls = record(&mut s);

    run_effects(
        &mut s,
        vec![Effect::Read(ReadEffect::UpdateFilters(
            CaptureFilters::default(),
        ))],
    );

    assert!(calls.take().is_empty());
    assert!(s.notices().toasts().entries().is_empty());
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
