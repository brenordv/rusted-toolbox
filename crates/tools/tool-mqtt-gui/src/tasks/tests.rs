use super::*;
use crate::test_harness::builders::publish;
use chrono::Utc;
use common_capture::filters::CaptureFilters;
use common_capture_store::export::{DiskWriteConfig, DiskWriteMode, ExportFormat};
use mqtt_core::models::ReceivedMessage;
use mqtt_core::session::MessageSink;
use mqtt_core::storage::archive::ArchiveSink;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

/// An mqtt archive under `root` holding the first message of `home/door`, then the first two of
/// `home/temp`.
async fn archive_of_three(root: &TempDir) -> MqttArchive {
    let archive = open_archive(&DataPaths::new(root.path().join("data"))).unwrap();
    let disk = DiskWriteConfig {
        mode: DiskWriteMode::Off,
        inbound_dir: root.path().join("inbound"),
        content_only: false,
    };
    let sink = ArchiveSink::new(archive.clone(), disk, CaptureFilters::default());
    for topic in ["home/door", "home/temp", "home/temp"] {
        let received = ReceivedMessage::from_publish(publish(topic, b"21"), Utc::now());
        sink.store(received).await.unwrap();
    }
    MqttArchive(archive)
}

fn is_temperature(message: &MqttMessage) -> bool {
    message.topic == "home/temp"
}

#[tokio::test]
async fn a_search_returns_the_messages_that_pass_the_apps_condition() {
    let root = tempfile::tempdir().unwrap();
    let archive = archive_of_three(&root).await;

    let page = archive
        .search(&SearchQuery::default(), &is_temperature)
        .unwrap();

    let found: Vec<(&str, i64)> = page
        .items
        .iter()
        .map(|message| (message.topic.as_str(), message.sequence))
        .collect();
    assert_eq!(found, [("home/temp", 2), ("home/temp", 3)]);
}

/// Options that write one text file per message under `root`.
fn into_exports(root: &TempDir) -> ExportOptions {
    ExportOptions {
        format: ExportFormat::Txt,
        include_metadata: true,
        condense_output: false,
        use_local_time: false,
        export_folder: root.path().join("exports"),
        skip_already_exported: false,
    }
}

#[tokio::test]
async fn an_export_stops_once_its_cancel_flag_is_raised() {
    let root = tempfile::tempdir().unwrap();
    let archive = archive_of_three(&root).await;
    let cancel = AtomicBool::new(false);

    let outcome = archive
        .export(
            &SearchQuery::default(),
            &|_| true,
            &into_exports(&root),
            &mut |_| cancel.store(true, Ordering::Release),
            &cancel,
        )
        .unwrap();

    assert_eq!((outcome.exported, outcome.cancelled), (1, true));
}

#[tokio::test]
async fn an_export_writes_the_messages_that_pass_the_apps_condition() {
    let root = tempfile::tempdir().unwrap();
    let archive = archive_of_three(&root).await;
    let mut last_counts = None;

    let outcome = archive
        .export(
            &SearchQuery::default(),
            &is_temperature,
            &into_exports(&root),
            &mut |counts| last_counts = Some(counts.clone()),
            &AtomicBool::new(false),
        )
        .unwrap();

    assert_eq!(outcome.exported, 2);
    assert_eq!(last_counts, Some(outcome));
}
