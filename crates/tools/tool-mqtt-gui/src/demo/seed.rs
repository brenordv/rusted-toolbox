//! Seeded Read states: a connected session with messages in the list, reached through real inputs
//! so the screen shows a state the app can be in. No session runs behind them. And a filled
//! archive for the Export section, whose searches and exports are real.

use super::broker::{reading, status};
use crate::read::ReadInput;
use crate::state::{AppState, Effect, EngineSession, Input, UiDelivery};
use crate::tasks::{MqttArchive, StoreSlot};
use anyhow::Context;
use chrono::{DateTime, TimeDelta, Utc};
use common_capture::filters::CaptureFilters;
use common_capture::stats::StatsSnapshot;
use common_capture_store::export::{DiskWriteConfig, DiskWriteMode};
use common_gui_capture::list::ROW_CAP;
use mqtt_core::connection::{Qos, TopicFilter};
use mqtt_core::link::IncomingPublish;
use mqtt_core::models::ReceivedMessage;
use mqtt_core::session::{MessageSink, SessionEvent, ViewPermit};
use mqtt_core::storage::archive::ArchiveSink;
use std::path::Path;
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::task::JoinSet;
use tracing::debug;

/// The readings of `seeded-read`: the last messages push the oldest of them off the list.
const SEEDED_READINGS: u32 = ROW_CAP as u32;
/// How long the topic of `seeded-read`'s selected message is, in characters.
const LONG_TOPIC_CHARS: usize = 300;
/// The topics of `seeded-topics`.
const MANY_TOPICS: u32 = 600;
/// The messages of `seeded-export`'s archive.
const ARCHIVED: u32 = 6_000;
const ARCHIVED_EVERY: TimeDelta = TimeDelta::seconds(20);
/// Stores in flight at a time, so the archive's writer commits them in groups.
const SEED_BATCH: usize = 256;
/// The rooms of the archive's topics, each with every one of [`ROOM_VALUES`].
const ROOMS: [&str; 10] = [
    "attic", "bathroom", "cellar", "garage", "garden", "hall", "kitchen", "nursery", "office",
    "workshop",
];
/// What a room measures, and the name of the value.
const ROOM_VALUES: [(&str, &str); 4] = [
    ("temperature", "celsius"),
    ("humidity", "percent"),
    ("light", "lux"),
    ("power", "watts"),
];
/// How long the seeded session has run.
const SEEDED_ELAPSED: Duration = Duration::from_secs(120);

/// Connects `state` over a full list whose last messages are a retained one, one with a payload
/// that is not valid UTF-8, and one with a topic of [`LONG_TOPIC_CHARS`] characters, which the
/// inspector shows.
pub fn read(state: &mut AppState, rt: &Handle) {
    let binary = IncomingPublish {
        topic: "home/garage/door".to_owned(),
        payload: b"\xff\xfeopen".to_vec(),
        ..reading(0)
    };
    let long = IncomingPublish {
        topic: long_topic(),
        ..reading(1)
    };
    let messages: Vec<_> = (0..SEEDED_READINGS)
        .map(reading)
        .chain([status(), binary, long])
        .collect();
    connect_and_fill(state, rt, "home/#", None, messages);
    let last = state.read.list.rows().displayed().iter().next_back();
    if let Some(key) = last.map(|row| row.key_str.clone()) {
        state.apply(Input::Read(ReadInput::Select(key)));
    }
}

/// Connects `state` over one message of each of [`MANY_TOPICS`] topics, with a second topic
/// filter the broker refused.
pub fn topics(state: &mut AppState, rt: &Handle) {
    let messages = (0..MANY_TOPICS)
        .map(|number| IncomingPublish {
            topic: format!("factory/line-{}/machine-{number}/state", number % 12),
            ..reading(number)
        })
        .collect();
    connect_and_fill(state, rt, "factory/#", Some("office/#"), messages);
}

