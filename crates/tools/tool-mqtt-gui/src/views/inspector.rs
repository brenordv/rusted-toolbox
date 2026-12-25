//! What the inspector of each list section shows of a message: its title, receive time, warning,
//! and metadata.

use crate::app::dispatch;
use crate::read::InspectorInput;
use crate::state::{AppState, Input, ListSection};
use crate::views::message_list::topic_line;
use chrono::Local;
use common_gui_capture::inspector::InspectorState;
use common_gui_capture::list::Selected;
use common_gui_capture::views::inspector::{InspectorHost, InspectorSpec, TitleParts};
use common_gui_rune::parts;
use common_gui_rune::tokens::SPACE_SM;
use common_utils::string_utils::display_line;
use mqtt_core::models::{MqttMessage, PayloadKind};
use rune::{El, col};
use rune_kit::Kit;

/// The Read inspector's Metadata switch key.
pub const READ_METADATA_KEY: &str = "read-metadata";
/// The Export inspector's Metadata switch key.
pub const EXPORT_METADATA_KEY: &str = "export-metadata";

/// The Read section's inspector.
pub static READ_INSPECTOR: InspectorSpec<MqttMessage> = InspectorSpec {
    title,
    time_line,
    badge,
    metadata,
    file_stem,
    metadata_switch_key: READ_METADATA_KEY,
    scroll_key: "read-inspector-scroll",
};

/// The Export section's inspector.
pub static EXPORT_INSPECTOR: InspectorSpec<MqttMessage> = InspectorSpec {
    title,
    time_line,
    badge,
    metadata,
    file_stem,
    metadata_switch_key: EXPORT_METADATA_KEY,
    scroll_key: "export-inspector-scroll",
};

impl InspectorHost<MqttMessage> for AppState {
    fn inspector_mut(&mut self, section: ListSection) -> &mut InspectorState<MqttMessage> {
        match section {
            ListSection::Read => &mut self.read.inspector,
            ListSection::Export => &mut self.archive.inspector,
        }
    }

    fn inspector_input(&mut self, section: ListSection, input: InspectorInput) {
        dispatch(self, Input::inspector(section, input));
    }
}

fn title(message: &MqttMessage) -> TitleParts {
    TitleParts {
        lead: topic_line(&message.topic),
        tail: format!(" · #{}", message.sequence),
    }
}

fn time_line(message: &MqttMessage) -> String {
    let at = message.received_at;
    format!(
        "Received {} UTC · {} local",
        at.format("%Y-%m-%d %H:%M:%S%.3f"),
        at.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S%.3f")
    )
}

fn badge(message: &MqttMessage) -> Option<&'static str> {
    match message.payload_kind {
        PayloadKind::Utf8 => None,
        PayloadKind::LossyUtf8 => Some("Not valid UTF-8; shown with replacements"),
    }
}

/// The metadata card, under where the original bytes are when the badge says that the body is
/// not the exact payload.
fn metadata(k: &Kit, selected: &Selected<MqttMessage>) -> El {
    let message = &selected.message;
    let card = parts::metadata_card(
        k,
        vec![
            parts::detail_row(k, "Topic", &display_line(message.topic.chars())),
            parts::detail_row(k, "Sequence", &message.sequence.to_string()),
            parts::detail_row(k, "QoS", &message.qos.level().to_string()),
            parts::detail_row(k, "Retained", yes_no(message.retain)),
            parts::detail_row(k, "Redelivered", yes_no(message.duplicate)),
        ],
    );
    match message.payload_kind {
        PayloadKind::Utf8 => card,
        PayloadKind::LossyUtf8 => col()
            .w_full()
            .gap(SPACE_SM)
            .child(parts::caption(
                k,
                "The original bytes are in Copy as JSON and in json exports with metadata (base64).",
            ))
            .child(card),
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}

/// The receive time and the sequence, never the topic: a broker names topics, and nothing it
/// sends goes into a file name.
fn file_stem(message: &MqttMessage) -> String {
    format!(
        "{}-{}",
        message.received_at.format("%Y-%m-%dT%H-%M-%S-%3fZ"),
        message.sequence
    )
}
