//! Messages that arrive faster than the sink stores them.

use super::*;
use crate::storage::archive::{ArchiveSink, open_archive};
use common_capture_store::archive::Archive;
use common_capture_store::export::{DiskWriteConfig, DiskWriteMode};
use common_capture_store::paths::DataPaths;
use common_capture_store::test_support::raw;
use common_cli::test_log::LogCapture;
use std::path::PathBuf;
use tokio::sync::Semaphore;

/// A sink that stores nothing until its gate has a permit.
#[derive(Clone)]
struct Gated<S> {
    inner: S,
    gate: Arc<Semaphore>,
}

impl<S: MessageSink> MessageSink for Gated<S> {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        let _open = self.gate.acquire().await?;
        self.inner.store(received).await
    }

    async fn store_all(
        &self,
        batch: Vec<ReceivedMessage>,
    ) -> (Vec<MqttMessage>, Option<anyhow::Error>) {
        let _open = self.gate.acquire().await.unwrap();
        self.inner.store_all(batch).await
    }
}

/// A sink that stores every message and then reports an error.
struct StoresThenFails(MemorySink);

impl MessageSink for StoresThenFails {
    async fn store(&self, received: ReceivedMessage) -> anyhow::Result<MqttMessage> {
        self.0.store(received).await
    }

    async fn store_all(
        &self,
        batch: Vec<ReceivedMessage>,
    ) -> (Vec<MqttMessage>, Option<anyhow::Error>) {
        let (stored, _) = self.0.store_all(batch).await;
        (stored, Some(anyhow::anyhow!("a message file failed")))
    }
}

/// Five messages with the topics `a/1` to `a/5`. The sink gets the first one alone; the others
/// queue up while it waits.
fn one_then_four() -> Vec<Step> {
    vec![
        connack(),
        suback(1),
        message("a/1", "one"),
        wait_ms(10),
        message("a/2", "two"),
        message("a/3", "three"),
        message("a/4", "four"),
        message("a/5", "five"),
        Step::Pending,
    ]
}

/// A session over an archive in a temporary folder, with its gate opened once the messages
/// after the first have queued up.
struct Archived {
    channels: SessionChannels,
    run: JoinHandle<anyhow::Result<SessionSummary>>,
    archive: Archive<MqttMessage>,
    _root: tempfile::TempDir,
}

async fn start_archived(steps: Vec<Step>, prepare: impl FnOnce(&Archive<MqttMessage>)) -> Archived {
    let root = tempfile::tempdir().unwrap();
    let archive = open_archive(&DataPaths::new(root.path().join("data"))).unwrap();
    prepare(&archive);
    let disk = DiskWriteConfig {
        mode: DiskWriteMode::Off,
        inbound_dir: PathBuf::from("inbound"),
        content_only: false,
    };
    let gate = Arc::new(Semaphore::new(0));
    let sink = Gated {
        inner: ArchiveSink::new(archive.clone(), disk, CaptureFilters::default()),
        gate: Arc::clone(&gate),
    };
    let setup = Setup::new(steps);
    let config = setup.config().await;
    let (channels, run) = Session::build_with(config, sink, ScriptedLink::new(setup.steps));
    let run = tokio::spawn(run);
    sleep_ms(100).await;
    gate.add_permits(1);
    Archived {
        channels,
        run,
        archive,
        _root: root,
    }
}

/// The sequence and the body of every message event until the events end.
async fn shown_messages(events: &mut mpsc::Receiver<SessionEvent>) -> Vec<(i64, String)> {
    let mut shown = Vec::new();
    while let Some(event) = events.recv().await {
        if let SessionEvent::Message { message, .. } = event {
            shown.push((message.sequence, message.body.clone()));
        }
    }
    shown
}

#[tokio::test(start_paused = true)]
async fn messages_that_queue_up_behind_a_store_go_into_one_transaction_in_their_order() {
    let logs = LogCapture::start();
    let mut session = start_archived(one_then_four(), |_| {}).await;

    let mut stored = Vec::new();
    for _ in 0..7 {
        if let SessionEvent::Message { message, .. } = session.channels.events.recv().await.unwrap()
        {
            stored.push((message.sequence, message.body.clone()));
        }
    }
    session
        .channels
        .commands
        .send(SessionCommand::Stop)
        .await
        .unwrap();
    let summary = session.run.await.unwrap().unwrap();

    let expected = ["one", "two", "three", "four", "five"].map(str::to_owned);
    assert_eq!(stored, (1..).zip(expected).collect::<Vec<_>>());
    assert_eq!(logs.at("TRACE", "Committed an archive batch").len(), 2);
    assert_eq!(summary.stats.received, 5);
    assert_eq!(summary.stats.stored, 5);
    assert_eq!(summary.end, SessionEnd::Stopped);
}

#[tokio::test(start_paused = true)]
async fn a_message_the_archive_refuses_keeps_and_shows_the_ones_before_it() {
    let mut session = start_archived(one_then_four(), |archive| {
        raw::write_raw_record(archive, ("a/3", 3), b"not a message").unwrap();
    })
    .await;

    let shown = shown_messages(&mut session.channels.events).await;
    let summary = session.run.await.unwrap().unwrap();

    assert_eq!(shown, [(1, "one".to_owned()), (2, "two".to_owned())]);
    assert_eq!(summary.stats.received, 5);
    assert_eq!(summary.stats.stored, 2);
    let SessionEnd::Failed(text) = &summary.end else {
        panic!("expected a failed end, got {:?}", summary.end);
    };
    assert!(text.contains("could not be decoded"), "{text}");
    assert_eq!(session.archive.get(("a/4", 4)).unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn messages_stored_beside_an_error_are_shown_before_the_session_fails() {
    let setup = Setup::new(vec![
        connack(),
        suback(1),
        message("a/1", "one"),
        message("a/2", "two"),
        Step::Pending,
    ]);
    let config = setup.config().await;
    let sink = StoresThenFails(MemorySink::starting_at(1));
    let (mut channels, run) = Session::build_with(config, sink, ScriptedLink::new(setup.steps));
    let run = tokio::spawn(run);

    // The ticks of a session that stays open keep the paused clock running, so without a limit
    // the wait would never end.
    let shown = tokio::time::timeout(
        Duration::from_secs(60),
        shown_messages(&mut channels.events),
    )
    .await
    .expect("the session did not end");
    let summary = run.await.unwrap().unwrap();

    assert_eq!(shown, [(1, "one".to_owned()), (2, "two".to_owned())]);
    assert_eq!(summary.stats.stored, 2);
    assert_eq!(
        summary.end,
        SessionEnd::Failed("a message file failed".to_owned())
    );
}
