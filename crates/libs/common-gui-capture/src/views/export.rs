//! An archive search section: the results in a message list with their footer, the search
//! sidebar, and the floating bar that exports every match.

mod bar;
mod sidebar;

pub use bar::{BULK_METADATA_KEY, CONDENSE_KEY, LOCAL_TIME_KEY, SKIP_EXPORTED_KEY, bulk_bar};
pub use sidebar::{FORM_SCROLL_KEY, export_sidebar, search_on_return};

use self::bar::BAR_KEY;
use super::inspector::InspectorHost;
use super::list::{ListSpec, message_list_with_room};
use crate::archive::{ArchiveInput, ArchiveState, More, Results};
use crate::list::ListRecord;
use common_capture_store::paths::DataPaths;
use common_gui_rune::notices::{NoticeHost, NoticeInput, details_button};
use common_gui_rune::scroll::ScrollMemory;
use common_gui_rune::tokens::{SPACE_LG, SPACE_SM};
use common_gui_rune::{icons, parts};
use common_utils::string_utils::{error_preview, format_thousands};
use rune::{Cx, El, Tx, col, row, spacer};
use rune_kit::{Button, ButtonVariant, Kit, Spinner};

/// An app state with an archive search section.
pub trait ArchiveHost<R: ListRecord>: InspectorHost<R> + NoticeHost {
    /// The section the archive's list and inspector belong to.
    fn export_section(&self) -> Self::Section;

    fn archive(&self) -> &ArchiveState<R>;

    fn archive_mut(&mut self) -> &mut ArchiveState<R>;

    /// Applies `input` to the archive and runs what it asks for.
    fn archive_input(&mut self, input: ArchiveInput<R>);

    /// The current data folder, which holds the export folder until the user picks another.
    fn data_paths(&self) -> DataPaths;

    /// Whether the app writes a log file, which then names every file an export could not write.
    fn logs_to_file(&self) -> bool;

    /// Where the search form's viewport, keyed [`FORM_SCROLL_KEY`], writes how far it is
    /// scrolled, for an app that puts the form back there when the section returns.
    fn search_scroll(&self) -> Option<&ScrollMemory> {
        None
    }
}

/// The section's tool-specific sentences.
#[derive(Clone, Copy, Debug)]
pub struct ArchiveWords {
    /// The line under the sidebar's header: what a search can look for.
    pub sidebar_caption: &'static str,
    /// The line of the empty state before a search: what to do first.
    pub empty_body: &'static str,
}

/// The section's content area. `list` is the results list's own spec: one that does not follow
/// its tail, since a list that did would ask for page after page.
pub fn export_content<S: ArchiveHost<R>, R: ListRecord>(
    s: &S,
    cx: &Cx<S>,
    k: &Kit,
    dark: bool,
    layer: &mut Vec<El>,
    list: &'static ListSpec<R>,
    words: &ArchiveWords,
) -> El {
    let area = match &s.archive().results {
        Results::NotSearched => parts::empty_state(
            k,
            "export-empty",
            &icons::ARCHIVE,
            "Search the archive",
            words.empty_body,
            None,
        ),
        Results::Loading { .. } => parts::empty_state_with_note(
            k,
            "export-searching",
            &icons::ARCHIVE,
            "Searching the archive",
            "Matching messages appear here.",
            Some(Spinner::new().build(k)),
            None,
        ),
        Results::Unavailable { error, .. } => {
            let preview = error_preview(error);
            parts::empty_state_with_note(
                k,
                "export-unavailable",
                &icons::ARCHIVE,
                UNAVAILABLE_TITLE,
                &preview.shown,
                preview.cut.then(|| {
                    details_button(k, "archive-error-details", open_archive_error::<S, R>)
                }),
                None,
            )
        }
        Results::Shown { rows, more, .. } if rows.is_empty() => match more {
            More::End | More::Capped => parts::empty_state(
                k,
                "export-no-matches",
                &icons::ARCHIVE,
                "No matches",
                "Nothing in the archive matches this search.",
                None,
            ),
            More::Ready(_) | More::Loading(_) | More::Failed { .. } => {
                results(s, cx, k, dark, rows.len(), more, list)
            }
        },
        Results::Shown { rows, more, .. } => results(s, cx, k, dark, rows.len(), more, list),
    };
    let mut content = col()
        .key("export-content")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(area);
    if let Some(bar) = bulk_bar(s, k, layer) {
        content = content.child(
            row()
                .pin(Some(0.0), None, Some(0.0), Some(SPACE_LG))
                .px(SPACE_LG)
                .center()
                .child(bar),
        );
    }
    content
}

