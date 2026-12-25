use super::connect::ca_file_answered;
use super::message_list::topic_line;
use super::sections::ended_sentence;
use super::*;
use crate::design::TOPIC_END;
use crate::state::{ConnectionState, FailureStage, Input};
use crate::test_harness::builders::{broker_lost, connect, delivery, prepare, state};
use rstest::rstest;
use std::path::PathBuf;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

#[rstest]
#[case::plain("connection refused", "connection refused.")]
#[case::sentence("Connection refused.", "Connection refused.")]
#[case::cut("connection ref…", "connection ref…")]
#[case::question("Is it up?", "Is it up?")]
fn a_sentence_gets_an_end_only_when_it_has_none(#[case] text: &str, #[case] expected: &str) {
    assert_eq!(ended_sentence(text), expected);
}

#[rstest]
#[case::none(0, "0 topic filters")]
#[case::one(1, "1 topic filter")]
#[case::many(2, "2 topic filters")]
fn topic_filters_are_counted_in_words(#[case] count: usize, #[case] expected: &str) {
    assert_eq!(sections::topic_filters(count), expected);
}

#[test]
fn a_topic_of_two_ends_is_whole_and_a_longer_one_keeps_only_its_ends() {
    let two_ends = format!("a{}b", "é".repeat(2 * TOPIC_END - 2));
    let longer = format!("a{}\nb", "é".repeat(2 * TOPIC_END - 2));

    let shown = topic_line(&longer);

    assert_eq!(topic_line(&two_ends), two_ends);
    assert_eq!(shown.chars().count(), 2 * TOPIC_END + 1);
    assert_eq!(shown.chars().nth(TOPIC_END), Some('…'));
    assert!(shown.starts_with("aé") && shown.ends_with("é b"));
}

// The CA file picker's three answers.

#[test]
fn a_picked_ca_file_lands_in_the_form() {
    let mut s = state();

    ca_file_answered(&mut s, Ok::<_, String>(Some(PathBuf::from("ca.crt"))));

    assert_eq!(s.form.ca_file.as_deref(), Some("ca.crt"));
}

#[test]
fn a_cancelled_picker_keeps_the_ca_file() {
    let mut s = state();
    s.form.ca_file = Some("ca.crt".to_owned());

    ca_file_answered(&mut s, Ok::<_, String>(None));

    assert_eq!(s.form.ca_file.as_deref(), Some("ca.crt"));
    assert!(s.notices().toasts().entries().is_empty());
}

#[test]
fn a_picker_that_does_not_open_says_why() {
    let mut s = state();

    ca_file_answered(&mut s, Err("no portal".to_owned()));

    assert_eq!(s.form.ca_file, None);
    assert_eq!(
        s.notices().toasts().entries()[0].options.text,
        "Could not open the file picker: no portal"
    );
}

// The error details.

#[test]
fn the_details_open_on_the_whole_error_the_connection_shows() {
    let mut failed = state();
    let attempt = prepare(&mut failed);
    failed.apply(Input::SessionReady {
        attempt,
        result: Err("e".repeat(2_000)),
    });
    let mut retrying = state();
    let (id, _commands) = connect(&mut retrying, &runtime());
    retrying.apply(delivery(id, vec![broker_lost("refused")]));

    let opened = (
        details::open_error(&mut failed),
        details::open_error(&mut retrying),
    );

    let details = |s: &AppState| {
        let details = s.notices().details().unwrap();
        (details.title.clone(), details.text.len())
    };
    assert_eq!(opened, (true, true));
    assert_eq!(details(&failed), ("Connection failed".to_owned(), 2_000));
    assert_eq!(
        details(&retrying),
        (details::RETRYING_TITLE.to_owned(), "refused".len())
    );
}

#[test]
fn there_are_no_details_once_the_connection_moved_on() {
    let mut s = state();

    assert!(!details::open_error(&mut s));
    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert!(s.notices().details().is_none());
}

#[test]
fn a_failure_is_named_by_its_stage() {
    assert_eq!(
        details::failure_title(FailureStage::Starting),
        "Connection failed"
    );
    assert_eq!(
        details::failure_title(FailureStage::Run),
        "The session stopped"
    );
}

#[test]
fn the_popover_names_the_forms_broker_once_its_fields_are_valid() {
    let mut s = state();
    let shown = form_broker(&s);
    s.form.port.replace_text("0");

    assert_eq!(shown, "localhost:1883");
    assert_eq!(form_broker(&s), "Not set");
}
