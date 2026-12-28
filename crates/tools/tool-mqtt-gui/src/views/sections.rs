//! The Read content area and the sidebar. While a session is connected the area is the live list;
//! otherwise it shows the empty state its connection state calls for. The still-finishing notice
//! takes its place whatever the connection state.

use super::{details, read};
use crate::app::dispatch;
use crate::state::{
    AppState, ConnectionState, Failure, FailureStage, Input, Job, Section, still_finishing_text,
};
use common_gui_rune::notices::details_button;
use common_gui_rune::{icons, parts};
use common_utils::string_utils::error_preview;
use rune::{El, LiveRegion, Tx, col};
use rune_kit::{Button, ButtonVariant, Kit};

/// The content area of the open section.
pub fn content(s: &AppState, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    match s.section {
        Section::Read => col()
            .key("read")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(read_area(s, k, dark, layer)),
    }
}

/// The sidebar of the open section.
pub fn sidebar(s: &AppState, k: &Kit, layer: &mut Vec<El>) -> El {
    match s.section {
        Section::Read => read::rules::sidebar(s, k, layer),
    }
}

fn connect_button(k: &Kit) -> El {
    Button::new("Connect")
        .variant(ButtonVariant::Submit)
        .on_press(|s: &mut AppState| dispatch(s, Input::OpenSheet))
        .build(k)
        .key("empty-connect")
}

/// The notice of a window that reopened because `waited` ran past the close's bound, with
/// Force quit.
fn still_finishing(k: &Kit, waited: &[Job]) -> El {
    parts::empty_state(
        k,
        "still-finishing",
        &icons::ARCHIVE,
        "Still finishing",
        &still_finishing_text(waited),
        Some(
            Button::new("Force quit")
                .variant(ButtonVariant::Danger)
                .on_press(|s: &mut AppState| dispatch(s, Input::ForceQuit))
                .build(k)
                .key("force-quit"),
        ),
    )
}

fn read_area(s: &AppState, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    if let Some(waited) = s.waited() {
        return still_finishing(k, waited);
    }
    match &s.connection {
        ConnectionState::Disconnected => parts::empty_state(
            k,
            "not-connected",
            &icons::ANTENNA,
            "Not connected",
            "Connect to an MQTT broker to start reading.",
            Some(connect_button(k)),
        ),
        ConnectionState::Connecting {
            retry_error: None, ..
        } => parts::empty_state(
            k,
            "connecting",
            &icons::ANTENNA,
            "Connecting",
            "Opening the archive and connecting to the broker.",
            None,
        ),
        ConnectionState::Connecting {
            retry_error: Some(error),
            ..
        } => retrying(k, error),
        ConnectionState::Connected { subscription, .. } => {
            read::content(s, k, dark, *subscription, layer)
        }
        ConnectionState::Stopping { .. } => parts::empty_state(
            k,
            "finishing",
            &icons::ARCHIVE,
            "Finishing the session",
            "Writing the last message files.",
            None,
        ),
        ConnectionState::Failed(failure) => failed(k, failure),
    }
}

/// The empty state of a connect the session retries: a status in a polite live region named by
/// the error, so it is announced again only when the error changes.
fn retrying(k: &Kit, error: &str) -> El {
    let preview = error_preview(error);
    let body = format!(
        "{} Still trying; Disconnect to stop.",
        sentence(&preview.shown)
    );
    parts::empty_state_with_note(
        k,
        "retrying",
        &icons::ANTENNA,
        details::RETRYING_TITLE,
        &body,
        preview.cut.then(|| error_details(k)),
        None,
    )
    .key("retrying-status")
    .role("status")
    .label(body)
    .live_region(LiveRegion::Polite)
}

/// The empty state of a failed connection: the failure cut short, with its details when cut,
/// and Connect.
fn failed(k: &Kit, failure: &Failure) -> El {
    let preview = error_preview(&failure.text);
    let (key, glyph, body) = match failure.stage {
        FailureStage::Starting => ("failed", &icons::ANTENNA, preview.shown),
        FailureStage::Run => (
            "session-failed",
            &icons::ARCHIVE,
            format!(
                "{} Received messages are safe in the archive; mqtt export or the Export section \
                 can write what is missing.",
                sentence(&preview.shown)
            ),
        ),
    };
    parts::empty_state_with_note(
        k,
        key,
        glyph,
        details::failure_title(failure.stage),
        &body,
        preview.cut.then(|| error_details(k)),
        Some(connect_button(k)),
    )
}

/// View details for the error the area shows.
fn error_details(k: &Kit) -> El {
    details_button(k, "failure-details", |s: &mut AppState, _: &mut Tx| {
        details::open_error(s);
    })
}

/// "1 topic filter", or "{count} topic filters".
pub(super) fn topic_filters(count: usize) -> String {
    match count {
        1 => "1 topic filter".to_owned(),
        count => format!("{count} topic filters"),
    }
}

/// `text` ending as a sentence, so another one can follow it.
pub fn sentence(text: &str) -> String {
    if text.ends_with(['.', '!', '?', '…']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}
