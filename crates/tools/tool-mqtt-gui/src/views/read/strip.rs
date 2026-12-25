//! The statistics strip: the session's counts and rates, refreshed once a second.

use crate::app::dispatch;
use crate::read::ReadInput;
use crate::state::{AppState, Input};
use crate::views::message_list::{spoken_topic, topic_line};
use chrono::Utc;
use common_capture::stats::StatsSnapshot;
use common_gui_capture::live::ShownStats;
use common_gui_capture::views::whole_text_tooltip;
use common_gui_rune::metrics::{count, elapsed, last_message, rate};
use common_gui_rune::parts::{self, Metric};
use common_gui_rune::tokens::{FOCUS_RING_WIDTH, SPACE_LG, SPACE_MD, SPACE_SM, TYPE_MONO};
use common_utils::string_utils::format_thousands;
use rune::{El, row, text};
use rune_kit::{Kit, Placement, Popover};
use std::cmp::Reverse;

/// The per-topic popover's scroll viewport.
pub const TOPICS_SCROLL_KEY: &str = "topics-popover-scroll";

/// How many topics the popover names; one row counts the rest.
const TOP_TOPICS: usize = 20;

pub fn strip(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    let fallback;
    let (stats, at, quiet) = match &s.read.live.shown {
        Some(ShownStats { stats, at, quiet }) => (stats, *at, *quiet),
        None => {
            fallback = StatsSnapshot::default();
            (&fallback, Utc::now(), false)
        }
    };
    let tiles = vec![
        received(s, k, stats, layer),
        tile(k, "stat-rate", "Rate", rate(stats.current_rate), 1),
        tile(k, "stat-stored", "Stored", count(stats.stored), 2),
        tile(
            k,
            "stat-filtered",
            "Filtered out",
            count(stats.filtered_out),
            3,
        ),
        tile(k, "stat-peak", "Peak rate", rate(stats.peak_rate), 4),
        tile(
            k,
            "stat-last",
            "Last message",
            last_message(stats.last_message_at, at, quiet),
            5,
        ),
        tile(k, "stat-elapsed", "Elapsed", elapsed(stats.elapsed), 6),
        tile(k, "stat-topics", "Topics", topics(stats), 7),
    ];
    let mut strip = row()
        .key("stats-strip")
        .w_full()
        .flex_wrap()
        .gap(SPACE_SM)
        .px(SPACE_LG)
        .py(SPACE_MD)
        .children(tiles);
    if stats.ui_dropped > 0 {
        strip = strip.child(
            tile(
                k,
                "stat-ui-dropped",
                "UI dropped",
                Metric {
                    warning: true,
                    ..count(stats.ui_dropped)
                },
                8,
            )
            .help(
                "Messages the window missed because it fell behind, the ones the read rules hide \
                 included; every message is in the archive.",
            ),
        );
    }
    strip
}

/// A tile that assistive technology reads as its label and its value.
fn tile(k: &Kit, key: &str, label: &str, value: Metric, order: usize) -> El {
    let name = format!("{label} {}", value.text);
    parts::stat_tile(k, key, label, value, order)
        .role("group")
        .label(name)
        .grow(1.0)
}

/// How many topics sent something, with a "+" once the tracker keeps no more of them.
fn topics(stats: &StatsSnapshot) -> Metric {
    let topics = count(stats.per_source.len() as u64);
    if stats.untracked_source_events == 0 {
        return topics;
    }
    Metric {
        text: format!("{}+", topics.text),
        ..topics
    }
}

/// The Received tile; pressing it shows the per-topic counts.
fn received(s: &AppState, k: &Kit, stats: &StatsSnapshot, layer: &mut Vec<El>) -> El {
    let face = parts::stat_tile(k, "stat-received", "Received", count(stats.received), 0)
        .role("button")
        .label(format!("Received {}", format_thousands(stats.received)))
        .w_full()
        .focusable(true)
        .focus_ring(FOCUS_RING_WIDTH, 0.0, k.c.border_focus)
        .on_press(|s: &mut AppState| dispatch(s, Input::Read(ReadInput::TopicsToggled)));
    // A closed popover draws no body, so the topics are sorted only while it is open.
    let rows = if s.read.topics_open {
        topic_rows(k, stats)
    } else {
        Vec::new()
    };
    Popover::new("topics-popover")
        .trigger(face)
        .title("Received per topic")
        .padding(0.0)
        .child(parts::popover_body(k, TOPICS_SCROLL_KEY, rows))
        .open(s.read.topics_open)
        .placement(Placement::Bottom)
        .on_close(|s: &mut AppState| s.read.topics_open = false)
        .build(k, layer)
        .grow(1.0)
}

fn topic_rows(k: &Kit, stats: &StatsSnapshot) -> Vec<El> {
    if stats.received == 0 {
        return vec![parts::caption(k, "No messages yet.")];
    }
    let (top, others) = top_topics(stats);
    let mut rows: Vec<El> = top
        .into_iter()
        .enumerate()
        .map(|(order, (topic, received))| {
            topic_row(k, &format!("topic-{order}"), &topic_line(topic), received)
        })
        .collect();
    if others > 0 {
        rows.push(topic_row(k, "other-topics", "Other topics", others));
    }
    rows
}

/// One row of the popover: `topic` cut in its middle, and its count at the row's end.
fn topic_row(k: &Kit, key: &str, topic: &str, received: u64) -> El {
    let received = format_thousands(received);
    row()
        .key(key)
        .role("group")
        .label(format!("{}: {received}", spoken_topic(topic)))
        .w_full()
        .gap(SPACE_MD)
        .center_y()
        .child(
            text(topic)
                .font(TYPE_MONO)
                .color(k.c.text_base)
                .grow(1.0)
                .min_w(0.0)
                .truncate_middle()
                .help_when_truncated(whole_text_tooltip(topic)),
        )
        .child(text(received).font(TYPE_MONO).color(k.c.text_muted))
}

/// The topics with the largest counts, at most [`TOP_TOPICS`], by count and then by name, and
/// how many messages came from every other topic, tracked or not.
fn top_topics(stats: &StatsSnapshot) -> (Vec<(&str, u64)>, u64) {
    // The map is in name order and the sort is stable, so equal counts stay in name order.
    let mut top: Vec<(&str, u64)> = stats
        .per_source
        .iter()
        .map(|(topic, seen)| (topic.as_str(), seen.received))
        .collect();
    top.sort_by_key(|(_, received)| Reverse(*received));
    top.truncate(TOP_TOPICS);
    let named: u64 = top.iter().map(|(_, received)| received).sum();
    (top, stats.received.saturating_sub(named))
}

#[cfg(test)]
mod tests;
