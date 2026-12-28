//! The Read section's model: the live list a session fills with its quick search, the live
//! statistics, the selected message, the capture rules, and the session log. Plain Rust, no
//! window: the app state forwards Read inputs here and runs the effects that come back.

use crate::bridge::EngineSession;
use crate::state::{ConnectionState, ListSection};
use chrono::{DateTime, Utc};
use common_capture::filters::CaptureFilters;
use common_capture_store::export::ExportFormat;
use common_capture_store::paths::DataPaths;
use common_gui_capture::inspector::{self, InspectorContext, InspectorState};
use common_gui_capture::list::{ListOutcome, LiveList, Selected, Step};
use common_gui_capture::live::LiveStats;
use common_gui_capture::rules::{RulesForm, RulesSpec, rule_count};
use common_gui_capture::search::{self, Rebuilt};
use common_gui_capture::session_log::SessionLog;
use common_gui_rune::notices::ToastKind;
use eh_core::models::{CapturedMessage, MessageKey};
use std::time::Duration;
use tracing::debug;

/// An inspector input over eh's message key.
pub type InspectorInput = inspector::InspectorInput<MessageKey>;
/// A single-message export of eh's messages, answered to one of the list sections.
pub type ExportOneRequest = inspector::ExportOneRequest<CapturedMessage, ListSection>;
/// A quick-search rebuild over eh's messages.
pub type RebuildRequest = search::RebuildRequest<CapturedMessage>;

/// Both rules forms offer a time condition: the capture rules and the archive search.
pub const RULES_SPEC: RulesSpec = RulesSpec { time: true };
/// The toast for a file picked after the session that showed its message ended.
const DROPPED_ANSWER: &str = "The session ended before the export started; nothing was written";

/// What a session-log line reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Error,
    PartitionEnded,
}

/// Something that happened in the Read section.
#[derive(Debug)]
pub enum ReadInput {
    /// Move arrived rows onto the screen (every 250 ms).
    ListFlush,
    /// The search field or its regex toggle changed.
    SearchEdited,
    SearchCleared,
    SearchRebuilt(Rebuilt),
    Select(String),
    Move(Step),
    ClearSelection,
    Inspector(InspectorInput),
    ApplyRules,
    ClearRules,
}

/// Work the Read section asks for.
#[derive(Debug)]
pub enum ReadEffect {
    RebuildSearch(RebuildRequest),
    /// Send the filters to the running session.
    UpdateFilters(CaptureFilters),
    ExportOne(ExportOneRequest),
}

/// What a Read transition did.
#[derive(Debug, Default)]
pub struct ReadOutcome {
    pub effects: Vec<ReadEffect>,
    pub changed: bool,
    /// Rows moved onto the screen; their commit lands without motion.
    pub rows_landed: bool,
    pub toasts: Vec<(ToastKind, String)>,
    /// An export of one message ended in a failure the user must see.
    pub export_failed: bool,
}

impl ReadOutcome {
    fn changed() -> Self {
        Self {
            changed: true,
            ..Self::default()
        }
    }
}

impl From<ListOutcome<CapturedMessage>> for ReadOutcome {
    fn from(out: ListOutcome<CapturedMessage>) -> Self {
        Self {
            effects: out
                .rebuilds
                .into_iter()
                .map(ReadEffect::RebuildSearch)
                .collect(),
            changed: out.changed,
            rows_landed: out.rows_landed,
            toasts: out.toasts,
            export_failed: false,
        }
    }
}

/// The Read section's state.
pub struct ReadState {
    pub rules: RulesForm,
    pub rules_applied: CaptureFilters,
    pub list: LiveList<CapturedMessage>,
    pub live: LiveStats,
    /// The session's partition errors and ends, each line's source the partition it is about.
    pub log: SessionLog<LogKind>,
    pub inspector: InspectorState<CapturedMessage>,
    /// Whether the Received tile's per-partition popover shows.
    pub partitions_open: bool,
    /// The session these rows belong to.
    session: Option<u64>,
}

impl std::fmt::Debug for ReadState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadState")
            .field("session", &self.session)
            .field("rows", &self.list.rows().displayed().len())
            .finish_non_exhaustive()
    }
}

impl Default for ReadState {
    fn default() -> Self {
        Self {
            rules: RulesForm::new(RULES_SPEC),
            rules_applied: CaptureFilters::default(),
            list: LiveList::new(),
            live: LiveStats::new(Duration::from_secs(1)),
            log: SessionLog::default(),
            inspector: InspectorState::default(),
            partitions_open: false,
            session: None,
        }
    }
}

impl ReadState {
    /// Takes a recalled config's capture rules and the inspector's export picks (`format`, with
    /// or without metadata); the session log, its ids, and everything else stay.
    pub fn reseed(&mut self, filters: &CaptureFilters, format: ExportFormat, metadata: bool) {
        self.rules = RulesForm::from_filters(RULES_SPEC, filters);
        self.rules_applied = filters.clone();
        self.inspector.format = format;
        self.inspector.metadata = metadata;
    }

