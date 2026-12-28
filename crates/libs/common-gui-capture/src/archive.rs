//! An archive search section's model: the search form, its results loaded page by page, the
//! selected message, and the bulk export of every match. Plain Rust, no window: the app state
//! forwards the section's inputs here and runs the effects that come back.

mod bulk;
mod results;

pub use bulk::{BulkExport, BulkOptions, BulkRequest, CancelReason, PROGRESS_EVERY, progress_due};
pub(crate) use bulk::{counts_line, run_failed, stopped_text};
pub use results::{ARCHIVE_PAGE, ArchiveRows, LOAD_AHEAD, More, Results};

use crate::inspector::{ExportOneRequest, InspectorContext, InspectorInput, InspectorState};
use crate::list::{ListRecord, RowSource, RowSummary, Selected, Step, position_of, step_target};
use crate::rules::{RulesForm, RulesSpec, rule_count};
use chrono::{DateTime, Utc};
use common_capture::filters::{CaptureFilters, TextFilter};
use common_capture_store::config_file::ExportSettings;
use common_capture_store::export::ExportOutcome;
use common_capture_store::paths::DataPaths;
use common_capture_store::search::{RecordPredicate, SearchCursor, SearchPage, SearchQuery};
use common_gui_rune::notices::ToastKind;
use results::more_after;
use std::fmt::{self, Debug, Formatter};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use tracing::{debug, info, warn};

/// The toast for a file picked after the results that showed its message were replaced.
const DROPPED_ANSWER: &str = "The results changed before the export started; nothing was written";

/// Something that happened in the section.
#[derive(Debug)]
pub enum ArchiveInput<R: ListRecord> {
    SearchPressed,
    /// Empty the search form; the results stay.
    ClearForm,
    PageLoaded {
        generation: u64,
        elapsed_ms: u128,
        result: Result<SearchPage<R>, String>,
    },
    /// The list's visible rows end before position `end`.
    VisibleRows {
        end: usize,
    },
    RetryPage,
    Select(String),
    Move(Step),
    ClearSelection,
    Inspector(InspectorInput<R::Key>),
    BulkExportPressed,
    CancelBulk,
    DismissBulk,
    BulkProgress {
        export: u64,
        counts: ExportOutcome,
    },
    BulkDone {
        export: u64,
        elapsed_ms: u128,
        result: Result<ExportOutcome, String>,
    },
    DestinationPicked(PathBuf),
    DestinationFailed(String),
}

/// Work the section asks for.
#[derive(Debug)]
pub enum ArchiveEffect<R: ListRecord, Sec> {
    Search(PageRequest<R>),
    ExportOne(ExportOneRequest<R, Sec>),
    BulkExport(BulkRequest<R>),
}

/// Read one page of the records that pass `query` and `also` from the archive of `paths`, for
/// search `generation`.
pub struct PageRequest<R> {
    pub generation: u64,
    pub query: SearchQuery,
    pub also: Option<RecordPredicate<R>>,
    pub paths: DataPaths,
}

impl<R> Debug for PageRequest<R> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageRequest")
            .field("generation", &self.generation)
            .field("query", &self.query)
            .field("also", &self.also.is_some())
            .field("paths", &self.paths)
            .finish()
    }
}

/// What a transition did.
#[derive(Debug)]
pub struct ArchiveOutcome<R: ListRecord, Sec> {
    pub effects: Vec<ArchiveEffect<R, Sec>>,
    pub changed: bool,
    pub toasts: Vec<(ToastKind, String)>,
    /// An export, of every match or of one message, ended in a failure the user must see.
    pub run_failed: bool,
    /// The ended bulk export's failure text, when it failed.
    pub bulk_failure: Option<String>,
}

impl<R: ListRecord, Sec> Default for ArchiveOutcome<R, Sec> {
    fn default() -> Self {
        Self {
            effects: Vec::new(),
            changed: false,
            toasts: Vec::new(),
            run_failed: false,
            bulk_failure: None,
        }
    }
}

impl<R: ListRecord, Sec> ArchiveOutcome<R, Sec> {
    fn changed() -> Self {
        Self {
            changed: true,
            ..Self::default()
        }
    }
}

/// What the app tells each transition: which section this is, the current data folder, and the
/// app's own condition on the records, which only a search press reads.
pub struct ArchiveContext<'a, R, Sec> {
    pub section: Sec,
    pub paths: &'a DataPaths,
    pub also: Option<RecordPredicate<R>>,
}

