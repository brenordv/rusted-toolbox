//! The openers of the error details modal for the failures more than one surface shows.

use crate::state::{AppState, ConnectionState, FailureStage};
use common_gui_rune::notices::{NoticeHost, NoticeInput};

/// The key of the Read empty state's View details for the connection's failure.
pub const FAILURE_KEY: &str = "failure-details";

/// Opens the details modal on `text` under `title`.
pub fn show(s: &mut AppState, title: &str, text: &str) {
    s.notice(NoticeInput::ShowDetails {
        title: title.to_owned(),
        text: text.to_owned(),
        toast: None,
    });
}

/// How the window names a failure of `stage`.
pub fn failure_title(stage: FailureStage) -> &'static str {
    match stage {
        FailureStage::Starting => "Couldn't connect",
        FailureStage::Run => "The session failed",
    }
}

/// Opens the details of the connection's failure; false (and nothing opens) when the connection
/// moved on.
pub fn open_failure(s: &mut AppState) -> bool {
    let (title, text) = match &s.connection {
        ConnectionState::Failed(failure) => (failure_title(failure.stage), failure.text.clone()),
        ConnectionState::Disconnected
        | ConnectionState::Connecting { .. }
        | ConnectionState::Connected { .. }
        | ConnectionState::Stopping { .. } => return false,
    };
    show(s, title, &text);
    true
}