    /// Starts over for `session`, keeping the rules, the inspector's picks, width, and an
    /// export still writing, the search generation (moved on, so no earlier result lands), and
    /// the next log id.
    pub fn start_session(&mut self, session: u64, feedback_interval: Duration) {
        self.list.restart();
        self.live = LiveStats::new(feedback_interval);
        self.inspector.reset();
        self.log.clear();
        self.partitions_open = false;
        self.session = Some(session);
    }

    /// Drops what only a running session shows; the session log stays for the Failed state.
    pub fn end_session(&mut self) {
        self.list.end(self.session);
        self.live = LiveStats::new(self.live.feedback_interval);
        self.inspector.reset();
        self.partitions_open = false;
    }

    /// Whether an export still writes a file (the app must not close the archive under it).
    pub fn export_running(&self) -> bool {
        self.inspector.export.is_running()
    }

    /// A captured message: it waits for the next flush.
    pub fn message(&mut self, message: CapturedMessage) {
        self.list.push(message, self.session);
    }

    /// The once-a-second refresh: numbers, staleness, the pill count, and feedback expiry.
    /// Returns whether anything shown changed.
    pub fn tick(&mut self, now: DateTime<Utc>, connected: bool) -> bool {
        let feedback = self.inspector.tick(now);
        let pill = self.list.tick();
        let live = self.live.tick(now, connected, self.session);
        feedback || pill || live
    }

    /// Applies `input`. `connection` decides where rules go and which session an export
    /// belongs to; `paths` is the data folder an export reads.
    pub fn apply(
        &mut self,
        input: ReadInput,
        connection: &ConnectionState,
        paths: DataPaths,
    ) -> ReadOutcome {
        match input {
            ReadInput::ListFlush => self.list.flush().into(),
            ReadInput::SearchEdited => self.list.search_edited().into(),
            ReadInput::SearchCleared => self.list.search_cleared().into(),
            ReadInput::SearchRebuilt(rebuilt) => self.list.rebuilt(rebuilt).into(),
            ReadInput::Select(key_str) => self.select(self.list.selection(&key_str)),
            ReadInput::Move(step) => {
                self.select(self.list.step(step, self.inspector.selected.as_ref()))
            }
            ReadInput::ClearSelection => {
                self.inspector.clear_selection();
                ReadOutcome::changed()
            }
            ReadInput::Inspector(input) => {
                let cx = InspectorContext {
                    section: ListSection::Read,
                    owner: connection.session().map(EngineSession::id),
                    paths: &paths,
                    dropped_answer: DROPPED_ANSWER,
                };
                let out = self.inspector.apply(input, cx);
                ReadOutcome {
                    effects: out.export.into_iter().map(ReadEffect::ExportOne).collect(),
                    changed: out.changed,
                    rows_landed: false,
                    toasts: out.toasts,
                    export_failed: out.export_failed,
                }
            }
            ReadInput::ApplyRules => match self.rules.parsed() {
                Ok(filters) => self.apply_rules(filters, connection),
                Err(_) => ReadOutcome::default(),
            },
            ReadInput::ClearRules => {
                let out = self.apply_rules(CaptureFilters::default(), connection);
                if out.changed {
                    self.rules = RulesForm::new(RULES_SPEC);
                }
                out
            }
        }
    }

    /// Opens `selection` in the inspector; without one, nothing changes.
    fn select(&mut self, selection: Option<Selected<CapturedMessage>>) -> ReadOutcome {
        match selection {
            Some(selected) => {
                self.inspector.select(selected);
                ReadOutcome::changed()
            }
            None => ReadOutcome::default(),
        }
    }

    fn apply_rules(
        &mut self,
        filters: CaptureFilters,
        connection: &ConnectionState,
    ) -> ReadOutcome {
        let rules = rule_count(&filters);
        match connection {
            ConnectionState::Connected { session, .. }
            | ConnectionState::Connecting {
                session: Some(session),
                ..
            } => {
                debug!(
                    session = session.id(),
                    rules, "capture rules sent to the engine"
                );
                self.rules_applied = filters.clone();
                ReadOutcome {
                    effects: vec![ReadEffect::UpdateFilters(filters)],
                    ..ReadOutcome::changed()
                }
            }
            ConnectionState::Disconnected
            | ConnectionState::Failed(_)
            | ConnectionState::Stopping { .. } => {
                debug!(rules, "capture rules kept for the next connect");
                self.rules_applied = filters;
                ReadOutcome::changed()
            }
            ConnectionState::Connecting { session: None, .. } => {
                debug!("capture rules refused while the session is being prepared");
                ReadOutcome::default()
            }
        }
    }
}

/// Whether rules can change now: refused only while the session's request is being built.
pub fn rules_editable(connection: &ConnectionState) -> bool {
    match connection {
        ConnectionState::Connecting { session: None, .. } => false,
        ConnectionState::Disconnected
        | ConnectionState::Connecting {
            session: Some(_), ..
        }
        | ConnectionState::Connected { .. }
        | ConnectionState::Stopping { .. }
        | ConnectionState::Failed(_) => true,
    }
}

#[cfg(any(test, feature = "test-harness"))]
pub mod test_support;
#[cfg(test)]
mod tests;