/// The height the bar takes at the area's end, its margin included, as it was last laid out.
fn bar_room<S>(cx: &Cx<S>) -> f32 {
    cx.layout_with(BAR_KEY, |rect| rect[3] + SPACE_LG)
        .unwrap_or(0.0)
}

const UNAVAILABLE_TITLE: &str = "Couldn't search the archive";

/// Opens the whole archive error; nothing once the results moved on.
fn open_archive_error<S: ArchiveHost<R>, R: ListRecord>(s: &mut S, _: &mut Tx) {
    let error = match &s.archive().results {
        Results::Unavailable { error, .. } => error.clone(),
        Results::NotSearched | Results::Loading { .. } | Results::Shown { .. } => return,
    };
    show_details(s, UNAVAILABLE_TITLE, error);
}

fn show_details<S: NoticeHost>(s: &mut S, title: &str, text: String) {
    s.notice(NoticeInput::ShowDetails {
        title: title.to_owned(),
        text,
        toast: None,
    });
}

fn results<S: ArchiveHost<R>, R: ListRecord>(
    s: &S,
    cx: &Cx<S>,
    k: &Kit,
    dark: bool,
    rows: usize,
    more: &More,
    list: &'static ListSpec<R>,
) -> El {
    let count = format_thousands(rows as u64);
    let line = match more {
        More::End if rows == 1 => "1 match".to_owned(),
        More::End => format!("{count} matches"),
        More::Ready(_) | More::Loading(_) | More::Failed { .. } | More::Capped => {
            format!("{count} loaded")
        }
    };
    let toolbar = row()
        .key("export-toolbar")
        .w_full()
        .center_y()
        .px(SPACE_LG)
        .py(SPACE_SM)
        .child(parts::live_numbers(k, &line))
        .child(spacer());
    col()
        .key("export-results")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(toolbar)
        .child(parts::hairline(k))
        .child(message_list_with_room(
            s,
            cx,
            dark,
            s.export_section(),
            list,
            footer::<S, R>(k, rows, more),
            bar_room(cx),
        ))
}

/// What follows the rows: a spinner while the next page loads, its error with Retry, or the
/// cap's note.
fn footer<S: ArchiveHost<R>, R: ListRecord>(k: &Kit, count: usize, more: &More) -> Option<El> {
    let line = row()
        .key("results-footer")
        .w_full()
        .gap(SPACE_SM)
        .center()
        .px(SPACE_LG)
        .py(SPACE_LG);
    match more {
        More::Loading(_) => Some(line.child(Spinner::new().build(k))),
        More::Failed { .. } => Some(
            line.child(parts::caption(k, "Couldn't load more results"))
                .child(
                    Button::new("Retry")
                        .variant(ButtonVariant::Ghost)
                        .on_press(|s: &mut S| s.archive_input(ArchiveInput::RetryPage))
                        .build(k)
                        .key("retry-page"),
                ),
        ),
        More::Capped => Some(line.child(parts::caption(
            k,
            &format!(
                "Showing the first {} matches. Narrow the search or export them all.",
                format_thousands(count as u64)
            ),
        ))),
        More::Ready(_) | More::End => None,
    }
}

#[cfg(test)]
mod tests;
