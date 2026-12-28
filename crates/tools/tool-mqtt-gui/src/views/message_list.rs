//! The message lists: mqtt's columns over the rows of a live session, which follow the tail, and
//! over the rows of an archive search, which do not.

use crate::app::{dispatch, run_effects};
use crate::archive::ArchiveInput;
use crate::design::{COLUMN_QOS, LABEL_TEXT_CUT, TOPIC_END, TOPIC_MIN};
use crate::read::ReadInput;
use crate::state::{AppState, Input, ListSection};
use crate::topic_text::two_ends;
use common_gui_capture::inspector::{FeedbackKind, InspectorInput, InspectorState};
use common_gui_capture::list::{RowSource, RowSummary, Step, TailState};
use common_gui_capture::views::list::{
    Cell, Column, ColumnHeader, ColumnWidth, Cut, ListHost, ListSpec, preview_column, size_text,
    time_column, time_text,
};
use common_gui_rune::icons;
use common_gui_rune::scroll::ScrollMemory;
use common_gui_rune::tokens::{COLUMN_ICON, COLUMN_PREVIEW_MIN, COLUMN_SIZE};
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
    preview_column(3.0, COLUMN_PREVIEW_MIN),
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

/// The Export section's results. Each page loads as the rows before it scroll by, so a list that
/// followed its tail would ask for page after page.
pub static EXPORT_LIST: ListSpec<MqttMessage> = ListSpec {
    columns: &COLUMNS,
    rows_key: "archive-rows",
    scroll_key: "archive-list",
    focus_key: "archive-message-list",
    follow_tail: false,
    row_label,
};

/// `topic` on one line, for a text whose middle the layout cuts. The layout measures every
/// character it gets, so a topic of more than two [`TOPIC_END`]s gives its two ends only.
pub fn topic_line(topic: &str) -> String {
    two_ends(topic, TOPIC_END, TOPIC_END)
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
    type Section = ListSection;

    fn rows(&self, section: ListSection) -> &dyn RowSource<MqttMessage> {
        match section {
            ListSection::Read => &self.read.list,
            ListSection::Export => &self.archive,
        }
    }

    fn inspector(&self, section: ListSection) -> &InspectorState<MqttMessage> {
        match section {
            ListSection::Read => &self.read.inspector,
            ListSection::Export => &self.archive.inspector,
        }
    }

    fn tail(&self, section: ListSection) -> Option<&TailState> {
        match section {
            ListSection::Read => Some(self.read.list.tail()),
            ListSection::Export => None,
        }
    }

    fn kit(&self, dark: bool) -> &Kit {
        self.theme.kit(dark)
    }

    fn select(&mut self, section: ListSection, row_key: String) {
        let input = match section {
            ListSection::Read => Input::Read(ReadInput::Select(row_key)),
            ListSection::Export => Input::Archive(ArchiveInput::Select(row_key)),
        };
        dispatch(self, input);
    }

    fn step(&mut self, section: ListSection, step: Step) {
        let input = match section {
            ListSection::Read => Input::Read(ReadInput::Move(step)),
            ListSection::Export => Input::Archive(ArchiveInput::Move(step)),
        };
        dispatch(self, input);
    }

    fn clear_selection(&mut self, section: ListSection) {
        let input = match section {
            ListSection::Read => Input::Read(ReadInput::ClearSelection),
            ListSection::Export => Input::Archive(ArchiveInput::ClearSelection),
        };
        dispatch(self, input);
    }

    fn list_scroll(&self, section: ListSection) -> Option<&ScrollMemory> {
        Some(self.scroll.list(section))
    }

    fn visible_rows(&mut self, section: ListSection, end: usize) -> bool {
        match section {
            ListSection::Read => {
                let count = self.read.list.len();
                self.read.list.visible_rows(end, count)
            }
            ListSection::Export => {
                let outcome = self.apply(Input::Archive(ArchiveInput::VisibleRows { end }));
                run_effects(self, outcome.effects);
                outcome.changed
            }
        }
    }

    fn copied(&mut self, section: ListSection, kind: FeedbackKind) {
        let now = chrono::Utc::now();
        dispatch(
            self,
            Input::inspector(section, InspectorInput::Copied { kind, now }),
        );
    }
}