/// Stores [`ARCHIVED`] messages into the demo's archive under `root`, a batch of them in flight at
/// a time. They came [`ARCHIVED_EVERY`] apart, the last one just now.
///
/// # Errors
/// Fails when the archive cannot be opened or written.
pub async fn seed_archive(slot: &StoreSlot, root: &Path) -> anyhow::Result<()> {
    let paths = super::data_paths(root);
    let MqttArchive(archive) = slot.acquire(&paths).await?;
    let no_files = DiskWriteConfig {
        mode: DiskWriteMode::Off,
        inbound_dir: paths.inbound_dir(""),
        content_only: false,
    };
    let sink = ArchiveSink::new(archive, no_files, CaptureFilters::default());
    let now = Utc::now();
    let mut numbers = 0..ARCHIVED;
    while !numbers.is_empty() {
        let mut writes = JoinSet::new();
        for number in numbers.by_ref().take(SEED_BATCH) {
            let sink = sink.clone();
            let at = now - ARCHIVED_EVERY * (ARCHIVED - 1 - number) as i32;
            let message = ReceivedMessage::from_publish(archived(number), at);
            writes.spawn(async move { sink.store(message).await });
        }
        while let Some(written) = writes.join_next().await {
            written.context("Storing a demo message stopped unexpectedly")??;
        }
    }
    debug!(messages = ARCHIVED, "filled the demo archive");
    Ok(())
}

/// Archived message `number`: the rooms take turns, and each sends its values one after another.
fn archived(number: u32) -> IncomingPublish {
    let room = ROOMS[number as usize % ROOMS.len()];
    let (value, unit) = ROOM_VALUES[number as usize / ROOMS.len() % ROOM_VALUES.len()];
    let amount = 20.0 + f64::from(number % 97) / 10.0;
    IncomingPublish {
        topic: format!("home/{room}/{value}"),
        payload: format!("{{\"{unit}\":{amount:.1}}}").into_bytes(),
        ..reading(number)
    }
}

/// A topic of [`LONG_TOPIC_CHARS`] characters.
fn long_topic() -> String {
    "home/"
        .chars()
        .chain("cellar/shelf/box/".chars().cycle())
        .take(LONG_TOPIC_CHARS)
        .collect()
}

/// Connects `state` to an idle session that subscribed to `granted`, with `refused` refused, and
/// delivers `messages` and their statistics, then flushes the list and ticks once.
fn connect_and_fill(
    state: &mut AppState,
    rt: &Handle,
    granted: &str,
    refused: Option<&str>,
    messages: Vec<IncomingPublish>,
) {
    let now = Utc::now();
    let stats = stats(now, &messages);
    let answer = SessionEvent::Subscribed {
        granted: filter(granted)
            .map(|granted| (granted, Qos::AtMostOnce))
            .into_iter()
            .collect(),
        refused: refused.and_then(filter).into_iter().collect(),
    };
    let received =
        messages
            .into_iter()
            .enumerate()
            .map(|(number, publish)| SessionEvent::Message {
                message: Box::new(
                    ReceivedMessage::from_publish(publish, now).with_sequence(number as i64 + 1),
                ),
                permit: ViewPermit::none(),
            });
    let accepted = SessionEvent::Connected {
        reconnect: false,
        attempts: 0,
    };
    let events = [accepted, answer].into_iter().chain(received).collect();
    for effect in state.apply(Input::ConnectPressed).effects {
        if let Effect::PrepareSession { attempt, .. } = effect {
            state.apply(Input::SessionReady {
                attempt,
                result: Ok(EngineSession::idle(attempt, rt)),
            });
            state.apply(Input::Delivery(UiDelivery {
                session: attempt,
                at: now,
                events,
                stats: Some(stats),
            }));
            state.apply(Input::Read(ReadInput::ListFlush));
            state.apply(Input::Tick(now));
            return;
        }
    }
    debug!("the seeded connect did not start");
}

/// The topic filter `text`; `None`, logged, for one that is not valid.
fn filter(text: &str) -> Option<TopicFilter> {
    TopicFilter::parse(text)
        .inspect_err(|error| debug!(error = ?format!("{error:#}"), "a seeded filter is not valid"))
        .ok()
}

/// The statistics of a session that received `messages` in [`SEEDED_ELAPSED`].
fn stats(now: DateTime<Utc>, messages: &[IncomingPublish]) -> StatsSnapshot {
    let received = messages.len() as u64;
    let mut stats = StatsSnapshot {
        received,
        stored: received,
        current_rate: 41.0,
        average_rate: received as f64 / SEEDED_ELAPSED.as_secs_f64(),
        peak_rate: 96.0,
        last_message_at: Some(now),
        started_at: now - TimeDelta::seconds(SEEDED_ELAPSED.as_secs() as i64),
        elapsed: SEEDED_ELAPSED,
        ..StatsSnapshot::default()
    };
    for message in messages {
        let source = stats.per_source.entry(message.topic.clone()).or_default();
        source.received += 1;
        source.last_received_at = Some(now);
    }
    stats
}

#[cfg(test)]
mod tests;
