use super::*;
use crate::test_fixtures::EH_WORDS;
use common_capture_store::export::ExportFormat;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn outcome(failed: u64, cancelled: bool) -> ExportOutcome {
    ExportOutcome {
        exported: 3,
        skipped: 1,
        failed,
        first_error: (failed > 0).then(|| "out/x.txt: denied".to_owned()),
        cancelled,
    }
}

#[rstest::rstest]
#[case::complete(false, Ok(RunOutcome::Completed))]
#[case::cancelled(true, Ok(RunOutcome::Interrupted))]
fn a_clean_export_maps_to_completed_or_interrupted(
    #[case] cancelled: bool,
    #[case] expected: Result<RunOutcome, ()>,
) {
    let mapped = export_outcome(Ok(outcome(0, cancelled)), Ok(())).map_err(|_| ());

    assert_eq!(mapped, expected);
}

#[test]
fn a_failed_file_fails_the_export_even_when_cancelled() {
    let error = export_outcome(Ok(outcome(2, true)), Ok(())).unwrap_err();

    assert!(error.to_string().contains("2 message file(s)"), "{error:#}");
}

#[test]
fn a_close_failure_fails_a_successful_export() {
    let error = export_outcome(Ok(outcome(0, false)), Err(anyhow!("disk gone"))).unwrap_err();

    assert!(
        format!("{error:#}").contains("Failed to close the archive: disk gone"),
        "{error:#}"
    );
}

#[test]
fn an_export_error_and_a_close_error_are_both_reported() {
    let error = export_outcome(Err(anyhow!("read failed")), Err(anyhow!("disk gone"))).unwrap_err();

    let rendered = format!("{error:#}");
    assert!(rendered.contains("read failed"), "{rendered}");
    assert!(rendered.contains("disk gone"), "{rendered}");
}

#[test]
fn a_summary_that_cannot_be_printed_does_not_panic() {
    print_block(&mut common_cli::test_writers::ClosedPipe, "Exported: 1\n");
}

#[test]
fn the_summary_is_written_whole() {
    let mut out = Vec::new();

    print_block(&mut out, "Exported: 1\n");

    assert_eq!(out, b"Exported: 1\n");
}

#[test]
fn an_export_error_alone_is_returned_as_is() {
    let error = export_outcome(Err(anyhow!("read failed")), Ok(())).unwrap_err();

    assert_eq!(error.to_string(), "read failed");
}

const TEST_TOOL: ToolNames = ToolNames {
    cli: "t",
    gui: "t-gui",
    archive_file: "archive.redb",
    secrets_file: "keys.redb",
};

/// What a [`RecordingStore`] saw, in call order.
#[derive(Debug, PartialEq)]
enum Call {
    Export {
        filters: CaptureFilters,
        format: ExportFormat,
        export_folder: PathBuf,
    },
    Close,
}

/// A store that records its calls and answers `export` with `answer`.
#[derive(Clone)]
struct RecordingStore {
    calls: Arc<Mutex<Vec<Call>>>,
    answer: Result<ExportOutcome, &'static str>,
}

impl ExportStore for RecordingStore {
    fn export(
        &self,
        query: &SearchQuery,
        options: &ExportOptions,
        _progress: &mut dyn FnMut(&ExportOutcome),
        _cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome> {
        self.calls.lock().unwrap().push(Call::Export {
            filters: query.filters.clone(),
            format: options.format,
            export_folder: options.export_folder.clone(),
        });
        self.answer.clone().map_err(|reason| anyhow!(reason))
    }

    async fn close(self) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push(Call::Close);
        Ok(())
    }
}

fn job_in(data_folder: &Path) -> ExportJob {
    let home = ConfigHome::CurrentFolder(PathBuf::from("."));
    ExportJob {
        paths: DataPaths::new(data_folder),
        home,
        export: ExportSettings {
            format: ExportFormat::Csv,
            export_folder: "out".to_owned(),
            ..ExportSettings::default()
        },
        filters: CaptureFilters::default(),
        config_source: ConfigSource::Missing,
    }
}

/// Runs an export over a data folder that holds an archive file, with a store
/// that answers `answer`. Returns the run's result and the store's calls.
async fn run_with(
    answer: Result<ExportOutcome, &'static str>,
) -> (anyhow::Result<RunOutcome>, Vec<Call>, PathBuf) {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(TEST_TOOL.archive_file), b"").unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let store = RecordingStore {
        calls: Arc::clone(&calls),
        answer,
    };

    let result = run(
        job_in(data.path()),
        |_| Ok(store),
        &TEST_TOOL,
        &EH_WORDS,
        &Arc::new(AtomicBool::new(false)),
    )
    .await;

    let calls = std::mem::take(&mut *calls.lock().unwrap());
    (result, calls, data.path().join("out"))
}

#[rstest::rstest]
#[case::complete(false, RunOutcome::Completed)]
#[case::cancelled(true, RunOutcome::Interrupted)]
#[tokio::test]
async fn export_run_drives_the_store_and_closes_it(
    #[case] cancelled: bool,
    #[case] expected: RunOutcome,
) {
    let (result, calls, export_folder) = run_with(Ok(outcome(0, cancelled))).await;

    assert_eq!(result.unwrap(), expected);
    assert_eq!(
        calls,
        [
            Call::Export {
                filters: CaptureFilters::default(),
                format: ExportFormat::Csv,
                export_folder,
            },
            Call::Close
        ]
    );
}

#[tokio::test]
async fn an_export_that_fails_still_closes_the_store() {
    let (result, calls, _) = run_with(Err("read failed")).await;

    assert_eq!(result.unwrap_err().to_string(), "read failed");
    assert!(matches!(
        calls.as_slice(),
        [Call::Export { .. }, Call::Close]
    ));
}

#[tokio::test]
async fn a_data_folder_without_an_archive_is_refused_naming_the_read_command() {
    let data = tempfile::tempdir().unwrap();

    let error = run(
        job_in(data.path()),
        |_| -> anyhow::Result<RecordingStore> { anyhow::bail!("the archive was opened") },
        &TEST_TOOL,
        &EH_WORDS,
        &Arc::new(AtomicBool::new(false)),
    )
    .await
    .unwrap_err();

    assert_eq!(
        error.to_string(),
        format!(
            "No archive in '{}'; run `eh read` with this data folder first",
            display(data.path().display().to_string())
        )
    );
}
