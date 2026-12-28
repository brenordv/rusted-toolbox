//! An inspector's model: the selected message, copy feedback, and exporting one message through
//! the save dialog and a background write. Each section of an app owns one [`InspectorState`].

use crate::list::{ListRecord, Selected};
use chrono::{DateTime, Utc};
use common_capture_store::export::{ExportFormat, ExportOptions};
use common_capture_store::paths::DataPaths;
use common_gui_rune::notices::{FEEDBACK_FOR, ToastKind};
use common_gui_rune::scroll::ScrollMemory;
use common_gui_rune::tokens::{INSPECTOR_MAX, INSPECTOR_MIN, INSPECTOR_WIDTH};
use rune_kit::PaneState;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// How an export writes its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportPicks {
    pub format: ExportFormat,
    pub metadata: bool,
}

impl Default for ExportPicks {
    fn default() -> Self {
        Self {
            format: ExportFormat::Txt,
            metadata: true,
        }
    }
}

/// Where exporting the selected message is. `owner` is the token of the rows the message came
/// from (a session for live rows, a data folder for archived ones); a dialog answer or a result
/// for another owner is not this export's.
#[derive(Debug, Default)]
pub enum ExportPhase<K> {
    #[default]
    Idle,
    /// The save dialog is open for `key`. `picks` are the ones it opened with: the file name it
    /// offers has their format, so a later pick is for the next export.
    Picking {
        owner: u64,
        key: K,
        key_str: String,
        picks: ExportPicks,
        paths: DataPaths,
    },
    /// The file is being written.
    Running { owner: u64, key: K },
}

impl<K> ExportPhase<K> {
    pub fn is_idle(&self) -> bool {
        match self {
            Self::Idle => true,
            Self::Picking { .. } | Self::Running { .. } => false,
        }
    }

    pub fn is_running(&self) -> bool {
        match self {
            Self::Running { .. } => true,
            Self::Idle | Self::Picking { .. } => false,
        }
    }

    /// The phase if it is still writing a file, `Idle` otherwise.
    fn running_only(self) -> Self {
        match self {
            running @ Self::Running { .. } => running,
            Self::Idle | Self::Picking { .. } => Self::Idle,
        }
    }
}

/// What a feedback label says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedbackKind {
    CopiedBody,
    CopiedJson,
    Exported,
}

/// A short-lived label on one message's action button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feedback<K> {
    pub key: K,
    pub kind: FeedbackKind,
    pub until: DateTime<Utc>,
}

impl<K: Eq> Feedback<K> {
    pub fn new(key: K, kind: FeedbackKind, now: DateTime<Utc>) -> Self {
        Self {
            key,
            kind,
            until: now + FEEDBACK_FOR,
        }
    }

    /// Whether the label shows `kind` for `key`.
    pub fn shows(&self, key: &K, kind: FeedbackKind) -> bool {
        self.key == *key && self.kind == kind
    }
}

/// Something that happened in an inspector.
#[derive(Debug)]
pub enum InspectorInput<K> {
    /// The selected message's body or JSON reached the clipboard.
    Copied {
        kind: FeedbackKind,
        now: DateTime<Utc>,
    },
    CopyFailed(String),
    ExportPressed,
    /// The save dialog opened for `key` of `owner` answered.
    ExportAnswered {
        owner: u64,
        key: K,
        answer: Result<Option<PathBuf>, String>,
    },
    /// The background write of `key`, named `key_str` in the log and written with `picks`, ended.
    ExportDone {
        owner: u64,
        key: K,
        key_str: String,
        picks: ExportPicks,
        result: Result<(), String>,
        now: DateTime<Utc>,
    },
}

/// Write one archived message to a file the user chose; the result goes back to `section`.
#[derive(Debug)]
pub struct ExportOneRequest<R: ListRecord, Sec> {
    pub section: Sec,
    pub owner: u64,
    pub key: R::Key,
    pub key_str: String,
    pub options: ExportOptions,
    pub destination: PathBuf,
    pub paths: DataPaths,
}

/// What an inspector transition did.
#[derive(Debug)]
pub struct InspectorOutcome<R: ListRecord, Sec> {
    pub export: Option<ExportOneRequest<R, Sec>>,
    pub changed: bool,
    pub toasts: Vec<(ToastKind, String)>,
    /// A background export ended in a failure the user must see.
    pub export_failed: bool,
}

impl<R: ListRecord, Sec> Default for InspectorOutcome<R, Sec> {
    fn default() -> Self {
        Self {
            export: None,
            changed: false,
            toasts: Vec::new(),
            export_failed: false,
        }
    }
}

impl<R: ListRecord, Sec> InspectorOutcome<R, Sec> {
    fn changed() -> Self {
        Self {
            changed: true,
            ..Self::default()
        }
    }
}

/// What the section an inspector belongs to tells each transition: which section it is, the
/// token of the rows' current source (a session or a data folder; `None` when there is none),
/// the data folder an export reads, and what to say when a file is picked after its export was
/// dropped.
#[derive(Clone, Copy, Debug)]
pub struct InspectorContext<'a, Sec> {
    pub section: Sec,
    pub owner: Option<u64>,
    pub paths: &'a DataPaths,
    pub dropped_answer: &'static str,
}