/// The section's state.
pub struct ArchiveState<R: ListRecord> {
    pub form: RulesForm,
    pub results: Results<R>,
    pub inspector: InspectorState<R>,
    pub bulk: BulkExport,
    pub options: BulkOptions,
    /// Whether the bulk options popover shows.
    pub options_open: bool,
    /// What the last search looked for: its query and the app's own condition. Its later pages
    /// and a bulk export of it take both from here.
    last_search: Option<(SearchQuery, Option<RecordPredicate<R>>)>,
    /// The current search; never reset, so an older page never matches.
    generation: u64,
    /// The data folder's token for the inspector's exports; moves on with every folder.
    folder_epoch: u64,
    /// Moves on whenever the rows change, so the list never reuses a version.
    epoch: u64,
    /// One past the last visible list position, as last reported.
    visible_end: usize,
    /// Pages loaded for the current search, for the log.
    pages: u32,
    next_export: u64,
}

impl<R: ListRecord> ArchiveState<R> {
    /// Nothing searched yet, with a form of the parts `spec` names.
    pub fn new(spec: RulesSpec) -> Self {
        Self {
            form: RulesForm::new(spec),
            results: Results::default(),
            inspector: InspectorState::default(),
            bulk: BulkExport::default(),
            options: BulkOptions::default(),
            options_open: false,
            last_search: None,
            generation: 0,
            folder_epoch: 0,
            epoch: 0,
            visible_end: 0,
            pages: 0,
            next_export: 0,
        }
    }

    /// Takes a recalled config's export settings for the inspector's picks and the bulk
    /// options; the search form, results, and a running export stay.
    pub fn reseed(&mut self, settings: &ExportSettings) {
        self.inspector.format = settings.format;
        self.inspector.metadata = settings.include_metadata;
        self.options = BulkOptions::from_settings(settings);
    }

    /// Whether a page is being read (a new search waits for it).
    pub fn fetch_in_flight(&self) -> bool {
        match &self.results {
            Results::Loading { .. }
            | Results::Shown {
                more: More::Loading(_),
                ..
            } => true,
            Results::NotSearched
            | Results::Unavailable { .. }
            | Results::Shown {
                more: More::Ready(_) | More::Failed { .. } | More::End | More::Capped,
                ..
            } => false,
        }
    }

    /// Whether the Search button can run a search now.
    pub fn searchable(&self) -> bool {
        !self.fetch_in_flight() && self.form.parsed().is_ok()
    }

    /// Whether anything was searched since the data folder last changed.
    pub fn searched(&self) -> bool {
        self.last_search.is_some()
    }

    /// The window closed: a running bulk export is asked to stop.
    pub fn window_closed(&mut self) {
        self.cancel_bulk(CancelReason::WindowClosed);
    }

    /// The data folder changed: everything read from the old one goes.
    pub fn folder_changed(&mut self) {
        info!(
            generation = self.generation,
            "the archive search starts over for the new data folder"
        );
        self.generation += 1;
        self.folder_epoch += 1;
        self.epoch += 1;
        self.results = Results::NotSearched;
        self.last_search = None;
        self.visible_end = 0;
        self.inspector.reset();
        self.options.destination = None;
        match &self.bulk {
            BulkExport::Done { .. } => self.bulk = BulkExport::Idle,
            BulkExport::Idle | BulkExport::Running { .. } => {}
        }
    }

    /// Feedback whose time is up ends; true when something shown changed.
    pub fn tick(&mut self, now: DateTime<Utc>) -> bool {
        self.inspector.tick(now)
    }

    /// Applies `input` for the section `cx` describes.
    pub fn apply<Sec: Copy + Debug>(
        &mut self,
        input: ArchiveInput<R>,
        cx: ArchiveContext<'_, R, Sec>,
    ) -> ArchiveOutcome<R, Sec> {
        let ArchiveContext {
            section,
            paths,
            also,
        } = cx;
        match input {
            ArchiveInput::SearchPressed => self.search_pressed(also, paths),
            ArchiveInput::ClearForm => {
                self.form = RulesForm::new(self.form.spec());
                ArchiveOutcome::changed()
            }
            ArchiveInput::PageLoaded {
                generation,
                elapsed_ms,
                result,
            } => self.page_loaded(generation, elapsed_ms, result, paths),
            ArchiveInput::VisibleRows { end } => {
                self.visible_end = end;
                self.fetch_if_near_end(paths)
            }
            ArchiveInput::RetryPage => self.retry_page(paths),
            ArchiveInput::Select(key_str) => self.select(&key_str),
            ArchiveInput::Move(step) => self.step(step),
            ArchiveInput::ClearSelection => {
                self.inspector.clear_selection();
                ArchiveOutcome::changed()
            }
            ArchiveInput::Inspector(input) => self.inspector_input(input, section, paths),
            ArchiveInput::BulkExportPressed => self.bulk_pressed(paths),
            ArchiveInput::CancelBulk => ArchiveOutcome {
                changed: self.cancel_bulk(CancelReason::Button),
                ..ArchiveOutcome::default()
            },
            ArchiveInput::DismissBulk => self.dismiss_bulk(),
            ArchiveInput::BulkProgress { export, counts } => self.bulk_progress(export, counts),
            ArchiveInput::BulkDone {
                export,
                elapsed_ms,
                result,
            } => self.bulk_done(export, elapsed_ms, result),
            ArchiveInput::DestinationPicked(folder) => {
                self.options.destination = Some(folder);
                ArchiveOutcome::changed()
            }
            ArchiveInput::DestinationFailed(error) => {
                warn!(error = %error, "the destination folder picker failed");
                ArchiveOutcome {
                    toasts: vec![(
                        ToastKind::Danger,
                        format!("Could not open the folder picker: {error}"),
                    )],
                    ..ArchiveOutcome::changed()
                }
            }
        }
    }

