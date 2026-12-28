//! The window parts capture tools draw the same way, each generic over the app's state through a
//! trait and over what differs between tools through a words struct or a `static` spec.

pub mod compose;
pub mod connect;
pub mod export;
pub mod inspector;
pub mod list;
pub mod pill;
pub mod profiles;
pub mod rules;
pub mod search;
#[cfg(test)]
pub(crate) mod test_support;

use common_gui_rune::text::breakable;
use common_gui_rune::tokens::TOOLTIP_MAX_CHARS;
use common_utils::string_utils::display_line;
use std::path::Path;

/// `path` as [`display_line`] shows it: on one line, with nothing that could reorder or hide it.
pub fn display_path(path: &Path) -> String {
    display_line(path.display().to_string().chars())
}

/// `text` ending as a sentence, so another one can follow it.
pub fn ended_sentence(text: &str) -> String {
    if text.ends_with(['.', '!', '?', '…']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}

/// The tooltip of a `value` the layout cut: the whole value, or its first
/// [`TOOLTIP_MAX_CHARS`] characters with the last one an ellipsis, able to wrap anywhere.
pub fn whole_text_tooltip(value: &str) -> String {
    if value.chars().count() <= TOOLTIP_MAX_CHARS {
        return breakable(value);
    }
    let start: String = value.chars().take(TOOLTIP_MAX_CHARS - 1).collect();
    breakable(&format!("{start}…"))
}

#[cfg(test)]
mod tests;
