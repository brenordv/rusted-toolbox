//! Where the list and the sidebar of each section are scrolled to, so a section that comes back
//! into the window shows them there.

use super::{AppState, ListSection};
use common_gui_capture::archive::Results;
use common_gui_rune::scroll::ScrollMemory;

/// The scroll offsets of the lists and the sidebars. The Read sidebar has none: it does not
/// scroll. An inspector keeps its offset in its own state.
#[derive(Debug, Default)]
pub(crate) struct AreaScroll {
    read_list: ScrollMemory,
    export_list: ScrollMemory,
    pub(crate) search_form: ScrollMemory,
    pub(crate) publish_form: ScrollMemory,
}

impl AreaScroll {
    pub(crate) fn list(&self, section: ListSection) -> &ScrollMemory {
        match section {
            ListSection::Read => &self.read_list,
            ListSection::Export => &self.export_list,
        }
    }
}

impl AppState {
    /// Goes back to the top of the Export list while it has no results, so the next ones start
    /// there even when they land while another section shows.
    pub(super) fn settle_results_scroll(&self) {
        match self.archive.results {
            Results::Shown { .. } => {}
            Results::NotSearched | Results::Loading { .. } | Results::Unavailable { .. } => {
                self.scroll.export_list.forget();
            }
        }
    }
}
