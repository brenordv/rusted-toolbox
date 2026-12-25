//! The quick-search bar over a live list, and the caption saying older rows left it.

use crate::list::{ListRecord, LiveList};
use crate::search::SearchState;
use common_gui_rune::parts;
use common_gui_rune::tokens::{SEARCH_WIDTH, SPACE_LG, SPACE_SM};
use common_utils::string_utils::{error_preview, format_thousands};
use rune::{El, Key, Tx, col, row, spacer};
use rune_kit::{Button, ButtonVariant, Kit, TextInput};

/// The quick-search field's key; an app's `mod+f` focuses it.
pub const SEARCH_KEY: &str = "quick-search";

/// The live list in the app state `S`, named by a zero-sized type, with the inputs the bar
/// sends.
pub trait LiveListSlot<S: 'static, R: ListRecord>: 'static {
    /// Whether the bar takes more lines when it needs them: the error of a pattern that does not
    /// compile shows under the field, and the count of matching rows goes there when the pane is
    /// too narrow for it. A bar that does not wrap is one line, cut at the pane's edge.
    const WRAPS: bool = false;

    fn list(s: &S) -> &LiveList<R>;

    fn list_mut(s: &mut S) -> &mut LiveList<R>;

    /// The query or the regex toggle changed.
    fn edited(s: &mut S);

    /// Escape in the field.
    fn cleared(s: &mut S);
}

/// The search field, its regex toggle, the error of a pattern that does not compile, and how
/// many rows match. Down in the field moves focus to `list_focus_key`.
pub fn search_bar<S: 'static, R: ListRecord, F: LiveListSlot<S, R>>(
    s: &S,
    k: &Kit,
    list_focus_key: &'static str,
) -> El {
    let list = F::list(s);
    let regex = Button::new(".*")
        .variant(if list.search_regex {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Ghost
        })
        .on_press(|s: &mut S| {
            let list = F::list_mut(s);
            list.search_regex = !list.search_regex;
            F::edited(s);
        })
        .build(k)
        .key("search-regex")
        .label("Regular expression")
        .help("Regular expression");
    let field = TextInput::new(&list.search_edit)
        .leading_icon(k.glyph.search)
        .placeholder("Filter rows")
        .label("Filter rows")
        .width(Some(SEARCH_WIDTH))
        .invalid(list.search_error.is_some())
        .on_edit(|s: &mut S| &mut F::list_mut(s).search_edit)
        .on_change(|s: &mut S, _: &mut Tx| F::edited(s))
        .on_key(move |s: &mut S, key, tx: &mut Tx| match key.key {
            Key::Escape => {
                F::cleared(s);
                true
            }
            Key::Down => {
                tx.focus(list_focus_key, true);
                true
            }
            // `Key` gains variants over time; other keys go on to the field and the window.
            _ => false,
        })
        .build(k)
        .key(SEARCH_KEY);
    let mut bar = row()
        .key("list-toolbar")
        .w_full()
        .gap(SPACE_SM)
        .center_y()
        .px(SPACE_LG)
        .py(SPACE_SM)
        .child(field)
        .child(regex);
    let error = list
        .search_error
        .as_ref()
        .map(|error| error_preview(error).shown);
    if F::WRAPS {
        bar = bar.flex_wrap();
    } else if let Some(error) = &error {
        bar = bar.child(parts::caption(k, error));
    }
    bar = bar.child(spacer());
    match list.search() {
        SearchState::Off => {}
        SearchState::Active { visible, .. } => {
            bar = bar.child(parts::live_numbers(
                k,
                &format!(
                    "{} of {}",
                    format_thousands(visible.len() as u64),
                    format_thousands(list.rows().displayed().len() as u64)
                ),
            ));
        }
    }
    if !F::WRAPS {
        return bar;
    }
    let mut bar_and_error = col().w_full().child(bar);
    if let Some(error) = &error {
        bar_and_error = bar_and_error.child(parts::issue(k, error).px(SPACE_LG).pb(SPACE_SM));
    }
    bar_and_error
}

/// The caption saying how many of the newest rows the list still shows, or none while no row
/// left it.
pub fn evicted_caption<R: ListRecord>(k: &Kit, list: &LiveList<R>) -> Option<El> {
    if list.rows().dropped() == 0 {
        return None;
    }
    Some(
        parts::caption(
            k,
            &format!(
                "Showing the latest {}. Older messages are in the archive.",
                format_thousands(list.rows().displayed().len() as u64)
            ),
        )
        .px(SPACE_LG)
        .py(SPACE_SM),
    )
}

#[cfg(test)]
mod tests;
