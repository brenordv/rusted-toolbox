//! The message list: a virtualized list over a section's rows, with the columns its app gives.
//! A list can follow its tail, with a pill that brings the newest rows back into view, or stay a
//! plain scroll with a footer after its rows.

use super::whole_text_tooltip;
use crate::inspector::{FeedbackKind, InspectorState};
use crate::list::{ListRecord, RowSource, RowSummary, Step, TailState};
use chrono::{DateTime, Utc};
use common_gui_rune::parts;
use common_gui_rune::scroll::ScrollMemory;
use common_gui_rune::tokens::{
    COLUMN_SIZE, COLUMN_TIME, EDGE_FADE, LIST_HEADER_HEIGHT, LIST_ROW_HEIGHT, SELECTION_INSET,
    SPACE_LG,
};
use common_utils::string_utils::{format_bytes_to_string, format_thousands};
use rune::{Cx, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Transition, Tx, col, el, row};
use rune_kit::{Kit, ScrollBar};
use std::borrow::Cow;
use std::fmt::Debug;

/// A column's width, with its cells' own `SPACE_SM` padding on each side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColumnWidth {
    Fixed(f32),
    /// A share of what the fixed columns leave, by weight, never under `min`.
    Grow {
        weight: f32,
        min: f32,
    },
    /// As `Grow` in a list wide enough for the least width of every column; a narrower list does
    /// not show the column.
    GrowOrHide {
        weight: f32,
        min: f32,
    },
}

impl ColumnWidth {
    fn least(self) -> f32 {
        match self {
            ColumnWidth::Fixed(width) => width,
            ColumnWidth::Grow { min, .. } | ColumnWidth::GrowOrHide { min, .. } => min,
        }
    }

    /// Whether the column shows in a list that is `roomy`: wide enough for every column.
    fn shows(self, roomy: bool) -> bool {
        match self {
            ColumnWidth::Fixed(_) | ColumnWidth::Grow { .. } => true,
            ColumnWidth::GrowOrHide { .. } => roomy,
        }
    }
}

/// A list icon: a Lucide icon from `common_gui_rune::icons`, or the tool's own.
pub type IconRef = &'static rune::Icon;

/// How a text cell that does not fit is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// The end goes.
    End,
    /// The middle goes, so both ends stay in view; the value is then the cell's tooltip.
    Middle,
}

/// What one cell draws.
pub enum Cell {
    Text {
        text: String,
        cut: Cut,
    },
    /// One 16 pt icon, centered, or nothing.
    Icon(Option<IconRef>),
    /// The row's [`preview`](RowSummary::preview), cut at its end.
    Preview,
}