    fn search_pressed<Sec>(
        &mut self,
        also: Option<RecordPredicate<R>>,
        paths: &DataPaths,
    ) -> ArchiveOutcome<R, Sec> {
        if self.fetch_in_flight() {
            debug!(
                generation = self.generation,
                "search ignored: a page is still being read"
            );
            return ArchiveOutcome::default();
        }
        let Ok(filters) = self.form.parsed() else {
            debug!("search ignored: the form has issues");
            return ArchiveOutcome::default();
        };
        self.generation += 1;
        self.epoch += 1;
        self.pages = 0;
        self.visible_end = 0;
        self.inspector.reset();
        info!(
            generation = self.generation,
            time_window = filters.time.is_some(),
            text_mode = text_mode(&filters),
            rules = rule_count(&filters),
            "archive search"
        );
        let query = SearchQuery {
            filters,
            limit: NonZeroUsize::new(ARCHIVE_PAGE),
            after: None,
        };
        self.last_search = Some((query.clone(), also.clone()));
        self.results = Results::Loading {
            generation: self.generation,
        };
        ArchiveOutcome {
            effects: vec![self.page_request(query, also, paths)],
            ..ArchiveOutcome::changed()
        }
    }

    fn page_request<Sec>(
        &self,
        query: SearchQuery,
        also: Option<RecordPredicate<R>>,
        paths: &DataPaths,
    ) -> ArchiveEffect<R, Sec> {
        ArchiveEffect::Search(PageRequest {
            generation: self.generation,
            query,
            also,
            paths: paths.clone(),
        })
    }

    fn page_loaded<Sec>(
        &mut self,
        generation: u64,
        elapsed_ms: u128,
        result: Result<SearchPage<R>, String>,
        paths: &DataPaths,
    ) -> ArchiveOutcome<R, Sec> {
        if generation != self.generation {
            debug!(generation, "a page of an earlier search was dropped");
            return ArchiveOutcome::default();
        }
        self.pages += 1;
        let page_number = self.pages;
        match (std::mem::take(&mut self.results), result) {
            (Results::Loading { .. }, Ok(page)) => {
                let mut rows = ArchiveRows::default();
                let more = self.land(&mut rows, page, elapsed_ms);
                self.results = Results::Shown {
                    generation,
                    rows,
                    more,
                };
            }
            (Results::Loading { .. }, Err(error)) => {
                warn!(generation, page = page_number, error = %error, "the archive search failed");
                self.results = Results::Unavailable { generation, error };
            }
            (
                Results::Shown {
                    mut rows,
                    more: More::Loading(_),
                    ..
                },
                Ok(page),
            ) => {
                let more = self.land(&mut rows, page, elapsed_ms);
                self.results = Results::Shown {
                    generation,
                    rows,
                    more,
                };
            }
            (
                Results::Shown {
                    rows,
                    more: More::Loading(cursor),
                    ..
                },
                Err(error),
            ) => {
                warn!(generation, page = page_number, error = %error, "loading more results failed");
                self.results = Results::Shown {
                    generation,
                    rows,
                    more: More::Failed { cursor, error },
                };
            }
            (
                other @ (Results::NotSearched
                | Results::Unavailable { .. }
                | Results::Shown {
                    more: More::Ready(_) | More::Failed { .. } | More::End | More::Capped,
                    ..
                }),
                _,
            ) => {
                self.pages -= 1;
                debug!(generation, "a page nothing asked for was dropped");
                self.results = other;
                return ArchiveOutcome::default();
            }
        }
        self.epoch += 1;
        let mut out = self.fetch_if_near_end(paths);
        out.changed = true;
        out
    }

