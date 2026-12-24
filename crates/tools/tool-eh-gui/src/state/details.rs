//! Failure text in place and in full: the preview every surface shows, and the error details
//! modal that shows and copies the whole text.

use super::AppState;
use common_gui_rune::notices::ErrorDetails;
pub use common_utils::string_utils::{ERROR_PREVIEW_CHARS, ErrorPreview, error_preview};

impl AppState {
    /// The error details modal's content while it is open.
    pub fn details(&self) -> Option<&ErrorDetails> {
        self.notices.details()
    }
}

#[cfg(test)]
mod tests;
