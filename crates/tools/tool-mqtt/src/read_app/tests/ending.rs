//! The end of a read, over an archive in a temp folder: the at-end message files, the archive
//! close, the summary, and the exit.

use super::*;
use common_capture_store::paths::DataPaths;
use mqtt_core::config::MqttConfig;
use rstest::rstest;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// An open archive in a temp data folder that holds two messages.
struct Ending {
    _root: TempDir,
    paths: DataPaths,
    sink: ArchiveSink,
    disk_mode: DiskWriteMode,
}

impl Ending {
    async fn new(disk_mode: DiskWriteMode) -> Self {
        let root = tempfile::tempdir().unwrap();
        let paths = DataPaths::new(root.path().join(".mqtt-data"));
        let mut config = MqttConfig::defaults();
        config.storage.disk_write.mode = disk_mode;
        let sink = ArchiveSink::new(
            open_archive(&paths).unwrap(),
            config.disk_write_config(&paths),
            CaptureFilters::default(),
        );
        for body in ["one", "two"] {
            let publish = IncomingPublish {
                topic: "a/b".to_owned(),
                qos: Qos::AtMostOnce,
                retain: false,
                dup: false,
                payload: body.as_bytes().to_vec(),
            };
            sink.store(ReceivedMessage::from_publish(publish, Utc::now()))
                .await
                .unwrap();
        }
        Self {
            _root: root,
            paths,
            sink,
            disk_mode,
        }
    }

    fn message_files(&self) -> Vec<PathBuf> {
        files_under(&self.paths.base().join("inbound"))
    }

    /// Ends the read with `ended` and `at_end`; returns the exit and what stderr got.
    async fn end(
        self,
        ended: LoopEnd,
        at_end: anyhow::Result<Option<ExportOutcome>>,
    ) -> (anyhow::Result<Exit>, String, DataPaths) {
        let mut renderer = renderer(Vec::new());
        let shown = Shown {
            address: ADDRESS,
            printed: Printed { shown: 2, lossy: 0 },
            disk_mode: self.disk_mode,
        };
        let exit = end_read(ended, at_end, self.sink, &shown, &mut renderer).await;
        let (_, stderr) = renderer.into_parts();
        (exit, text(stderr), self.paths)
    }
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            files.push(path);
        }
    }
    files
}

fn stopped() -> LoopEnd {
    LoopEnd {
        session: Ok(summary(SessionEnd::Stopped, 1)),
        cause: Some(StopCause::Interrupted),
    }
}

/// The archive can be opened only when nothing else holds it.
fn archive_is_closed(paths: &DataPaths) -> bool {
    open_archive(paths).is_ok()
}

#[tokio::test]
async fn at_end_mode_clears_the_ctrl_c_that_ended_the_read_and_writes_the_files() {
    let ending = Ending::new(DiskWriteMode::AtEnd).await;
    let shutdown = AtomicBool::new(true);

    let outcome = write_message_files(&ending.sink, ending.disk_mode, &shutdown)
        .await
        .unwrap()
        .expect("the writes were not interrupted");

    assert_eq!((outcome.exported, outcome.failed), (2, 0));
    assert!(!shutdown.load(Ordering::Relaxed));
    assert_eq!(ending.message_files().len(), 2);
}

#[rstest]
#[case::off(DiskWriteMode::Off, 0)]
#[case::immediate(DiskWriteMode::Immediate, 2)]
#[tokio::test]
async fn the_other_modes_have_nothing_to_write_at_the_end_and_keep_the_flag(
    #[case] disk_mode: DiskWriteMode,
    #[case] files_before: usize,
) {
    let ending = Ending::new(disk_mode).await;
    let shutdown = AtomicBool::new(true);
    assert_eq!(ending.message_files().len(), files_before);

    let outcome = write_message_files(&ending.sink, disk_mode, &shutdown)
        .await
        .unwrap();

    assert!(outcome.is_some());
    assert!(shutdown.load(Ordering::Relaxed));
    assert_eq!(ending.message_files().len(), files_before);
}

#[tokio::test]
async fn a_read_with_at_end_files_closes_the_archive_and_counts_the_files_in_the_summary() {
    let ending = Ending::new(DiskWriteMode::AtEnd).await;
    let at_end = write_message_files(&ending.sink, ending.disk_mode, &AtomicBool::new(false)).await;

    let (exit, stderr, paths) = ending.end(stopped(), at_end).await;

    assert_eq!(exit.unwrap(), Exit::Success);
    assert!(stderr.contains("Read ended: stopped"), "{stderr}");
    assert!(
        stderr.contains("Message files written at the end: 2, failed: 0"),
        "{stderr}"
    );
    assert!(!stderr.contains("Interrupted while"), "{stderr}");
    assert!(archive_is_closed(&paths));
}

#[rstest]
#[case::off(DiskWriteMode::Off)]
#[case::immediate(DiskWriteMode::Immediate)]
#[tokio::test]
async fn a_read_in_another_mode_has_no_files_line_in_its_summary(#[case] disk_mode: DiskWriteMode) {
    let ending = Ending::new(disk_mode).await;
    let at_end = write_message_files(&ending.sink, disk_mode, &AtomicBool::new(false)).await;

    let (exit, stderr, paths) = ending.end(stopped(), at_end).await;

    assert_eq!(exit.unwrap(), Exit::Success);
    assert!(stderr.contains("Read ended: stopped"), "{stderr}");
    assert!(!stderr.contains("Message files written"), "{stderr}");
    assert!(archive_is_closed(&paths));
}

#[tokio::test]
async fn interrupted_at_end_writes_print_a_notice_and_the_summary_and_exit_as_interrupted() {
    let ending = Ending::new(DiskWriteMode::AtEnd).await;

    let (exit, stderr, _paths) = ending.end(stopped(), Ok(None)).await;

    assert_eq!(exit.unwrap(), Exit::Interrupted);
    assert!(
        stderr.contains(
            "Interrupted while the message files were written; every message is in the \
             archive, and mqtt export can write them."
        ),
        "{stderr}"
    );
    assert!(stderr.contains("Read ended: stopped"), "{stderr}");
    assert!(!stderr.contains("Message files written"), "{stderr}");
}

#[tokio::test]
async fn at_end_writes_that_failed_still_close_the_archive_and_print_the_summary() {
    let ending = Ending::new(DiskWriteMode::AtEnd).await;

    let (exit, stderr, paths) = ending
        .end(stopped(), Err(anyhow!("the disk is full")))
        .await;

    let error = format!("{:#}", exit.unwrap_err());
    assert_eq!(
        error,
        "Failed to write the at-end message files: the disk is full"
    );
    assert!(stderr.contains("Read ended: stopped"), "{stderr}");
    assert!(!stderr.contains("Message files written"), "{stderr}");
    assert!(archive_is_closed(&paths));
}

#[tokio::test]
async fn a_session_that_could_not_run_prints_no_summary_and_still_closes_the_archive() {
    let ending = Ending::new(DiskWriteMode::Off).await;
    let ended = LoopEnd {
        session: Err(anyhow!("the session could not start")),
        cause: None,
    };
    let at_end = write_message_files(&ending.sink, ending.disk_mode, &AtomicBool::new(false)).await;

    let (exit, stderr, paths) = ending.end(ended, at_end).await;

    assert_eq!(
        format!("{:#}", exit.unwrap_err()),
        "the session could not start"
    );
    assert_eq!(stderr, "");
    assert!(archive_is_closed(&paths));
}