/// One section's inspector: the selected message, its copy feedback, exporting it, the export
/// picks, and the pane.
#[derive(Debug)]
pub struct InspectorState<R: ListRecord> {
    pub selected: Option<Selected<R>>,
    pub feedback: Option<Feedback<R::Key>>,
    pub export: ExportPhase<R::Key>,
    pub format: ExportFormat,
    pub metadata: bool,
    pub pane: PaneState,
    /// How far the selected message is scrolled down.
    pub scroll: ScrollMemory,
}

impl<R: ListRecord> Default for InspectorState<R> {
    fn default() -> Self {
        let ExportPicks { format, metadata } = ExportPicks::default();
        Self::with_export(format, metadata)
    }
}

impl<R: ListRecord> InspectorState<R> {
    /// A closed inspector whose exports start as `format`, with or without metadata.
    pub fn with_export(format: ExportFormat, metadata: bool) -> Self {
        Self {
            selected: None,
            feedback: None,
            export: ExportPhase::Idle,
            format,
            metadata,
            pane: PaneState::new(INSPECTOR_WIDTH)
                .range(INSPECTOR_MIN, INSPECTOR_MAX)
                .collapsed(),
            scroll: ScrollMemory::default(),
        }
    }

    /// The rows it showed are gone: no selection or feedback, the pane closed, an open save
    /// dialog dropped. An export still writing a file stays, and so do the picks and the pane's
    /// width.
    pub fn reset(&mut self) {
        self.selected = None;
        self.feedback = None;
        self.export = std::mem::take(&mut self.export).running_only();
        self.pane.set_open(false);
    }

    pub fn select(&mut self, selected: Selected<R>) {
        self.selected = Some(selected);
        self.pane.set_open(true);
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
        self.pane.set_open(false);
    }

    /// Ends feedback whose time is up; true when something shown changed.
    pub fn tick(&mut self, now: DateTime<Utc>) -> bool {
        if self.feedback.as_ref().is_some_and(|f| now >= f.until) {
            self.feedback = None;
            return true;
        }
        false
    }

    /// Applies `input` for the section `cx` describes.
    pub fn apply<Sec: Copy + Debug>(
        &mut self,
        input: InspectorInput<R::Key>,
        cx: InspectorContext<'_, Sec>,
    ) -> InspectorOutcome<R, Sec> {
        match input {
            InspectorInput::Copied { kind, now } => {
                if let Some(selected) = &self.selected {
                    self.feedback = Some(Feedback::new(selected.key.clone(), kind, now));
                }
                InspectorOutcome::changed()
            }
            InspectorInput::CopyFailed(text) => InspectorOutcome {
                toasts: vec![(ToastKind::Danger, text)],
                ..InspectorOutcome::changed()
            },
            InspectorInput::ExportPressed => self.export_pressed(cx),
            InspectorInput::ExportAnswered { owner, key, answer } => {
                self.export_answered(owner, &key, answer, cx)
            }
            InspectorInput::ExportDone {
                owner,
                key,
                key_str,
                picks,
                result,
                now,
            } => {
                self.end_export(owner, &key);
                log_export_end(cx.section, owner, &key_str, picks, &result);
                self.export_done(owner, key, result, now, cx)
            }
        }
    }

    /// Export pressed: the save dialog opens for the selection, unless an export is under way.
    fn export_pressed<Sec: Copy + Debug>(
        &mut self,
        cx: InspectorContext<'_, Sec>,
    ) -> InspectorOutcome<R, Sec> {
        let (Some(selected), Some(owner), true) = (&self.selected, cx.owner, self.export.is_idle())
        else {
            debug!(
                section = ?cx.section,
                "export ignored: no selection, no rows, or an export already runs"
            );
            return InspectorOutcome::default();
        };
        self.export = ExportPhase::Picking {
            owner,
            key: selected.key.clone(),
            key_str: selected.key_str.clone(),
            picks: ExportPicks {
                format: self.format,
                metadata: self.metadata,
            },
            paths: cx.paths.clone(),
        };
        InspectorOutcome::changed()
    }

    /// The save dialog opened for `key` of `owner` answered; any other answer is dropped.
    fn export_answered<Sec: Copy + Debug>(
        &mut self,
        owner: u64,
        key: &R::Key,
        answer: Result<Option<PathBuf>, String>,
        cx: InspectorContext<'_, Sec>,
    ) -> InspectorOutcome<R, Sec> {
        let (picking_owner, picking_key, key_str, picks, paths) =
            match std::mem::take(&mut self.export) {
                ExportPhase::Picking {
                    owner,
                    key,
                    key_str,
                    picks,
                    paths,
                } => (owner, key, key_str, picks, paths),
                phase @ (ExportPhase::Idle | ExportPhase::Running { .. }) => {
                    self.export = phase;
                    return late_answer(owner, &answer, cx);
                }
            };
        if picking_owner != owner || picking_key != *key {
            debug!(
                section = ?cx.section,
                owner, "a save dialog answer for another export was dropped"
            );
            self.export = ExportPhase::Picking {
                owner: picking_owner,
                key: picking_key,
                key_str,
                picks,
                paths,
            };
            return InspectorOutcome::default();
        }
        match answer {
            Ok(None) => InspectorOutcome::changed(),
            Err(error) => dialog_failed(&error),
            Ok(Some(destination)) => {
                let options = export_options(picks, &destination);
                self.export = ExportPhase::Running {
                    owner,
                    key: picking_key.clone(),
                };
                InspectorOutcome {
                    export: Some(ExportOneRequest {
                        section: cx.section,
                        owner,
                        key: picking_key,
                        key_str,
                        options,
                        destination,
                        paths,
                    }),
                    ..InspectorOutcome::changed()
                }
            }
        }
    }