/// What a column's header draws.
pub enum ColumnHeader {
    Text(&'static str),
    /// One muted 16 pt icon, centered as [`Cell::Icon`] is; `name` is its accessible name and
    /// its tooltip.
    Icon {
        icon: IconRef,
        name: &'static str,
    },
}

/// One column of a list.
pub struct Column<R> {
    pub header: ColumnHeader,
    pub width: ColumnWidth,
    pub cell: fn(&R) -> Cell,
}

/// The time column: when each record was sent or received, as its capture rules read it, in UTC.
pub const fn time_column<R: ListRecord>(header: &'static str) -> Column<R> {
    Column {
        header: ColumnHeader::Text(header),
        width: ColumnWidth::Fixed(COLUMN_TIME),
        cell: time_cell::<R>,
    }
}

/// The Size column of a tool whose body is the whole payload: the body's size in bytes. A tool
/// whose body can differ from the payload builds its own with [`size_text`].
pub const fn size_column<R: ListRecord>() -> Column<R> {
    Column {
        header: ColumnHeader::Text("Size"),
        width: ColumnWidth::Fixed(COLUMN_SIZE),
        cell: size_cell::<R>,
    }
}

/// The Preview column: the start of each body, `weight` of what the fixed columns leave. A list
/// too narrow to give it `min` beside the other columns does not show it.
pub const fn preview_column<R: ListRecord>(weight: f32, min: f32) -> Column<R> {
    Column {
        header: ColumnHeader::Text("Preview"),
        width: ColumnWidth::GrowOrHide { weight, min },
        cell: preview_cell::<R>,
    }
}

fn time_cell<R: ListRecord>(record: &R) -> Cell {
    end_cut(time_text(record.filter_time()))
}

fn size_cell<R: ListRecord>(record: &R) -> Cell {
    end_cut(size_text(record.body().len()))
}

fn preview_cell<R: ListRecord>(_: &R) -> Cell {
    Cell::Preview
}

fn end_cut(text: String) -> Cell {
    Cell::Text {
        text,
        cut: Cut::End,
    }
}

/// `at` as the time column shows it, for a row label that names the same time.
pub fn time_text(at: Option<DateTime<Utc>>) -> String {
    at.map_or("--".to_owned(), |at| at.format("%H:%M:%S%.3f").to_string())
}

/// `bytes` as every Size column shows it.
pub fn size_text(bytes: usize) -> String {
    format_bytes_to_string(bytes as u64)
}

/// One list of an app, held in a `static`. The lists of one app share their columns and their
/// row labels and differ in their keys and in whether they follow their tail.
pub struct ListSpec<R: 'static> {
    pub columns: &'static [Column<R>],
    /// The key of the element holding the rows.
    pub rows_key: &'static str,
    /// The scroll viewport's key; scroll requests name it.
    pub scroll_key: &'static str,
    /// The focusable list's key.
    pub focus_key: &'static str,
    /// Whether the list keeps its newest row in view and shows the "N new" pill once the user
    /// scrolls away from it.
    pub follow_tail: bool,
    /// The accessible label of one row.
    pub row_label: fn(&RowSummary<R>) -> String,
}

/// An app state with message lists, one per section.
pub trait ListHost<R: ListRecord>: Sized + 'static {
    type Section: Copy + Eq + Debug + 'static;

    fn rows(&self, section: Self::Section) -> &dyn RowSource<R>;

    fn inspector(&self, section: Self::Section) -> &InspectorState<R>;

    /// Where `section`'s viewport sits, for a list that follows its tail.
    fn tail(&self, section: Self::Section) -> Option<&TailState>;

    fn kit(&self, dark: bool) -> &Kit;

    /// Selects the row keyed `row_key`, as a press on it asks.
    fn select(&mut self, section: Self::Section, row_key: String);

    fn step(&mut self, section: Self::Section, step: Step);

    fn clear_selection(&mut self, section: Self::Section);

    /// Where `section`'s viewport writes how far it is scrolled, for an app that puts the list
    /// back there when the section returns.
    fn list_scroll(&self, _section: Self::Section) -> Option<&ScrollMemory> {
        None
    }

    /// `end` is one past the last visible row; returns whether anything shown changed.
    fn visible_rows(&mut self, section: Self::Section, end: usize) -> bool;

    /// The selected message's body or JSON reached the clipboard.
    fn copied(&mut self, section: Self::Section, kind: FeedbackKind);
}

/// `section`'s list as `spec` describes it, with `footer` after its rows.
pub fn message_list<S: ListHost<R>, R: ListRecord>(
    s: &S,
    cx: &Cx<S>,
    dark: bool,
    section: S::Section,
    spec: &'static ListSpec<R>,
    footer: Option<El>,
) -> El {
    message_list_with_room(s, cx, dark, section, spec, footer, 0.0)
}