    /// Appends `page` to `rows` and says what comes next, logging the page.
    fn land(&self, rows: &mut ArchiveRows<R>, page: SearchPage<R>, elapsed_ms: u128) -> More {
        let SearchPage {
            items,
            next,
            scanned,
        } = page;
        let items_len = items.len();
        let appended = rows.append(items);
        let more = more_after(rows, appended, next);
        debug!(
            generation = self.generation,
            page = self.pages,
            items = items_len,
            skipped = appended.skipped,
            scanned,
            elapsed_ms,
            more = more.as_str(),
            "archive page loaded"
        );
        match more {
            More::Capped => info!(
                generation = self.generation,
                rows = rows.len(),
                body_mib = rows.body_bytes() / (1024 * 1024),
                "the archive results are full; later matches are not loaded"
            ),
            More::Ready(_) | More::Loading(_) | More::Failed { .. } | More::End => {}
        }
        more
    }

    /// Asks for the next page when more exist, none is being read, and the visible rows are
    /// near the loaded end.
    fn fetch_if_near_end<Sec>(&mut self, paths: &DataPaths) -> ArchiveOutcome<R, Sec> {
        let cursor = match &self.results {
            Results::Shown {
                rows,
                more: More::Ready(cursor),
                ..
            } if self.visible_end + LOAD_AHEAD >= rows.len() => cursor.clone(),
            Results::NotSearched
            | Results::Loading { .. }
            | Results::Unavailable { .. }
            | Results::Shown { .. } => return ArchiveOutcome::default(),
        };
        self.load_after(cursor, paths)
    }

    fn retry_page<Sec>(&mut self, paths: &DataPaths) -> ArchiveOutcome<R, Sec> {
        let cursor = match &self.results {
            Results::Shown {
                more: More::Failed { cursor, .. },
                ..
            } => cursor.clone(),
            Results::NotSearched
            | Results::Loading { .. }
            | Results::Unavailable { .. }
            | Results::Shown { .. } => return ArchiveOutcome::default(),
        };
        self.load_after(cursor, paths)
    }

    /// Moves `Shown` to reading the last search's page after `cursor`.
    fn load_after<Sec>(
        &mut self,
        cursor: SearchCursor,
        paths: &DataPaths,
    ) -> ArchiveOutcome<R, Sec> {
        let Some((searched, also)) = self.last_search.clone() else {
            debug!("no page loaded: the search that showed these rows is gone");
            return ArchiveOutcome::default();
        };
        let query = SearchQuery {
            after: Some(cursor.clone()),
            ..searched
        };
        match &mut self.results {
            Results::Shown { more, .. } => *more = More::Loading(cursor),
            Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => {
                debug!("no page loaded: no results are shown");
                return ArchiveOutcome::default();
            }
        }
        ArchiveOutcome {
            effects: vec![self.page_request(query, also, paths)],
            ..ArchiveOutcome::changed()
        }
    }

    fn select<Sec>(&mut self, key_str: &str) -> ArchiveOutcome<R, Sec> {
        let row = match &self.results {
            Results::Shown { rows, .. } => rows.by_key(key_str),
            Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => None,
        };
        let Some(row) = row else {
            debug!(key = %key_str, "a pressed result is no longer shown");
            return ArchiveOutcome::default();
        };
        self.inspector.select(Selected::of(row));
        ArchiveOutcome::changed()
    }

    fn step<Sec>(&mut self, step: Step) -> ArchiveOutcome<R, Sec> {
        let position = position_of(self, self.inspector.selected.as_ref());
        let key = step_target(step, position, self.count())
            .and_then(|target| self.row(target))
            .map(|row| row.key_str.clone());
        match key {
            Some(key_str) => self.select(&key_str),
            None => ArchiveOutcome::default(),
        }
    }

    fn inspector_input<Sec: Copy + Debug>(
        &mut self,
        input: InspectorInput<R::Key>,
        section: Sec,
        paths: &DataPaths,
    ) -> ArchiveOutcome<R, Sec> {
        let cx = InspectorContext {
            section,
            owner: Some(self.folder_epoch),
            paths,
            dropped_answer: DROPPED_ANSWER,
        };
        let out = self.inspector.apply(input, cx);
        ArchiveOutcome {
            effects: out
                .export
                .into_iter()
                .map(ArchiveEffect::ExportOne)
                .collect(),
            changed: out.changed,
            toasts: out.toasts,
            run_failed: out.export_failed,
            bulk_failure: None,
        }
    }
}

impl<R: ListRecord> RowSource<R> for ArchiveState<R> {
    fn count(&self) -> usize {
        match &self.results {
            Results::Shown { rows, .. } => rows.len(),
            Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => 0,
        }
    }

    fn row(&self, position: usize) -> Option<&RowSummary<R>> {
        match &self.results {
            Results::Shown { rows, .. } => rows.rows().get(position),
            Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => None,
        }
    }

    fn epoch(&self) -> u64 {
        self.epoch
    }
}

/// How the log names `filters`' text condition (never the text itself).
fn text_mode(filters: &CaptureFilters) -> &'static str {
    match &filters.text {
        None => "none",
        Some(TextFilter::Contains(_)) => "contains",
        Some(TextFilter::Regex(_)) => "regex",
    }
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
