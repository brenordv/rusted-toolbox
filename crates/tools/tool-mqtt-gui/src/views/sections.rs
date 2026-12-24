//! The Read content area and the sidebar. The area shows the empty state its connection state
//! calls for; the still-finishing notice takes its place whatever the connection state.

use super::details;
use crate::app::dispatch;
use crate::state::{
    AppState, ConnectionState, Failure, FailureStage, Input, Job, Section, Subscription,
    still_finishing_text,
};
use common_gui_rune::icons;
use common_gui_rune::notices::details_button;
use common_gui_rune::parts::{self, StatusLines, Tone};
use common_gui_rune::tokens::{SPACE_LG, SPACE_SM};
use common_utils::string_utils::error_preview;
use rune::{El, LiveRegion, Tx, col};
use rune_kit::{Button, ButtonVariant, Kit};

/// The caption that says the broker refused topic filters.
pub const REFUSED_KEY: &str = "refused-filters";

/// The content area of the open section.
pub fn content(s: &AppState, k: &Kit) -> El {
    match s.section {
        Section::Read => col()
            .key("read")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(read(s, k)),
    }
}

/// The sidebar of the open section.
pub fn sidebar(s: &AppState, k: &Kit) -> El {
    match s.section {
        Section::Read => col()
            .key("read-rules")
            .w_full()
            .gap(SPACE_SM)
            .px(SPACE_LG)
            .child(parts::section_header(k, "Read rules"))
            .child(parts::caption(k, "Rules apply when you connect.")),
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

fn read(s: &AppState, k: &Kit) -> El {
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
        ConnectionState::Connected { subscription, .. } => waiting(k, *subscription),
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

/// The empty state of a connected session that shows no message.
fn waiting(k: &Kit, subscription: Subscription) -> El {
    let (body, refused) = match subscription {
        Subscription::Pending { requested } => {
            (format!("Subscribing to {}.", topic_filters(requested)), 0)
        }
        Subscription::Answered { granted, refused } => (
            format!(
                "Subscribed to {}. New messages appear here as they arrive.",
                topic_filters(granted)
            ),
            refused,
        ),
    };
    let note = (refused > 0).then(|| {
        parts::status_line(
            k,
            REFUSED_KEY,
            Tone::Warning,
            StatusLines::Wrap,
            &format!(
                "The broker refused {}; see the session log.",
                topic_filters(refused)
            ),
        )
    });
    parts::empty_state_with_note(
        k,
        "waiting",
        &icons::ANTENNA,
        "Waiting for messages",
        &body,
        note,
        None,
    )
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