/// [`message_list`] with `room` points left empty under `footer`, which can then scroll clear of an
/// overlay that floats over the list's end. A list with no footer leaves no room.
pub(super) fn message_list_with_room<S: ListHost<R>, R: ListRecord>(
    s: &S,
    cx: &Cx<S>,
    dark: bool,
    section: S::Section,
    spec: &'static ListSpec<R>,
    footer: Option<El>,
    room: f32,
) -> El {
    let k = s.kit(dark);
    let least = 2.0 * SELECTION_INSET
        + spec
            .columns
            .iter()
            .map(|column| column.width.least())
            .sum::<f32>();
    // The view runs again only when the answer changes, not on each point of a resize. A list not
    // laid out yet counts as wide; its own width answers before the first frame shows.
    let roomy = cx
        .layout_with(spec.focus_key, move |[_, _, width, _]| width >= least)
        .unwrap_or(true);
    let header = row()
        .key("list-header")
        .w_full()
        .h(LIST_HEADER_HEIGHT)
        .center_y()
        .px(SELECTION_INSET)
        .children(
            shown_columns(spec, roomy)
                .map(|column| header_cell(k, column))
                .collect::<Vec<_>>(),
        );

    let source = s.rows(section);
    let rows = col()
        .key(spec.rows_key)
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            source.count(),
            LIST_ROW_HEIGHT,
            move |s: &S, i| match s.rows(section).row(i) {
                Some(row) => Cow::Borrowed(row.key_str.as_str()),
                None => Cow::Owned(format!("gone-{i}")),
            },
            move |s: &S, i| list_row(s, dark, section, spec, roomy, s.rows(section).row(i)),
        )
        .virtual_rows_version(source.epoch())
        .on_visible_rows(move |s: &mut S, range| s.visible_rows(section, range.end));
    let mut viewport = col()
        .key(spec.scroll_key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: spec.follow_tail,
        })
        .scroll_edge_fade(EDGE_FADE)
        .child(rows);
    if let Some(footer) = footer {
        // The viewport scrolls to the end of its children's boxes, so the room is padding inside
        // the last one: the viewport's own padding and a child's margin do not scroll.
        viewport = viewport.child(col().w_full().pb(room).child(footer));
    }
    if let Some(scroll) = s.list_scroll(section) {
        viewport = scroll.watch(viewport);
    }
    let viewport = viewport.scroll_bar(k);

    let mut list = col()
        .key(spec.focus_key)
        .role("list")
        .label("Messages")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .focusable(true)
        .on_key(move |s: &mut S, key: &KeyEvent, tx: &mut Tx| list_key(s, key, tx, section, spec))
        .child(header)
        .child(parts::hairline(k))
        .child(viewport);
    if spec.follow_tail
        && let Some(tail) = s.tail(section).filter(|tail| tail.pill_shows())
    {
        list = list.child(new_messages_pill::<S>(k, tail, spec.scroll_key));
    }
    list
}

/// The pill over a list's end saying how many rows arrived out of view; a press scrolls the
/// viewport keyed `scroll_key` to its newest row.
fn new_messages_pill<S: 'static>(k: &Kit, tail: &TailState, scroll_key: &'static str) -> El {
    let label = format!("↓ {} new", format_thousands(tail.shown_unseen));
    row()
        .pin(Some(0.0), None, Some(0.0), Some(SPACE_LG))
        .center()
        .child(
            parts::floating_pill(k, "new-messages", &label)
                .role("button")
                .label(label.clone())
                .on_press(move |_: &mut S, tx: &mut Tx| tx.scroll_to_bottom(scroll_key)),
        )
}

/// `content` in the frame of a cell `width` wide.
fn framed(content: El, width: ColumnWidth) -> El {
    match width {
        ColumnWidth::Fixed(width) => parts::list_frame(content, Some(width)),
        ColumnWidth::Grow { weight, min } => growing(content, weight, min),
        // The other columns take the room of a hidden one at once, so a cell that faded out
        // would draw over them.
        ColumnWidth::GrowOrHide { weight, min } => {
            growing(content, weight, min).transition(Transition::none())
        }
    }
}

/// A cell that wraps its frame, because the frame's padding would count as width the cell has
/// before the weights share the rest.
fn growing(content: El, weight: f32, min: f32) -> El {
    row()
        .grow(weight)
        .min_w(min)
        .center_y()
        .child(parts::list_frame(content, None))
}

