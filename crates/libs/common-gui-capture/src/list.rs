//! A live message list: arrived rows landing on screen, the quick search over them, the tail it
//! follows, and what a press or a key in it selects.

mod rows;

pub use common_capture::record::ListRecord;
pub use rows::{
    EvictTrigger, PREVIEW_CHARS, Pushed, ROW_BODY_BYTES_CAP, ROW_CAP, RowBuffer, RowSource,
    RowSummary,
};

use crate::body::ShownBody;
use crate::search::{
    Landing, Matcher, RebuildRequest, Rebuilt, SearchState, UI_MATCH_BYTES, snapshot,
};
use common_gui_rune::notices::ToastKind;
use rune::TextEdit;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tracing::{debug, info, trace, warn};

/// The selected message.
#[derive(Clone, Debug)]
pub struct Selected<R: ListRecord> {
    pub key: R::Key,
    pub key_str: String,
    pub message: Arc<R>,
    /// Built once per selection, so a redraw never parses the body again.
    shown: ShownBody,
}

impl<R: ListRecord> Selected<R> {
    /// The selection of `row`.
    pub fn of(row: &RowSummary<R>) -> Self {
        Self {
            key: row.message.key(),
            key_str: row.key_str.clone(),
            message: Arc::clone(&row.message),
            shown: ShownBody::of(row.message.body()),
        }
    }

    /// The message's body as the inspector shows it.
    pub(crate) fn shown(&self) -> &ShownBody {
        &self.shown
    }
}

/// Where the list's viewport sits relative to its end, and what arrived out of view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TailState {
    /// Rows below the viewport's last visible row; 0 at the bottom.
    pub rows_from_bottom: usize,
    /// Rows that arrived while not at the bottom.
    pub unseen: u64,
    /// `unseen` as of the last tick, for the pill.
    pub shown_unseen: u64,
}

impl TailState {
    /// Whether the new-messages pill shows.
    pub fn pill_shows(&self) -> bool {
        self.shown_unseen > 0 && self.rows_from_bottom >= 2
    }

    fn reset_unseen(&mut self) {
        self.unseen = 0;
        self.shown_unseen = 0;
    }
}

/// A list key move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    First,
    Last,
}

/// What a list transition did.
#[derive(Debug)]
pub struct ListOutcome<R: ListRecord> {
    /// Rebuilds to run off the UI thread.
    pub rebuilds: Vec<RebuildRequest<R>>,
    pub changed: bool,
    /// Rows moved onto the screen; their commit lands without motion.
    pub rows_landed: bool,
    pub toasts: Vec<(ToastKind, String)>,
}

impl<R: ListRecord> Default for ListOutcome<R> {
    fn default() -> Self {
        Self {
            rebuilds: Vec::new(),
            changed: false,
            rows_landed: false,
            toasts: Vec::new(),
        }
    }
}

impl<R: ListRecord> ListOutcome<R> {
    fn changed() -> Self {
        Self {
            changed: true,
            ..Self::default()
        }
    }
}

