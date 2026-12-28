//! What the Read section says of a message and of a session: each value in its own place.

use super::builders::{at, delivery_with, message, publish, received, stats_of};
use super::read_tests::{children_of, row_cells, text_in};
use super::scenes::reading;
use super::{Harness, shared};
use crate::state::Input;
use chrono::TimeDelta;
use common_capture::stats::StatsSnapshot;
use common_gui_rune::tokens::WORKSPACE_SIZE;
use mqtt_core::connection::Qos;
use mqtt_core::link::IncomingPublish;
use mqtt_core::session::SessionEvent;
use rune::ElementInfo;
use std::time::Duration;

/// A retained QoS 2 message whose topic holds a character that reverses text and a line break.
fn hostile(sequence: i64) -> SessionEvent {
    received(
        IncomingPublish {
            qos: Qos::ExactlyOnce,
            retain: true,
            ..publish("a\u{202e}b\nc", b"open")
        },
        sequence,
    )
}

/// The value under `label` in the open inspector.
fn detail(h: &Harness, label: &str) -> Option<String> {
    let inside = format!("{}/", shared::element(&h.rt, "read-inspector-scroll").path);
    let texts: Vec<String> =
        h.rt.elements()
            .into_iter()
            .filter(|element| element.path.starts_with(&inside))
            .filter_map(|element| element.text)
            .collect();
    let at = texts.iter().position(|text| text == label)?;
    texts.get(at + 1).cloned()
}

fn holds_an_icon(h: &Harness, cell: &ElementInfo) -> bool {
    let inside = children_of(&h.rt, &cell.path);
    inside
        .iter()
        .any(|holder| !children_of(&h.rt, &holder.path).is_empty())
}

#[test]
fn each_cell_of_a_row_shows_its_own_value() {
    let (h, _) = reading(WORKSPACE_SIZE, vec![message("home/hall", 1), hostile(2)]);

    let (_, plain) = row_cells(&h, "s1");
    let (_, cells) = row_cells(&h, "s2");

    let shown = [0, 1, 2, 4, 5].map(|at| text_in(&h, &cells[at]).text.unwrap());
    assert_eq!(shown, ["10:00:00.000", "a b c", "2", "4 bytes", "open"]);
    assert!(holds_an_icon(&h, &cells[3]) && !holds_an_icon(&h, &plain[3]));
}

#[test]
fn the_name_of_a_row_says_its_topic_on_one_line_its_qos_and_that_it_is_retained() {
    let (h, _) = reading(WORKSPACE_SIZE, vec![hostile(2)]);

    let name = h.name_of("s2");

    assert_eq!(
        name.as_deref(),
        Some("Topic a b c, sequence 2, received 10:00:00.000, QoS 2, retained")
    );
}

#[test]
fn the_inspector_says_the_topic_on_one_line_and_the_qos() {
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![hostile(2)]);

    h.press("s2");

    let shown = ["Topic", "Sequence", "QoS", "Retained", "Redelivered"]
        .map(|label| detail(&h, label).unwrap_or_default());
    assert_eq!(shown, ["a b c", "2", "2", "Yes", "No"]);
}

#[test]
fn the_inspector_shows_the_whole_of_a_topic_that_the_list_cuts() {
    let topic = format!("site/{}/end", "hall".repeat(300));
    let (mut h, _) = reading(WORKSPACE_SIZE, vec![message(&topic, 1)]);
    let listed = text_in(&h, &row_cells(&h, "s1").1[1]).text.unwrap();

    h.press("s1");

    assert!(listed.contains('…') && listed.chars().count() < topic.len());
    assert_eq!(detail(&h, "Topic"), Some(topic));
}

#[test]
fn every_tile_shows_its_own_number() {
    let (mut h, id) = reading(WORKSPACE_SIZE, Vec::new());
    let stats = StatsSnapshot {
        stored: 8_765,
        duplicated: 432,
        filtered_out: 543,
        unkeyable: 32,
        ui_dropped: 21,
        current_rate: 12.0,
        average_rate: 31.0,
        peak_rate: 48.0,
        last_message_at: Some(at() - TimeDelta::seconds(7)),
        elapsed: Duration::from_secs(83),
        ..stats_of([
            ("home/kitchen".to_owned(), 9_000),
            ("home/hall".to_owned(), 800),
            ("home/attic".to_owned(), 76),
        ])
    };

    h.deliver(delivery_with(id, Vec::new(), Some(stats)));
    h.deliver(Input::Tick(at()));

    let names = [
        "stat-received",
        "stat-rate",
        "stat-stored",
        "stat-filtered",
        "stat-peak",
        "stat-last",
        "stat-elapsed",
        "stat-topics",
        "stat-ui-dropped",
    ]
    .map(|key| h.name_of(key).unwrap_or_default());
    assert_eq!(
        names,
        [
            "Received 9,876",
            "Rate 12/s",
            "Stored 8,765",
            "Filtered out 543",
            "Peak rate 48/s",
            "Last message 7s ago",
            "Elapsed 1m 23s",
            "Topics 3",
            "UI dropped 21",
        ]
    );
}
