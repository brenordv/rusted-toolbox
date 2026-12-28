//! What the inspector of each section shows of a captured message: its title, enqueue time,
//! warning, and metadata.

use crate::app::dispatch;
use crate::read::InspectorInput;
use crate::state::{AppState, Input, ListSection};
use chrono::Local;
use common_gui_capture::inspector::InspectorState;
use common_gui_capture::list::{ListRecord, Selected};
use common_gui_capture::views::inspector::{InspectorHost, InspectorSpec, TitleParts};
use common_gui_rune::parts;
use common_utils::string_utils::display_line;
use eh_core::models::{BodyKind, CapturedMessage};
use rune::El;
use rune_kit::Kit;

/// The Read inspector's Metadata switch key.
pub const READ_METADATA_KEY: &str = "read-metadata";
/// The Export inspector's Metadata switch key.
pub const EXPORT_METADATA_KEY: &str = "export-metadata";

/// The Read section's inspector.
pub static READ_INSPECTOR: InspectorSpec<CapturedMessage> = InspectorSpec {
    title,
    time_line,
    badge,
    metadata,
    file_stem: ListRecord::row_key,
    metadata_switch_key: READ_METADATA_KEY,
    scroll_key: "read-inspector-scroll",
};

/// The Export section's inspector.
pub static EXPORT_INSPECTOR: InspectorSpec<CapturedMessage> = InspectorSpec {
    title,
    time_line,
    badge,
    metadata,
    file_stem: ListRecord::row_key,
    metadata_switch_key: EXPORT_METADATA_KEY,
    scroll_key: "export-inspector-scroll",
};

impl InspectorHost<CapturedMessage> for AppState {
    fn inspector_mut(&mut self, section: ListSection) -> &mut InspectorState<CapturedMessage> {
        match section {
            ListSection::Read => &mut self.read.inspector,
            ListSection::Export => &mut self.archive.inspector,
        }
    }

    fn inspector_input(&mut self, section: ListSection, input: InspectorInput) {
        dispatch(self, Input::inspector(section, input));
    }
}

fn title(message: &CapturedMessage) -> TitleParts {
    TitleParts {
        lead: format!(
            "Partition {} · #{}",
            display_line(message.key.partition_id.chars()),
            message.key.sequence_number
        ),
        tail: String::new(),
    }
}

fn time_line(message: &CapturedMessage) -> String {
    message
        .enqueued_time
        .map_or("No enqueue time".to_owned(), |at| {
            format!(
                "{} UTC · {} local",
                at.format("%Y-%m-%d %H:%M:%S%.3f"),
                at.with_timezone(&Local).format("%H:%M:%S%.3f")
            )
        })
}

fn badge(message: &CapturedMessage) -> Option<&'static str> {
    match message.body_kind {
        BodyKind::Utf8 => None,
        BodyKind::LossyUtf8 => Some("Not valid UTF-8; shown with replacements"),
        BodyKind::Missing => Some("No binary body"),
    }
}

fn metadata(k: &Kit, selected: &Selected<CapturedMessage>) -> El {
    let message = &selected.message;
    let shown = |value: &Option<String>| {
        value
            .as_deref()
            .map_or("--".to_owned(), |value| display_line(value.chars()))
    };
    let mut rows = vec![
        parts::detail_row(k, "Key", &selected.key_str),
        parts::detail_row(k, "Offset", &shown(&message.offset)),
        parts::detail_row(k, "Partition key", &shown(&message.partition_key)),
        parts::detail_row(k, "Message id", &shown(&message.message_id)),
        parts::detail_row(k, "Correlation id", &shown(&message.correlation_id)),
        parts::detail_row(k, "Content type", &shown(&message.content_type)),
        parts::detail_row(
            k,
            "Processed at",
            &message
                .processed_at
                .format("%Y-%m-%d %H:%M:%S%.3f UTC")
                .to_string(),
        ),
    ];
    for (name, value) in &message.properties {
        rows.push(parts::detail_row(
            k,
            &display_line(name.chars()),
            &display_line(value.chars()),
        ));
    }
    parts::metadata_card(k, rows)
}
