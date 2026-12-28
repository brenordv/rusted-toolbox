use super::*;
use crate::state::{ConnectionState, Subscription};
use crate::test_harness::builders::state;
use mqtt_core::models::PayloadKind;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// How the broker answered the topic filters of a connected state.
fn answered(s: &AppState) -> Subscription {
    match &s.connection {
        ConnectionState::Connected { subscription, .. } => *subscription,
        other => panic!("not connected: {other:?}"),
    }
}

#[test]
fn seeded_read_fills_the_list_past_its_cap_and_inspects_the_long_topic() {
    let mut s = state();

    read(&mut s, runtime().handle());

    let rows = s.read.list.rows();
    let selected = s.read.inspector.selected.as_ref().unwrap();
    let not_text = rows
        .displayed()
        .iter()
        .filter(|row| row.message.payload_kind == PayloadKind::LossyUtf8)
        .count();
    assert_eq!(rows.displayed().len(), ROW_CAP);
    assert!(rows.dropped() > 0);
    assert_eq!(selected.message.topic.chars().count(), LONG_TOPIC_CHARS);
    assert_eq!(not_text, 1);
}

#[test]
fn seeded_topics_counts_every_topic_and_shows_the_refused_filter() {
    let mut s = state();

    topics(&mut s, runtime().handle());

    let shown = s.read.live.shown.as_ref().unwrap();
    assert_eq!(shown.stats.per_source.len(), MANY_TOPICS as usize);
    assert_eq!(
        answered(&s),
        Subscription::Answered {
            granted: 1,
            refused: 1
        }
    );
}

#[test]
fn a_form_that_cannot_connect_seeds_nothing() {
    let mut s = state();
    s.form.host.replace_text("");

    topics(&mut s, runtime().handle());

    assert!(matches!(s.connection, ConnectionState::Disconnected));
    assert!(s.read.list.is_empty());
}

#[test]
fn a_filter_that_is_not_valid_is_left_out() {
    assert!(filter("home/#/kitchen").is_none());
    assert!(filter("home/#").is_some());
}
