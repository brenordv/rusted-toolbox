//! Exporting every match of the last search: the run's state, its options, and its progress.

use super::{ArchiveEffect, ArchiveOutcome, ArchiveState, text_mode};
use crate::list::ListRecord;
use crate::rules::rule_count;
use common_capture_store::config_file::ExportSettings;
use common_capture_store::export::{ExportFormat, ExportOptions, ExportOutcome};
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{RecordPredicate, SearchQuery};
use common_utils::string_utils::format_thousands;
use std::fmt::{self, Debug, Formatter};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// At most one progress update per this long.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Where the bulk export is.
#[derive(Debug, Default)]
pub enum BulkExport {
    #[default]
    Idle,
    /// Run `export` writes files; `cancel` is the flag the run checks between messages.
    Running {
        export: u64,
        cancel: Arc<AtomicBool>,
        cancel_requested: bool,
        counts: ExportOutcome,
    },
    /// Run `export` ended with its counts, or with the error that stopped it.
    Done {
        export: u64,
        result: Result<ExportOutcome, String>,
    },
}

impl BulkExport {
    pub fn is_running(&self) -> bool {
        match self {
            Self::Running { .. } => true,
            Self::Idle | Self::Done { .. } => false,
        }
    }
}

/// Why a run was asked to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelReason {
    Button,
    WindowClosed,
    ForceQuit,
}

impl CancelReason {
    /// How the log names this reason.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::WindowClosed => "window_closed",
            Self::ForceQuit => "force_quit",
        }
    }
}

/// How a bulk export writes its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkOptions {
    pub format: ExportFormat,
    pub metadata: bool,
    /// One file per month instead of one per message.
    pub condense: bool,
    pub local_time: bool,
    pub skip_exported: bool,
    /// The export folder inside the data folder, unless `destination` is set.
    pub export_folder: String,
    /// A folder the user picked instead.
    pub destination: Option<PathBuf>,
}

impl Default for BulkOptions {
    fn default() -> Self {
        Self::from_settings(&ExportSettings::default())
    }
}

impl BulkOptions {
    pub fn from_settings(settings: &ExportSettings) -> Self {
        Self {
            format: settings.format,
            metadata: settings.include_metadata,
            condense: settings.condense_output,
            local_time: settings.use_local_time,
            skip_exported: settings.skip_already_exported,
            export_folder: settings.export_folder.clone(),
            destination: None,
        }
    }

    /// The folder the files go to for the data folder `paths`.
    pub fn destination(&self, paths: &DataPaths) -> PathBuf {
        self.destination
            .clone()
            .unwrap_or_else(|| paths.export_dir(&self.export_folder))
    }

    pub fn export_options(&self, paths: &DataPaths) -> ExportOptions {
        ExportOptions {
            format: self.format,
            include_metadata: self.metadata,
            condense_output: self.condense,
            use_local_time: self.local_time,
            export_folder: self.destination(paths),
            skip_already_exported: self.skip_exported,
        }
    }
}

/// Export every record that passes `query` and `also` with `options`; progress and the end go
/// back tagged `export`.
pub struct BulkRequest<R> {
    pub export: u64,
    pub query: SearchQuery,
    pub also: Option<RecordPredicate<R>>,
    pub options: ExportOptions,
    pub cancel: Arc<AtomicBool>,
    pub paths: DataPaths,
}

impl<R> Debug for BulkRequest<R> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("BulkRequest")
            .field("export", &self.export)
            .field("query", &self.query)
            .field("also", &self.also.is_some())
            .field("options", &self.options)
            .field("cancel", &self.cancel)
            .field("paths", &self.paths)
            .finish()
    }
}

/// Whether a progress update is due at `now`, the last one having gone out at `last`.
pub fn progress_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|last| now.duration_since(last) >= PROGRESS_EVERY)
}

/// Whether a run's end is a failure the user must see: it stopped with an error, or some
/// files failed, whether or not it was cancelled.
pub(crate) fn run_failed(result: &Result<ExportOutcome, String>) -> bool {
    match result {
        Ok(outcome) => outcome.failed > 0,
        Err(_) => true,
    }
}

/// The line for an export that `error` stopped.
pub(crate) fn stopped_text(error: &str) -> String {
    format!("The export stopped: {error}")
}

/// The toast for a run where `failed` files could not be written, the first with `error`.
fn failed_files_text(failed: u64, error: &str) -> String {
    match failed {
        1 => format!("1 file could not be written: {error}"),
        _ => format!(
            "{} files could not be written. The first: {error}",
            format_thousands(failed)
        ),
    }
}

/// The counts on one line.
pub(crate) fn counts_line(outcome: &ExportOutcome) -> String {
    format!(
        "Exported {} · Skipped {} · Failed {}",
        format_thousands(outcome.exported),
        format_thousands(outcome.skipped),
        format_thousands(outcome.failed)
    )
}

