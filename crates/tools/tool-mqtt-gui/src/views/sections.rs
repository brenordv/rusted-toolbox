//! The content area and the sidebar of the open section, and the Read section's states. While a
//! session is connected the Read area is the live list; otherwise it shows the empty state its
//! connection state calls for. The still-finishing notice takes its place whatever the connection
//! state.

use super::{areas, details, export, publish, read};
use crate::app::dispatch;
use crate::state::{
    AppState, ConnectionState, Failure, FailureStage, Input, Job, Section, SheetPurpose,
    still_finishing_text,
};
use common_gui_rune::notices::details_button;
use common_gui_rune::tokens::CAPTION_ROW_HEIGHT;
use common_gui_rune::{icons, parts};
use common_utils::string_utils::error_preview;
use rune::{Cx, El, LiveRegion, Tx, col};
use rune_kit::{Button, ButtonVariant, Kit};

/// Why the toolbar's Connect is disabled while a publish runs.
pub(super) const PUBLISH_RUNNING: &str = "A publish is running";

/// The content area of the open section.
pub fn content(s: &AppState, cx: &Cx<AppState>, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    let (key, area) = match s.section {
        Section::Read => ("read", read_area(s, k, dark, layer)),
        Section::Export => ("export", export::content(s, cx, k, dark, layer)),
        Section::Publish => ("publish", publish::content(s, k, layer)),
    };
    let area = col()
        .key("section")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(area);
    let area = col()
        .key(key)
        .w_full()
        .h_full()
        .min_h(0.0)
        .children(reason_row(s, k))
        .child(area);
    areas::entered(area)
}

/// Why the toolbar's Connect is disabled, in a row over the section while a publish runs. The
/// Publish section holds the row all the time, so its editor stays where it is when a publish
/// starts and when it ends. The row is of a whole height, which keeps the section on whole points.
fn reason_row(s: &AppState, k: &Kit) -> Option<El> {
    let publishing = s.publish.run.is_running();
    (publishing || s.section == Section::Publish).then(|| {
        parts::toolbar_reason(k, publishing.then_some(PUBLISH_RUNNING))
            .h(CAPTION_ROW_HEIGHT)
            .center_y()
    })
}

/// The sidebar of the open section.
pub fn sidebar(s: &AppState, cx: &Cx<AppState>, k: &Kit, layer: &mut Vec<El>) -> El {
    match s.section {
        Section::Read => read::rules::sidebar(s, k, layer),
        Section::Export => export::sidebar(s, cx, k, layer),
        Section::Publish => publish::sidebar::sidebar(s, k, layer),
    }
}

fn connect_button(k: &Kit) -> El {
    Button::new("Connect")
        .variant(ButtonVariant::Submit)
        .on_press(|s: &mut AppState| dispatch(s, Input::OpenSheet(SheetPurpose::Connect)))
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

/// Whether the Read area is the live list, with its quick search.
pub(super) fn live_list_shows(s: &AppState) -> bool {
    let connected = match &s.connection {
        ConnectionState::Connected { .. } => true,
        ConnectionState::Disconnected
        | ConnectionState::Connecting { .. }
        | ConnectionState::Stopping { .. }
        | ConnectionState::Failed(_) => false,
    };
    connected && s.waited().is_none()
}

fn read_area(s: &AppState, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    if let Some(waited) = s.waited() {
        return still_finishing(k, waited);
    }
    // A running publish refuses the sheet, so nothing here offers it meanwhile.
    let publishing = s.publish.run.is_running();
    match &s.connection {
        ConnectionState::Disconnected => parts::empty_state(
            k,
            "not-connected",
            &icons::ANTENNA,
            "Not connected",
            if publishing {
                "A publish is running; connect when it ends."
            } else {
                "Connect to an MQTT broker to start reading."
            },
            (!publishing).then(|| connect_button(k)),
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
        ConnectionState::Failed(failure) => failed(k, failure, publishing),
    }
}

/// The empty state of a connect the session retries: a status in a polite live region named by
/// the error, so it is announced again only when the error changes.
fn retrying(k: &Kit, error: &str) -> El {
    let preview = error_preview(error);
    let body = format!(
        "{} Still trying; Disconnect to stop.",
        ended_sentence(&preview.shown)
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
/// and Connect, unless a publish runs.
fn failed(k: &Kit, failure: &Failure, publishing: bool) -> El {
    let preview = error_preview(&failure.text);
    let (key, glyph, body) = match failure.stage {
        FailureStage::Starting => ("failed", &icons::ANTENNA, preview.shown),
        FailureStage::Run => (
            "session-failed",
            &icons::ARCHIVE,
            format!(
                "{} Received messages are safe in the archive; mqtt export or the Export section \
                 can write what is missing.",
                ended_sentence(&preview.shown)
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
        (!publishing).then(|| connect_button(k)),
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
pub(super) fn ended_sentence(text: &str) -> String {
    if text.ends_with(['.', '!', '?', '…']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}
