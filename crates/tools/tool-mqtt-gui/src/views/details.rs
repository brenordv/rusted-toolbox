//! What the window calls the connection's error, and the error details sheet on the whole of it.

use crate::state::{AppState, ConnectionState, FailureStage};
use common_gui_rune::notices::{NoticeHost, NoticeInput};

/// The title over an error the session still retries.
pub const RETRYING_TITLE: &str = "Can't reach the broker yet";

/// How the window names a failure of `stage`.
pub fn failure_title(stage: FailureStage) -> &'static str {
    match stage {
        FailureStage::Starting => "Connection failed",
        FailureStage::Run => "The session stopped",
    }
}

/// The error the connection shows now, with its title: a failure, or the latest error of a
/// connect the session retries.
pub fn shown_error(connection: &ConnectionState) -> Option<(&'static str, &str)> {
    match connection {
        ConnectionState::Failed(failure) => Some((failure_title(failure.stage), &failure.text)),
        ConnectionState::Connecting { retry_error, .. } => {
            retry_error.as_deref().map(|error| (RETRYING_TITLE, error))
        }
        ConnectionState::Disconnected
        | ConnectionState::Connected { .. }
        | ConnectionState::Stopping { .. } => None,
    }
}

/// Opens the details of the error the connection shows; false (and nothing opens) when the
/// connection moved on.
pub fn open_error(s: &mut AppState) -> bool {
    let Some((title, text)) = shown_error(&s.connection) else {
        return false;
    };
    let (title, text) = (title.to_owned(), text.to_owned());
    s.notice(NoticeInput::ShowDetails {
        title,
        text,
        toast: None,
    });
    true
}