impl<R: ListRecord> ArchiveState<R> {
    pub(super) fn bulk_pressed<Sec>(&mut self, paths: &DataPaths) -> ArchiveOutcome<R, Sec> {
        match &self.bulk {
            BulkExport::Running { export, .. } => {
                debug!(export, "bulk export ignored: one is already running");
                return ArchiveOutcome::default();
            }
            BulkExport::Idle | BulkExport::Done { .. } => {}
        }
        let Some((searched, also)) = self.last_search.clone() else {
            debug!("bulk export ignored: nothing was searched");
            return ArchiveOutcome::default();
        };
        let query = SearchQuery {
            after: None,
            ..searched
        };
        self.next_export += 1;
        let export = self.next_export;
        let cancel = Arc::new(AtomicBool::new(false));
        let options = self.options.export_options(paths);
        info!(
            export,
            skip_already_exported = options.skip_already_exported,
            condense_output = options.condense_output,
            include_metadata = options.include_metadata,
            use_local_time = options.use_local_time,
            destination_overridden = self.options.destination.is_some(),
            time_window = query.filters.time.is_some(),
            text_mode = text_mode(&query.filters),
            rules = rule_count(&query.filters),
            "bulk export started"
        );
        self.bulk = BulkExport::Running {
            export,
            cancel: Arc::clone(&cancel),
            cancel_requested: false,
            counts: ExportOutcome::default(),
        };
        ArchiveOutcome {
            effects: vec![ArchiveEffect::BulkExport(BulkRequest {
                export,
                query,
                also,
                options,
                cancel,
                paths: paths.clone(),
            })],
            ..ArchiveOutcome::changed()
        }
    }

    pub(super) fn bulk_progress<Sec>(
        &mut self,
        export: u64,
        latest: ExportOutcome,
    ) -> ArchiveOutcome<R, Sec> {
        match &mut self.bulk {
            BulkExport::Running {
                export: running,
                counts,
                ..
            } if *running == export => {
                *counts = latest;
                ArchiveOutcome::changed()
            }
            BulkExport::Running { .. } | BulkExport::Idle | BulkExport::Done { .. } => {
                debug!(
                    export,
                    "a progress update for another bulk export was dropped"
                );
                ArchiveOutcome::default()
            }
        }
    }

    /// Asks the running export to stop; true when this changed anything.
    pub(super) fn cancel_bulk(&mut self, reason: CancelReason) -> bool {
        match &mut self.bulk {
            BulkExport::Running {
                export,
                cancel,
                cancel_requested: requested @ false,
                ..
            } => {
                cancel.store(true, Ordering::Release);
                *requested = true;
                info!(
                    export = *export,
                    reason = reason.as_str(),
                    "bulk export cancel requested"
                );
                true
            }
            BulkExport::Running { .. } | BulkExport::Idle | BulkExport::Done { .. } => false,
        }
    }

    pub(super) fn bulk_done<Sec>(
        &mut self,
        export: u64,
        elapsed_ms: u128,
        result: Result<ExportOutcome, String>,
    ) -> ArchiveOutcome<R, Sec> {
        let last = match &self.bulk {
            BulkExport::Running {
                export: running,
                counts,
                ..
            } if *running == export => counts.clone(),
            BulkExport::Running { .. } | BulkExport::Idle | BulkExport::Done { .. } => {
                debug!(export, "the end of another bulk export was dropped");
                return ArchiveOutcome::default();
            }
        };
        let failed = run_failed(&result);
        let failure = match &result {
            Ok(outcome) => {
                info!(
                    export,
                    exported = outcome.exported,
                    skipped = outcome.skipped,
                    failed = outcome.failed,
                    cancelled = outcome.cancelled,
                    elapsed_ms,
                    "bulk export finished"
                );
                outcome
                    .first_error
                    .as_ref()
                    .filter(|_| failed)
                    .map(|error| failed_files_text(outcome.failed, error))
            }
            Err(error) => {
                warn!(
                    export,
                    elapsed_ms,
                    exported = last.exported,
                    skipped = last.skipped,
                    failed = last.failed,
                    error = %error,
                    "bulk export stopped"
                );
                Some(stopped_text(error))
            }
        };
        self.bulk = BulkExport::Done { export, result };
        ArchiveOutcome {
            bulk_failure: failure,
            run_failed: failed,
            ..ArchiveOutcome::changed()
        }
    }

    pub(super) fn dismiss_bulk<Sec>(&mut self) -> ArchiveOutcome<R, Sec> {
        match &self.bulk {
            BulkExport::Done { .. } => {
                self.bulk = BulkExport::Idle;
                ArchiveOutcome::changed()
            }
            BulkExport::Idle | BulkExport::Running { .. } => ArchiveOutcome::default(),
        }
    }
}

#[cfg(test)]
mod tests;
