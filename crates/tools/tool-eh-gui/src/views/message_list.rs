//! The message lists of both sections: eh's columns over a section's rows. The Read list follows
//! the tail; the Export list is a plain scroll over search results with a footer after its rows.

use crate::app::{dispatch, run_effects};
use crate::archive::ArchiveInput;
use crate::design::{COLUMN_PARTITION, COLUMN_SEQUENCE};
use crate::read::ReadInput;
use crate::state::{AppState, Input, ListSection};
use common_gui_capture::inspector::{FeedbackKind, InspectorInput, InspectorState};
use common_gui_capture::list::{RowSource, RowSummary, Step, TailState};
use common_gui_capture::views::list::{
    Cell, Column, ColumnHeader, ColumnWidth, Cut, ListHost, ListSpec, preview_column, size_column,
    time_column, time_text,
};
use common_gui_rune::scroll::ScrollMemory;
use common_gui_rune::tokens::COLUMN_PREVIEW_MIN;
use eh_core::models::CapturedMessage;
use rune_kit::Kit;

static COLUMNS: [Column<CapturedMessage>; 5] = [
    time_column("Enqueued"),
    Column {
        header: ColumnHeader::Text("Partition"),
        width: ColumnWidth::Fixed(COLUMN_PARTITION),
        cell: |message| Cell::Text {
            text: message.key.partition_id.clone(),
            cut: Cut::End,
        },
    },
    Column {
        header: ColumnHeader::Text("Seq"),
        width: ColumnWidth::Fixed(COLUMN_SEQUENCE),
        cell: |message| Cell::Text {
            text: message.key.sequence_number.to_string(),
            cut: Cut::End,
        },
    },
    size_column(),
    preview_column(1.0, COLUMN_PREVIEW_MIN),
];

/// The Read section's list.
pub static READ_LIST: ListSpec<CapturedMessage> = ListSpec {
    columns: &COLUMNS,
    rows_key: "read-rows",
    scroll_key: "read-list",
    focus_key: "message-list",
    follow_tail: true,
    row_label,
};

/// The Export section's list.
pub static EXPORT_LIST: ListSpec<CapturedMessage> = ListSpec {
    columns: &COLUMNS,
    rows_key: "archive-rows",
    scroll_key: "archive-list",
    focus_key: "archive-message-list",
    follow_tail: false,
    row_label,
};

fn row_label(summary: &RowSummary<CapturedMessage>) -> String {
    let message = &summary.message;
    format!(
        "Partition {}, sequence {}, enqueued {}",
        message.key.partition_id,
        message.key.sequence_number,
        time_text(message.enqueued_time)
    )
}

impl ListHost<CapturedMessage> for AppState {
    type Section = ListSection;

    fn rows(&self, section: ListSection) -> &dyn RowSource<CapturedMessage> {
        match section {
            ListSection::Read => &self.read.list,
            ListSection::Export => &self.archive,
        }
    }

    fn inspector(&self, section: ListSection) -> &InspectorState<CapturedMessage> {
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