/// The rows a session captured, the quick search over them, and the tail.
///
/// An app builds one list at start and keeps it. [`restart`](Self::restart) begins a session and
/// [`end`](Self::end) closes it; nothing else resets the list, so a rebuild from an earlier
/// search or session never lands on a newer one:
///
/// ```
/// use common_gui_capture::list::{ListRecord, LiveList};
///
/// fn at_start<R: ListRecord>() -> LiveList<R> {
///     LiveList::new()
/// }
/// ```
///
/// There is no `Default`, because a fresh value brings a fresh generation counter that an old
/// rebuild could match:
///
/// ```compile_fail,E0277
/// use common_gui_capture::list::{ListRecord, LiveList};
///
/// fn swapped_in<R: ListRecord>() -> LiveList<R> {
///     Default::default()
/// }
/// ```
///
/// For the same reason the rows, the search, and the tail are read through accessors only:
///
/// ```compile_fail,E0616
/// use common_gui_capture::list::{ListRecord, LiveList, RowBuffer};
///
/// fn emptied<R: ListRecord>(list: &mut LiveList<R>) {
///     list.rows = RowBuffer::new();
/// }
/// ```
///
/// ```compile_fail,E0616
/// use common_gui_capture::list::{ListRecord, LiveList};
/// use common_gui_capture::search::SearchState;
///
/// fn unfiltered<R: ListRecord>(list: &mut LiveList<R>) {
///     list.search = SearchState::Off;
/// }
/// ```
///
/// ```compile_fail,E0616
/// use common_gui_capture::list::{ListRecord, LiveList, TailState};
///
/// fn at_the_bottom<R: ListRecord>(list: &mut LiveList<R>) {
///     list.tail = TailState::default();
/// }
/// ```
pub struct LiveList<R: ListRecord> {
    pub search_edit: TextEdit,
    pub search_regex: bool,
    pub search_error: Option<String>,
    rows: RowBuffer<R>,
    search: SearchState,
    tail: TailState,
    /// Shared with rebuilds in flight; never reset, so a result from an earlier search or
    /// session can never match the current generation.
    generation: Arc<AtomicU64>,
    /// Whether this session's first eviction is logged.
    eviction_noted: bool,
}

#[expect(
    clippy::new_without_default,
    reason = "a `Default` would hand out a fresh generation counter an old rebuild could match"
)]
impl<R: ListRecord> LiveList<R> {
    /// The list an app builds once, at start.
    pub fn new() -> Self {
        Self {
            search_edit: TextEdit::new(""),
            search_regex: false,
            search_error: None,
            rows: RowBuffer::new(),
            search: SearchState::Off,
            tail: TailState::default(),
            generation: Arc::new(AtomicU64::new(0)),
            eviction_noted: false,
        }
    }

    /// The counter rebuild requests carry, shared with the rebuilds in flight.
    pub fn generation(&self) -> &Arc<AtomicU64> {
        &self.generation
    }

    /// Starts over for a new session: everything but the generation goes back to empty, and the
    /// generation moves on, so no earlier rebuild lands. An app resets its inspector in the same
    /// step, as for [`end`](Self::end).
    pub fn restart(&mut self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        *self = Self {
            generation: Arc::clone(&self.generation),
            ..Self::new()
        };
    }

    /// The session ended: the rows, the quick search, and the tail go. An app resets its
    /// inspector in the same step, since the rows its selection came from are gone.
    pub fn end(&mut self, session: Option<u64>) {
        info!(
            session = ?session,
            rows_evicted = self.rows.dropped,
            "the read list closed with the session"
        );
        self.rows = RowBuffer::new();
        self.search_edit = TextEdit::new("");
        self.search_regex = false;
        self.search_error = None;
        self.clear_search();
        self.tail = TailState::default();
    }

    pub fn rows(&self) -> &RowBuffer<R> {
        &self.rows
    }

    pub fn search(&self) -> &SearchState {
        &self.search
    }

    pub fn tail(&self) -> &TailState {
        &self.tail
    }

    /// A captured record of `session`: it waits for the next flush.
    pub fn push(&mut self, record: R, session: Option<u64>) {
        let pushed = self.rows.push(Arc::new(record));
        if pushed.evicted_displayed > 0 {
            self.search.prune(self.rows.base_index());
        }
        if let Some(trigger) = pushed.trigger
            && !self.eviction_noted
        {
            self.eviction_noted = true;
            info!(
                session = ?session,
                trigger = trigger.as_str(),
                row_cap = ROW_CAP,
                bytes_cap_mib = ROW_BODY_BYTES_CAP / (1024 * 1024),
                "the read list is full; older rows now leave it"
            );
        }
    }

    /// The once-a-second refresh: the pill shows the count as of now. Returns whether anything
    /// shown changed.
    pub fn tick(&mut self) -> bool {
        if self.tail.shown_unseen == self.tail.unseen {
            return false;
        }
        self.tail.shown_unseen = self.tail.unseen;
        true
    }

