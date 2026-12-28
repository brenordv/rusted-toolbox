//! The Publish section as a screen reader hears it and as the smallest window holds it.

use super::builders::{compose, home_open, publish_at, publish_ended, publish_progress, state};
use super::publish_tests::{bad_count, bad_interval, detail, publish_section, stalled};
use super::scenes::{composed, pick_pacing, wheel_to_the_end};
use super::{Harness, lists, shared};
use crate::publish::status::NO_CONFIRMATION;
use crate::state::{Input, Section};
use crate::views::publish::sidebar::{COUNT_KEY, INTERVAL_KEY, RETAIN_KEY, SCROLL_KEY};
use crate::views::publish::{
    CANCEL_KEY, DETAIL_KEY, DETAILS_KEY, PHASE_KEY, PUBLISH_KEY, TOPIC_KEY,
};
use chrono::TimeDelta;
use common_gui_rune::tokens::{WORKSPACE_MIN, WORKSPACE_SIZE};
use mqtt_core::publisher::PublishEnd;
use rune::Key;
use serde_json::Value;

/// The announced words of the phase, whose node must be a polite live region.
fn announced(h: &Harness) -> String {
    let tree = h.a11y();
    let node = shared::a11y_node(&tree, PHASE_KEY).unwrap();
    assert_eq!(node["role"], "status");
    assert!(lists(node, "states", "live-polite"), "{node}");
    node["name"].as_str().unwrap().to_owned()
}

/// Whether the node keyed `key` or one inside it is a live region.
fn is_live(h: &Harness, key: &str) -> bool {
    let tree = h.a11y();
    let node = shared::a11y_node(&tree, key).unwrap().clone();
    shared::a11y_nodes(&node)
        .into_iter()
        .any(|node: &Value| lists(node, "states", "live-polite"))
}

#[test]
fn the_phase_is_announced_when_it_changes_and_not_with_the_numbers() {
    let mut h = composed(WORKSPACE_SIZE);
    let mut said = vec![announced(&h)];
    let mut details = vec![detail(&h)];
    h.type_into(COUNT_KEY, "12");
    said.push(announced(&h));
    details.push(detail(&h));
    h.type_into(TOPIC_KEY, "home/attic");
    said.push(announced(&h));
    details.push(detail(&h));
    let ready_is_live = is_live(&h, DETAIL_KEY);
    h.mod_enter();
    let run = h.publish_asked().run;
    h.deliver(publish_at(run, publish_progress(1, 0)));
    said.push(announced(&h));
    for sent in 2..=3 {
        h.deliver(publish_at(run, publish_progress(sent, 0)));
        h.deliver(Input::Tick(
            super::builders::at() + TimeDelta::seconds(i64::try_from(sent).unwrap()),
        ));
        said.push(announced(&h));
        details.push(detail(&h));
    }

    assert_eq!(said[..3], ["Ready to publish"; 3]);
    assert_eq!(said[3..], ["Publishing"; 3]);
    details.dedup();
    assert_eq!(details.len(), 5, "{details:?}");
    assert!(!ready_is_live && !is_live(&h, DETAIL_KEY));
}

#[test]
fn a_stall_is_announced_once_with_its_warning_beside_the_counts() {
    let mut h = composed(WORKSPACE_MIN);
    h.mod_enter();
    let run = h.publish_asked().run;
    h.deliver(publish_at(run, publish_progress(1, 0)));
    let row = shared::rect(&h.rt, "publish-action-row");
    let mut said = Vec::new();

    for confirmed in [0, 0] {
        h.deliver(publish_at(run, stalled(1, confirmed)));
        said.push(announced(&h));
    }
    let shown = detail(&h);
    let stalled_row = shared::rect(&h.rt, "publish-action-row");
    h.deliver(publish_at(run, publish_progress(1, 1)));

    assert_eq!(said, ["Waiting for the broker"; 2]);
    assert_eq!(
        shown,
        ["Published 1 of 1 · 0 confirmed · 0s", NO_CONFIRMATION]
    );
    assert_eq!(announced(&h), "Publishing");
    assert!(!h.has_text(NO_CONFIRMATION));
    assert!(stalled_row[1] + stalled_row[3] <= WORKSPACE_MIN.1 + 0.5);
    assert!(
        (stalled_row[3] - row[3]).abs() <= 8.0,
        "{row:?} {stalled_row:?}"
    );
}

#[test]
fn every_field_carries_its_label() {
    let mut h = composed(WORKSPACE_SIZE);
    pick_pacing(&mut h, "Paced");
    let tree = h.a11y();

    let counts = [
        ("text-input", "Topic"),
        ("text-input", "Count"),
        ("text-input", "Interval (ms)"),
        ("multiline-text-input", "Message body"),
        ("switch", "Retain"),
        ("switch", "Template"),
    ]
    .map(|(role, name)| {
        let named = shared::a11y_nodes(&tree)
            .into_iter()
            .filter(|node| node["role"] == role && node["name"] == name)
            .count();
        (name, named)
    });

    assert!(counts.iter().all(|(_, named)| *named == 1), "{counts:?}");
    let qos = shared::a11y_nodes(&tree)
        .into_iter()
        .filter(|node| node["name"] == "QoS")
        .count();
    assert_eq!(qos, 1);
}

