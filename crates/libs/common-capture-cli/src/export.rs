//! The export command: writes archived messages to txt, csv, or json files.

use crate::outcome::{ConfigSource, RunOutcome};
use crate::render::{ExportProgressLine, display, export_summary_block};
use crate::tool::ToolWords;
use anyhow::{Context, anyhow};
use common_capture::filters::CaptureFilters;
use common_capture_store::config_file::ExportSettings;
use common_capture_store::export::{ExportOptions, ExportOutcome};
use common_capture_store::names::ToolNames;
use common_capture_store::paths::DataPaths;
use common_capture_store::search::SearchQuery;
use common_capture_store::workspace::ConfigHome;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

/// An export run over a data folder's archive.
#[derive(Clone, Debug)]
pub struct ExportJob {
    /// Where `config.json` was read.
    pub home: ConfigHome,
    /// The data folder, resolved from `home`.
    pub paths: DataPaths,
    pub export: ExportSettings,
    pub filters: CaptureFilters,
    pub config_source: ConfigSource,
}

/// What the export command needs from a tool's open archive. A tool
/// implements it on a type of its own that holds its store.
pub trait ExportStore: Clone + Send + 'static {
    /// Exports every record that matches `query`, calling `progress` with the
    /// counts so far and checking `cancel` between records. Blocking.
    ///
    /// # Errors
    /// Fails when the archive cannot be read.
    fn export(
        &self,
        query: &SearchQuery,
        options: &ExportOptions,
        progress: &mut dyn FnMut(&ExportOutcome),
        cancel: &AtomicBool,
    ) -> anyhow::Result<ExportOutcome>;

    /// Closes the archive.
    fn close(self) -> impl Future<Output = anyhow::Result<()>> + Send;
}

/// Exports every archived message matching the job's filters from the store
/// `open` returns for the job's data folder. Ctrl-C stops between messages;
/// every file written stays complete.
///
/// # Errors
/// Fails when the data folder has no archive, the archive cannot be opened
/// or read, any message file fails to write, or the archive fails to close.
pub async fn run<S: ExportStore>(
    job: ExportJob,
    open: impl FnOnce(&DataPaths) -> anyhow::Result<S>,
    tool: &ToolNames,
    words: &ToolWords,
    shutdown: &Arc<AtomicBool>,
) -> anyhow::Result<RunOutcome> {
    let paths = &job.paths;
    if !paths.archive_db(tool).exists() {
        anyhow::bail!(
            "No archive in '{}'; run `{}` with this data folder first",
            display(paths.base().display().to_string()),
            words.read_command
        );
    }
    let store = open(paths)?;

    let query = SearchQuery {
        filters: job.filters.clone(),
        limit: None,
        after: None,
    };
    let options = ExportOptions {
        format: job.export.format,
        include_metadata: job.export.include_metadata,
        condense_output: job.export.condense_output,
        use_local_time: job.export.use_local_time,
        export_folder: paths.export_dir(&job.export.export_folder),
        skip_already_exported: job.export.skip_already_exported,
    };
    let worker = store.clone();
    let cancel = Arc::clone(shutdown);
    let exported = tokio::task::spawn_blocking(move || {
        let mut line = ExportProgressLine::stdout();
        let exported = worker.export(
            &query,
            &options,
            &mut |outcome| line.draw(outcome, Instant::now()),
            &cancel,
        );
        line.finish(exported.is_ok());
        exported
    })
    .await
    .context("The export stopped unexpectedly")
    .and_then(|exported| exported);

    let closed = store.close().await;
    if let Ok(outcome) = &exported {
        print_block(&mut io::stdout(), &export_summary_block(outcome));
    }

    export_outcome(exported, closed)
}

/// Writes `block` to `out`. Best-effort: the exported files and the export
/// log are the record, so a closed stdout must not fail an export that
/// succeeded; the failure is logged instead.
fn print_block(out: &mut impl Write, block: &str) {
    if let Err(error) = out.write_all(block.as_bytes()).and_then(|()| out.flush()) {
        tracing::warn!(error = %error, "Could not print the export summary");
    }
}

/// Maps the export result and the archive close to the exit outcome; any
/// failure wins over an interrupt. Only an export that actually stopped
/// early counts as interrupted: a Ctrl-C after the last message changes
/// nothing.
///
/// # Errors
/// Fails when the export failed, when a message file failed to export, or
/// when the archive failed to close.
pub fn export_outcome(
    exported: anyhow::Result<ExportOutcome>,
    closed: anyhow::Result<()>,
) -> anyhow::Result<RunOutcome> {
    let closed = closed.context("Failed to close the archive");
    match (exported, closed) {
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(close)) => Err(anyhow!("{error:#}; {close:#}")),
        (Ok(_), Err(close)) => Err(close),
        (Ok(outcome), Ok(())) if outcome.failed > 0 => Err(anyhow!(
            "{} message file(s) failed to export; the first failure is shown above",
            outcome.failed
        )),
        (Ok(outcome), Ok(())) if outcome.cancelled => Ok(RunOutcome::Interrupted),
        (Ok(_), Ok(())) => Ok(RunOutcome::Completed),
    }
}

#[cfg(test)]
mod tests;