/// An icon in the middle of its cell.
fn centered(icon: El) -> El {
    row().grow(1.0).center().child(icon)
}

fn header_cell<R>(k: &Kit, column: &Column<R>) -> El {
    match column.header {
        ColumnHeader::Text(label) => framed(parts::column_label(k, label), column.width),
        ColumnHeader::Icon { icon, name } => {
            framed(centered(parts::small_icon(k, icon)), column.width)
                .role("img")
                .label(name)
                .help(name)
        }
    }
}

/// The columns `spec`'s header and rows both show in a list that is `roomy` or not.
fn shown_columns<R>(
    spec: &'static ListSpec<R>,
    roomy: bool,
) -> impl Iterator<Item = &'static Column<R>> {
    spec.columns
        .iter()
        .filter(move |column| column.width.shows(roomy))
}

fn list_row<S: ListHost<R>, R: ListRecord>(
    s: &S,
    dark: bool,
    section: S::Section,
    spec: &'static ListSpec<R>,
    roomy: bool,
    summary: Option<&RowSummary<R>>,
) -> El {
    let k = s.kit(dark);
    let Some(summary) = summary else {
        return row().h(LIST_ROW_HEIGHT);
    };
    let selected = s
        .inspector(section)
        .selected
        .as_ref()
        .is_some_and(|selected| selected.key_str == summary.key_str);
    let cells = shown_columns(spec, roomy)
        .map(|column| {
            framed(
                cell_content(
                    k,
                    (column.cell)(&summary.message),
                    &summary.preview,
                    selected,
                ),
                column.width,
            )
        })
        .collect();
    let key_str = summary.key_str.clone();
    parts::list_row(k, cells, selected)
        .role("listitem")
        .label((spec.row_label)(summary))
        .on_press(move |s: &mut S| s.select(section, key_str.clone()))
}

fn cell_content(k: &Kit, cell: Cell, preview: &str, selected: bool) -> El {
    match cell {
        Cell::Text {
            text,
            cut: Cut::End,
        } => parts::list_text(k, &text, selected).truncate(),
        Cell::Text {
            text,
            cut: Cut::Middle,
        } => parts::list_text(k, &text, selected)
            .truncate_middle()
            .help_when_truncated(whole_text_tooltip(&text)),
        Cell::Icon(Some(icon)) => centered(parts::list_icon(k, icon, selected)),
        Cell::Icon(None) => el(),
        Cell::Preview => parts::list_text(k, preview, selected).truncate(),
    }
}

/// Keys while the list has focus. `Key` gains variants over time, so keys the list does not
/// use are declined and go on to the window's handler.
fn list_key<S: ListHost<R>, R: ListRecord>(
    s: &mut S,
    key: &KeyEvent,
    tx: &mut Tx,
    section: S::Section,
    spec: &'static ListSpec<R>,
) -> bool {
    if key.is_command('c') {
        return copy_selected_body(s, tx, section);
    }
    let has_selection = s.inspector(section).selected.is_some();
    match key.key {
        Key::Up => s.step(section, Step::Up),
        Key::Down => s.step(section, Step::Down),
        Key::Home => s.step(section, Step::First),
        Key::End => s.step(section, Step::Last),
        Key::Escape if has_selection => s.clear_selection(section),
        _ => return false,
    }
    if let Some(selected) = &s.inspector(section).selected {
        tx.scroll_into_view_in(spec.scroll_key, selected.key_str.clone());
    }
    true
}

/// Copies `section`'s selected message's whole body; false when nothing is selected.
pub(super) fn copy_selected_body<S: ListHost<R>, R: ListRecord>(
    s: &mut S,
    tx: &mut Tx,
    section: S::Section,
) -> bool {
    let Some(selected) = &s.inspector(section).selected else {
        return false;
    };
    tx.copy(selected.message.body().to_owned());
    s.copied(section, FeedbackKind::CopiedBody);
    true
}

#[cfg(test)]
mod tests;
