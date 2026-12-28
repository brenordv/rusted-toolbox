//! Which panes a section shows, how wide they show beside the content minimum, and the stored
//! pane a drag on its edge starts from.

use super::{AppState, ListSection};
use common_gui_rune::panes::{PaneFit, fit, hold_shown};
use rune_kit::PaneState;

/// A side pane: the sidebar, or one list section's inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    Inspector(ListSection),
}

impl AppState {
    /// The shown widths of the sidebar and `list`'s inspector (none for a section without a
    /// list) in a window `window` points wide.
    pub fn pane_fit(&self, window: f32, list: Option<ListSection>) -> PaneFit {
        let inspector = list.map(|list| match list {
            ListSection::Read => &self.read.inspector.pane,
            ListSection::Export => &self.archive.inspector.pane,
        });
        fit(window, &self.sidebar, inspector)
    }

    /// `pane`, its stored width first lowered to the width it shows at `window_width`;
    /// unchanged before the first layout or while it is closed.
    pub fn held_pane(&mut self, pane: Pane) -> &mut PaneState {
        let list = match pane {
            Pane::Sidebar => self.section.list(),
            Pane::Inspector(list) => Some(list),
        };
        let fitted = self.window_width.map(|window| self.pane_fit(window, list));
        let (held, shown) = match pane {
            Pane::Sidebar => (&mut self.sidebar, fitted.map(|fit| fit.sidebar)),
            Pane::Inspector(ListSection::Read) => (
                &mut self.read.inspector.pane,
                fitted.and_then(|fit| fit.inspector),
            ),
            Pane::Inspector(ListSection::Export) => (
                &mut self.archive.inspector.pane,
                fitted.and_then(|fit| fit.inspector),
            ),
        };
        hold_shown(held, shown);
        held
    }
}

#[cfg(test)]
mod tests;