    /// Leaves the running export of `key` for `owner`; any other phase stays.
    fn end_export(&mut self, owner: u64, key: &R::Key) {
        let ours = match &self.export {
            ExportPhase::Running {
                owner: running_owner,
                key: running_key,
            } => *running_owner == owner && running_key == key,
            ExportPhase::Idle | ExportPhase::Picking { .. } => false,
        };
        if ours {
            self.export = ExportPhase::Idle;
        }
    }

    /// A background export ended. A failure always shows; "Exported" shows only on the message
    /// it was for, while its rows are still the ones shown.
    fn export_done<Sec: Copy + Debug>(
        &mut self,
        owner: u64,
        key: R::Key,
        result: Result<(), String>,
        now: DateTime<Utc>,
        cx: InspectorContext<'_, Sec>,
    ) -> InspectorOutcome<R, Sec> {
        match result {
            Ok(()) => {
                let selected = self.selected.as_ref().is_some_and(|s| s.key == key);
                if selected && cx.owner == Some(owner) {
                    self.feedback = Some(Feedback::new(key, FeedbackKind::Exported, now));
                }
                InspectorOutcome::changed()
            }
            Err(error) => InspectorOutcome {
                toasts: vec![(
                    ToastKind::Danger,
                    format!("Could not export the message: {error}"),
                )],
                export_failed: true,
                ..InspectorOutcome::changed()
            },
        }
    }
}

/// Logs how writing the message named `key_str` with `picks` ended.
fn log_export_end<Sec: Debug>(
    section: Sec,
    owner: u64,
    key_str: &str,
    picks: ExportPicks,
    result: &Result<(), String>,
) {
    let ExportPicks { format, metadata } = picks;
    match result {
        Ok(()) => info!(
            ?section,
            owner,
            key = %key_str,
            ?format,
            metadata,
            "exported one message"
        ),
        Err(error) => warn!(
            ?section,
            owner,
            key = %key_str,
            ?format,
            metadata,
            error = %error,
            "exporting one message failed"
        ),
    }
}

/// A save dialog answered after its export was dropped. A picked file is not written, and the
/// user is told; a cancel needs nothing.
fn late_answer<R: ListRecord, Sec: Copy + Debug>(
    owner: u64,
    answer: &Result<Option<PathBuf>, String>,
    cx: InspectorContext<'_, Sec>,
) -> InspectorOutcome<R, Sec> {
    debug!(
        section = ?cx.section,
        owner, "a save dialog answer with no dialog open was dropped"
    );
    match answer {
        Ok(Some(_)) => InspectorOutcome {
            toasts: vec![(ToastKind::Info, cx.dropped_answer.to_owned())],
            ..InspectorOutcome::changed()
        },
        Err(error) => dialog_failed(error),
        Ok(None) => InspectorOutcome::default(),
    }
}

/// The save dialog could not be shown: a danger toast with the reason.
fn dialog_failed<R: ListRecord, Sec>(error: &str) -> InspectorOutcome<R, Sec> {
    warn!(error = %error, "the save dialog failed");
    InspectorOutcome {
        toasts: vec![(
            ToastKind::Danger,
            format!("Could not open the save dialog: {error}"),
        )],
        ..InspectorOutcome::changed()
    }
}

/// `record` as pretty JSON, with its own field names.
///
/// # Errors
/// Fails when serialization fails; the text is shown in a toast.
pub fn record_json<R: ListRecord>(record: &R) -> Result<String, String> {
    serde_json::to_string_pretty(record)
        .map_err(|error| format!("Could not write the message as JSON: {error}"))
}

/// The suggested file name for exporting a message as `format`: `stem` with the format's
/// extension.
pub fn export_file_name(stem: &str, format: ExportFormat) -> String {
    format!("{stem}.{}", format.extension())
}

/// The options for writing one message to `destination` with `picks`. The archive's export log is
/// not touched by a single-message export, so the skip and condense settings stay off.
pub fn export_options(picks: ExportPicks, destination: &Path) -> ExportOptions {
    ExportOptions {
        format: picks.format,
        include_metadata: picks.metadata,
        condense_output: false,
        use_local_time: false,
        export_folder: destination
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default(),
        skip_already_exported: false,
    }
}

#[cfg(test)]
mod tests;
