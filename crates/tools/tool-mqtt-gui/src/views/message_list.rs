//! The message list: mqtt's columns over the Read section's rows, which follow the tail.

use crate::app::dispatch;
use crate::design::{COLUMN_QOS, LABEL_TEXT_CUT, TOPIC_END, TOPIC_MIN};
use crate::read::ReadInput;
use crate::state::{AppState, Input, Section};
use common_gui_capture::inspector::{FeedbackKind, InspectorInput, InspectorState};
use common_gui_capture::list::{RowSource, RowSummary, Step, TailState};
use common_gui_capture::views::list::{
    Cell, Column, ColumnHeader, ColumnWidth, Cut, ListHost, ListSpec, preview_column, size_text,
    time_column, time_text,
};
use common_gui_rune::icons;
use common_gui_rune::tokens::{COLUMN_ICON, COLUMN_SIZE};
use common_utils::string_utils::display_line;
use mqtt_core::models::MqttMessage;
use rune_kit::Kit;

static COLUMNS: [Column<MqttMessage>; 6] = [
    time_column("Received"),
    Column {
        header: ColumnHeader::Text("Topic"),
        width: ColumnWidth::Grow {
            weight: 2.0,
            min: TOPIC_MIN,
        },
        cell: |message| Cell::Text {
            text: topic_line(&message.topic),
            cut: Cut::Middle,
        },
    },
    Column {
        header: ColumnHeader::Text("QoS"),
        width: ColumnWidth::Fixed(COLUMN_QOS),
        cell: |message| Cell::Text {
            text: message.qos.level().to_string(),
            cut: Cut::End,
        },
    },
    Column {
        header: ColumnHeader::Icon {
            icon: &icons::PIN,
            name: "Retained",
        },
        width: ColumnWidth::Fixed(COLUMN_ICON),
        cell: |message| Cell::Icon(message.retain.then_some(&icons::PIN)),
    },
    // The size as received: the body of a payload that is not valid UTF-8 is longer than it.
    Column {
        header: ColumnHeader::Text("Size"),
        width: ColumnWidth::Fixed(COLUMN_SIZE),
        cell: |message| Cell::Text {
            text: size_text(message.payload_bytes),
            cut: Cut::End,
        },
    },
    preview_column(3.0, 0.0),
];

/// The Read section's list.
pub static READ_LIST: ListSpec<MqttMessage> = ListSpec {
    columns: &COLUMNS,
    rows_key: "read-rows",
    scroll_key: "read-list",
    focus_key: "message-list",
    follow_tail: true,
    row_label,
};

/// `topic` on one line, for a text whose middle the layout cuts. The layout measures every
/// character it gets, so a topic of more than two [`TOPIC_END`]s gives its two ends only.
pub fn topic_line(topic: &str) -> String {
    let length = topic.chars().count();
    if length <= 2 * TOPIC_END {
        return display_line(topic.chars());
    }
    let start = topic.chars().take(TOPIC_END);
    let end = topic.chars().skip(length - TOPIC_END);
    display_line(start.chain(std::iter::once('…')).chain(end))
}

/// The start of `topic` as an accessible label says it.
pub fn spoken_topic(topic: &str) -> String {
    display_line(topic.chars().take(LABEL_TEXT_CUT))
}

fn row_label(summary: &RowSummary<MqttMessage>) -> String {
    let message = &summary.message;
    let retained = if message.retain { ", retained" } else { "" };
    format!(
        "Topic {}, sequence {}, received {}, QoS {}{retained}",
        spoken_topic(&message.topic),
        message.sequence,
        time_text(Some(message.received_at)),
        message.qos.level(),
    )
}

impl ListHost<MqttMessage> for AppState {
    type Section = Section;

    fn rows(&self, section: Section) -> &dyn RowSource<MqttMessage> {
        match section {
            Section::Read => &self.read.list,
        }
    }

    fn inspector(&self, section: Section) -> &InspectorState<MqttMessage> {
        match section {
            Section::Read => &self.read.inspector,
        }
    }

    fn tail(&self, section: Section) -> Option<&TailState> {
        match section {
            Section::Read => Some(self.read.list.tail()),
        }
    }

    fn kit(&self, dark: bool) -> &Kit {
        self.theme.kit(dark)
    }

    fn select(&mut self, section: Section, row_key: String) {
        match section {
            Section::Read => dispatch(self, Input::Read(ReadInput::Select(row_key))),
        }
    }

    fn step(&mut self, section: Section, step: Step) {
        match section {
            Section::Read => dispatch(self, Input::Read(ReadInput::Move(step))),
        }
    }

    fn clear_selection(&mut self, section: Section) {
        match section {
            Section::Read => dispatch(self, Input::Read(ReadInput::ClearSelection)),
        }
    }

    fn visible_rows(&mut self, section: Section, end: usize) -> bool {
        match section {
            Section::Read => {
                let count = self.read.list.len();
                self.read.list.visible_rows(end, count)
            }
        }
    }

    fn copied(&mut self, section: Section, kind: FeedbackKind) {
        let now = chrono::Utc::now();
        dispatch(
            self,
            Input::inspector(section, InspectorInput::Copied { kind, now }),
        );
    }
}
