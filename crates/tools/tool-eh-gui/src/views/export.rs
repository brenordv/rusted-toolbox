//! The Export section: eh's words and list over the shared archive search views.

use super::message_list::EXPORT_LIST;
use crate::app::dispatch;
use crate::archive::{ArchiveInput, ArchiveState};
use crate::state::{AppState, Input, ListSection};
use common_capture_store::paths::DataPaths;
use common_cli::app_logger::FileLogging;
use common_gui_capture::views::export::{
    ArchiveHost, ArchiveWords, export_content, export_sidebar,
};
use common_gui_rune::scroll::ScrollMemory;
use eh_core::models::CapturedMessage;
use rune::{Cx, El};
use rune_kit::Kit;

const WORDS: ArchiveWords = ArchiveWords {
    sidebar_caption: "Find archived messages by enqueue time, text, or both.",
    empty_body: "Pick a time window or text and press Search.",
};

pub fn content(s: &AppState, cx: &Cx<AppState>, k: &Kit, dark: bool, layer: &mut Vec<El>) -> El {
    export_content(s, cx, k, dark, layer, &EXPORT_LIST, &WORDS)
}

pub fn sidebar(s: &AppState, cx: &Cx<AppState>, k: &Kit, layer: &mut Vec<El>) -> El {
    export_sidebar(s, cx, k, layer, &WORDS, None, true)
}

impl ArchiveHost<CapturedMessage> for AppState {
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
