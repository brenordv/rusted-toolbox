//! The Export section: mqtt's words, list, and Topic filter over the shared archive search views.

use super::areas;
use super::message_list::EXPORT_LIST;
use crate::app::dispatch;
use crate::archive::{ArchiveInput, ArchiveState};
use crate::state::{AppState, Input, ListSection};
use common_capture_store::paths::DataPaths;
use common_cli::app_logger::FileLogging;
use common_gui_capture::views::export::{
    ArchiveHost, ArchiveWords, export_content, export_sidebar, search_on_return,
};
use common_gui_rune::parts::{self, LineFieldSpec};
use common_gui_rune::scroll::ScrollMemory;
use mqtt_core::models::MqttMessage;
use rune::{Cx, El, KeyEvent, Tx};
use rune_kit::Kit;

/// The Topic filter field.
pub const TOPIC_FILTER_KEY: &str = "archive-topic";

const WORDS: ArchiveWords = ArchiveWords {
    sidebar_caption: "Find archived messages by receive time, text, topic, or a mix.",
    empty_body: "Pick a time window, text, or a topic filter and press Search.",
};

pub fn content(s: &AppState, cx: &Cx<AppState>, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    export_content(s, cx, k, dark, layer, &EXPORT_LIST, &WORDS)
}

pub fn sidebar(s: &AppState, cx: &Cx<AppState>, k: &Kit, layer: &mut Vec<El>) -> El {
    let issue = s.topic_search_issue();
    let topic = parts::line_field(
        k,
        LineFieldSpec {
            key: TOPIC_FILTER_KEY,
            label: "Topic filter",
            placeholder: "sensors/+/temperature",
            issue: issue.as_deref(),
        },
        &s.topic_search,
        |s: &mut AppState| &mut s.topic_search,
        |s: &mut AppState, key: &KeyEvent, tx: &mut Tx| {
            search_on_return(s, key, tx) || areas::area_keys(s, key, tx)
        },
        |_: &mut AppState, _: &mut Tx| {},
    );
    export_sidebar(s, cx, k, layer, &WORDS, Some(topic), issue.is_none())
}

impl ArchiveHost<MqttMessage> for AppState {
    fn export_section(&self) -> ListSection {
        ListSection::Export
    }

    fn archive(&self) -> &ArchiveState {
        &self.archive
    }

    fn archive_mut(&mut self) -> &mut ArchiveState {
        &mut self.archive
    }

    fn archive_input(&mut self, input: ArchiveInput) {
        dispatch(self, Input::Archive(input));
    }

    fn data_paths(&self) -> DataPaths {
        AppState::data_paths(self)
    }

    fn logs_to_file(&self) -> bool {
        match &self.file_logging {
            FileLogging::Writing(_) => true,
            FileLogging::Off | FileLogging::Failed { .. } => false,
        }
    }

    fn search_scroll(&self) -> Option<&ScrollMemory> {
        Some(&self.scroll.search_form)
    }
}