#[test]
fn the_tallest_sidebar_scrolls_inside_and_the_action_row_stays_at_the_smallest_window() {
    let mut s = home_open();
    compose(&mut s, "", "");
    s.publish.composer.retain = false;
    bad_interval(&mut s);
    bad_count(&mut s);
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.start_session();
    h.section_chord(Section::Publish);
    h.press(PUBLISH_KEY);
    h.press(RETAIN_KEY);
    let row = shared::rect(&h.rt, "publish-action-row");
    h.rt.wheel(100.0, 400.0, 4_000.0);
    shared::settle(&mut h.rt);
    let fits =
        shared::bottom(&h.rt, "publish-interval-group") <= shared::bottom(&h.rt, SCROLL_KEY) + 0.5;

    wheel_to_the_end(&mut h, SCROLL_KEY);

    let session = "Publishing goes to the broker you're reading. Disconnect to change it.";
    let retain = "A retained message replaces the topic's last one";
    assert!(h.has_text(session) && h.has_text(retain));
    assert!(!fits, "the tallest form fits and proves nothing");
    let viewport = shared::rect(&h.rt, SCROLL_KEY);
    let last = shared::bottom(&h.rt, "publish-interval-group");
    assert!(last <= viewport[1] + viewport[3] + 0.5);
    assert!(viewport[1] + viewport[3] <= WORKSPACE_MIN.1 + 0.5);
    for rect in [row, shared::rect(&h.rt, "publish-action-row")] {
        assert!(rect[1] + rect[3] <= WORKSPACE_MIN.1 + 0.5, "{rect:?}");
    }
    let past = shared::past_the_window(&h.rt, WORKSPACE_MIN);
    assert!(past.is_empty(), "{past:#?}");
}

#[test]
fn a_field_that_tab_reaches_shows_with_its_issue() {
    let mut s = home_open();
    compose(&mut s, "home/office", "21.4");
    bad_interval(&mut s);
    bad_count(&mut s);
    s.publish.composer.retain = true;
    let mut h = Harness::new(s, WORKSPACE_MIN);
    h.start_session();
    h.section_chord(Section::Publish);
    h.press(PUBLISH_KEY);

    for _ in 0..30 {
        h.key(Key::Tab);
        if shared::focus_is_inside(&h.rt, INTERVAL_KEY) {
            break;
        }
    }

    assert!(shared::focus_is_inside(&h.rt, INTERVAL_KEY));
    let block = shared::element(&h.rt, "publish-interval-group");
    assert!(block.visible[3] + 0.5 >= block.rect[3], "{block:?}");
}

/// Where the texts keyed `text` end and where the button keyed `button` starts.
fn beside(h: &Harness, text: &str, button: &str) -> (f32, f32) {
    let within = format!("/{text}/");
    let end =
        h.rt.elements()
            .iter()
            .filter(|element| element.text.is_some() && element.path.contains(&within))
            .map(|element| element.rect[0] + element.rect[2])
            .fold(0.0, f32::max);
    assert!(end > 0.0, "no text under {text}");
    (end, shared::rect(&h.rt, button)[0])
}

#[test]
fn the_longest_texts_of_the_action_row_leave_its_buttons_in_the_window() {
    let topic = "WWWWWWWW/".repeat(500);
    let mut s = state();
    compose(&mut s, &topic, "21.4");
    s.publish.composer.common.count.replace_text("1000000");
    s.publish.composer.retain = true;
    let mut h = publish_section(s, WORKSPACE_MIN);
    let mut buttons = vec![shared::rect(&h.rt, PUBLISH_KEY)];
    let mut texts = vec![beside(&h, DETAIL_KEY, PUBLISH_KEY)];
    h.mod_enter();
    let run = h.publish_asked().run;
    buttons.push(shared::rect(&h.rt, CANCEL_KEY));
    texts.push(beside(&h, DETAIL_KEY, CANCEL_KEY));
    h.deliver(publish_at(run, stalled(1_000_000, 999_999)));
    buttons.extend([CANCEL_KEY, PUBLISH_KEY].map(|key| shared::rect(&h.rt, key)));
    texts.push(beside(&h, DETAIL_KEY, CANCEL_KEY));
    h.deliver(publish_ended(run, 1_000_000, PublishEnd::Completed));
    buttons.push(shared::rect(&h.rt, PUBLISH_KEY));
    texts.push(beside(&h, PHASE_KEY, PUBLISH_KEY));

    let content = shared::rect(&h.rt, "publish-content");
    for [x, y, width, height] in buttons {
        assert!(x >= content[0] && x + width <= WORKSPACE_MIN.0 + 0.5);
        assert!(y + height <= WORKSPACE_MIN.1 + 0.5);
    }
    for (end, button) in texts {
        assert!(end <= button + 0.5, "{end} {button}");
    }
}

#[test]
fn a_long_failure_wraps_beside_its_buttons_at_the_smallest_window() {
    let mut h = composed(WORKSPACE_MIN);
    let idle_row = shared::rect(&h.rt, "publish-action-row");
    h.mod_enter();
    let run = h.publish_asked().run;
    let error = "The connection dropped: the broker closed it; ".repeat(40);

    h.deliver(publish_ended(run, 1, PublishEnd::Failed(error)));

    let phrase = shared::rect(&h.rt, PHASE_KEY);
    let details = shared::rect(&h.rt, DETAILS_KEY);
    let row = shared::rect(&h.rt, "publish-action-row");
    assert!(
        phrase[0] + phrase[2] <= details[0] + 0.5,
        "{phrase:?} {details:?}"
    );
    assert!(phrase[1] >= row[1] && phrase[1] + phrase[3] <= row[1] + row[3] + 0.5);
    assert_eq!(row, idle_row);
}