    /// The list's visible rows changed: `end` is one past the last visible position of
    /// `count`. Returns whether the pill's visibility flipped.
    pub fn visible_rows(&mut self, end: usize, count: usize) -> bool {
        let before = self.tail.pill_shows();
        self.tail.rows_from_bottom = count.saturating_sub(end);
        if self.tail.rows_from_bottom == 0 {
            self.tail.reset_unseen();
        }
        before != self.tail.pill_shows()
    }

    /// How many rows the list shows: every displayed row, or the search's matches.
    pub fn len(&self) -> usize {
        match &self.search {
            SearchState::Off => self.rows.displayed().len(),
            SearchState::Active { visible, .. } => visible.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The row at list position `position`.
    pub fn row(&self, position: usize) -> Option<&RowSummary<R>> {
        match &self.search {
            SearchState::Off => self.rows.displayed().get(position),
            SearchState::Active { visible, .. } => self.rows.by_index(*visible.get(position)?),
        }
    }

    /// Moves arrived rows onto the screen and matches them against an active search.
    pub fn flush(&mut self) -> ListOutcome<R> {
        let moved = self.rows.flush();
        if moved == 0 {
            return ListOutcome::default();
        }
        let mut out = ListOutcome {
            rows_landed: true,
            ..ListOutcome::changed()
        };
        let displayed = self.rows.displayed();
        let arrived: Vec<&RowSummary<R>> = displayed.range(displayed.len() - moved..).collect();
        let counted = match &mut self.search {
            SearchState::Off => arrived.len(),
            SearchState::Active {
                rebuilding: Some(_),
                ..
            } => 0,
            SearchState::Active {
                last_good,
                visible,
                rebuilding: rebuilding @ None,
            } => {
                let bytes: usize = arrived.iter().map(|row| row.message.body().len()).sum();
                if bytes > UI_MATCH_BYTES {
                    let current = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
                    *rebuilding = Some(current);
                    out.rebuilds.push(RebuildRequest {
                        generation: Arc::clone(&self.generation),
                        current,
                        matcher: last_good.clone(),
                        rows: snapshot(&self.rows),
                        upto: self.rows.last_displayed(),
                        follow_up: false,
                    });
                    0
                } else {
                    let before = visible.len();
                    visible.extend(
                        arrived
                            .iter()
                            .filter(|row| last_good.matches(row.message.as_ref()))
                            .map(|row| row.index),
                    );
                    visible.len() - before
                }
            }
        };
        if self.tail.rows_from_bottom > 0 {
            self.tail.unseen += counted as u64;
        }
        trace!(
            moved,
            evicted = self.rows.dropped,
            matched = counted,
            "list flush"
        );
        out
    }

    /// The search field or its regex toggle changed. An invalid pattern only shows its error:
    /// the filter and any rebuild in flight stay as they were.
    pub fn search_edited(&mut self) -> ListOutcome<R> {
        let matcher = match Matcher::build(&self.search_edit.text, self.search_regex) {
            Err(error) => {
                self.search_error = Some(error);
                return ListOutcome::changed();
            }
            Ok(None) => {
                self.search_error = None;
                self.clear_search();
                return ListOutcome::changed();
            }
            Ok(Some(matcher)) => matcher,
        };
        self.search_error = None;
        let current = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let visible = match std::mem::take(&mut self.search) {
            SearchState::Active { visible, .. } => visible,
            SearchState::Off => {
                self.tail.reset_unseen();
                self.rows.epoch += 1;
                self.rows.displayed().iter().map(|row| row.index).collect()
            }
        };
        self.search = SearchState::Active {
            last_good: matcher.clone(),
            visible,
            rebuilding: Some(current),
        };
        ListOutcome {
            rebuilds: vec![RebuildRequest {
                generation: Arc::clone(&self.generation),
                current,
                matcher,
                rows: snapshot(&self.rows),
                upto: self.rows.last_displayed(),
                follow_up: false,
            }],
            ..ListOutcome::changed()
        }
    }

    /// Escape or a cleared field: the field empties and the list shows every row.
    pub fn search_cleared(&mut self) -> ListOutcome<R> {
        self.search_edit = TextEdit::new("");
        self.search_error = None;
        self.clear_search();
        ListOutcome::changed()
    }

    /// Turns the search off; a rebuild in flight then lands nowhere.
    fn clear_search(&mut self) {
        let was_active = match self.search {
            SearchState::Off => false,
            SearchState::Active { .. } => true,
        };
        self.search = SearchState::Off;
        if was_active {
            self.generation.fetch_add(1, Ordering::AcqRel);
            self.rows.epoch += 1;
            self.tail.reset_unseen();
        }
    }

    /// A rebuild's result came back.
    pub fn rebuilt(&mut self, rebuilt: Rebuilt) -> ListOutcome<R> {
        let generation = rebuilt.generation;
        let mode = rebuilt.matcher.mode();
        let (scanned, elapsed_ms) = (rebuilt.scanned, rebuilt.elapsed_ms);
        let current = self.generation.load(Ordering::Acquire);
        match self
            .search
            .land(rebuilt, current, &self.rows, &self.generation)
        {
            Landing::Dropped => {
                trace!(generation, "a stale quick search result was dropped");
                ListOutcome::default()
            }
            Landing::Landed => {
                debug!(
                    generation,
                    scanned,
                    elapsed_ms,
                    matches = self.len(),
                    mode,
                    "quick search rebuilt"
                );
                self.landed()
            }
            Landing::Failed(error) => {
                warn!(generation, error = %error, "quick search rebuild failed; showing all rows");
                ListOutcome {
                    toasts: vec![(
                        ToastKind::Danger,
                        "The filter stopped; the list shows every row".to_owned(),
                    )],
                    ..self.landed()
                }
            }
            Landing::FollowUp(request) => {
                debug!(
                    generation = request.current,
                    rows = request.rows.len(),
                    "quick search catching up with new rows"
                );
                ListOutcome {
                    rebuilds: vec![request],
                    ..self.landed()
                }
            }
        }
    }

    fn landed(&mut self) -> ListOutcome<R> {
        self.rows.epoch += 1;
        self.tail.reset_unseen();
        ListOutcome::changed()
    }

    /// The selection a press on the row keyed `row_key` makes; `None` when the row left the
    /// list.
    pub fn selection(&self, row_key: &str) -> Option<Selected<R>> {
        let row = self.rows.by_key(row_key);
        if row.is_none() {
            debug!(key = %row_key, "a pressed row is no longer in the list");
        }
        row.map(Selected::of)
    }

    /// The selection `step` makes from `current`: Up, Down, Home, or End in the list. With
    /// nothing selected, Up and Down select the newest row.
    pub fn step(&self, step: Step, current: Option<&Selected<R>>) -> Option<Selected<R>> {
        let position = position_of(self, current);
        let target = step_target(step, position, self.len())?;
        self.row(target).map(Selected::of)
    }
}

impl<R: ListRecord> RowSource<R> for LiveList<R> {
    fn count(&self) -> usize {
        self.len()
    }

    fn row(&self, position: usize) -> Option<&RowSummary<R>> {
        Self::row(self, position)
    }

    fn epoch(&self) -> u64 {
        self.rows.epoch
    }
}

/// The list position of `selected` in `rows`.
pub fn position_of<R: ListRecord>(
    rows: &dyn RowSource<R>,
    selected: Option<&Selected<R>>,
) -> Option<usize> {
    let selected = selected?;
    (0..rows.count()).find(|position| {
        rows.row(*position)
            .is_some_and(|row| row.key_str == selected.key_str)
    })
}

/// Where `step` moves the selection at `position` in a list of `len` rows; `None` for an empty
/// list. With nothing selected, Up and Down go to the last row.
pub fn step_target(step: Step, position: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (step, position) {
        (Step::First, _) => 0,
        (Step::Last, _) | (Step::Up | Step::Down, None) => last,
        (Step::Up, Some(position)) => position.saturating_sub(1),
        (Step::Down, Some(position)) => (position + 1).min(last),
    })
}

#[cfg(test)]
mod tests;
